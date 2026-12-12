//! 一场会议的控制器：收听 → 逐字稿 → 定时写 `session.json`。
//!
//! 与 C# 版一样，控制器本身不依赖界面；Tauri 把它的状态和逐字稿转成事件发给界面。
//! 参考实现：`huiyi/src/HuiYi.Core/MeetingController.cs`、`Sessions.cs`。

use crate::audio::{AudioFrame, AudioSource};
use crate::error::Result;
use crate::listen::{HeardLine, ListenEngine, ListenEvent};
use crate::log;
use crate::record::{self, Recorder};
use crate::session::{
    MeetingNotes, MeetingSnapshot, Session, SessionStore, TranscriptLine,
};
use crate::settings::MeetingMode;
use crate::translate::{same_language, Job, JobKind, TranslationWorker, Translator};
use chrono::Utc;
use std::time::{Duration, Instant};

/// 逐字稿最多每 2 秒落盘一次，避免频繁写文件。
const SAVE_EVERY: Duration = Duration::from_secs(2);
/// 草稿翻译最多每秒一次，且同时只有一条在飞。
const DRAFT_EVERY: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MeetingState {
    Idle,
    Listening,
    Paused,
    Ending,
}

impl MeetingState {
    pub fn id(self) -> &'static str {
        match self {
            MeetingState::Idle => "idle",
            MeetingState::Listening => "listening",
            MeetingState::Paused => "paused",
            MeetingState::Ending => "ending",
        }
    }
}

/// 启动会议需要的翻译与录音配置。
pub struct MeetingOptions {
    pub dst_lang: String,
    /// 有翻译器时，正式句子写回译文，正在说的话按秒刷新草稿译文。
    pub translator: Option<Translator>,
    /// 字幕翻译开关；会中可以在实时面板随时打开或关掉。
    pub translate: bool,
    /// 会后保留本地录音（两路 WAV，混成单声道后归档）。
    pub keep_audio: bool,
    /// 线下多人会议：麦克风里的每个人按声音分人，而不是整路算「我」。
    pub mode: MeetingMode,
}

impl MeetingOptions {
    pub fn simple(dst_lang: impl Into<String>) -> Self {
        Self {
            dst_lang: dst_lang.into(),
            translator: None,
            translate: false,
            keep_audio: false,
            mode: MeetingMode::Online,
        }
    }
}

/// 控制器产出的增量，交给 Tauri 转发给界面。
#[derive(Clone, Debug)]
pub enum MeetingEvent {
    /// 正在说的这一句（`dst` 是草稿译文）。
    Partial {
        source: AudioSource,
        text: String,
        lang: String,
        start: f64,
        dst: Option<String>,
    },
    /// 新写入或更新后的逐字稿一行；界面按 id 覆盖。
    Line(TranscriptLine),
    State(MeetingState),
}

/// 把识别结果变成 `session.json` 里的一行。
fn line_from_heard(heard: &HeardLine, dst_lang: &str, mode: MeetingMode) -> TranscriptLine {
    TranscriptLine {
        id: new_line_id(),
        t: round2(heard.start),
        speaker: match (heard.source, mode) {
            // 线下多人会议里麦克风装着所有人，交给声纹分人。
            (AudioSource::Mic, MeetingMode::Room) => "them".into(),
            (AudioSource::Mic, MeetingMode::Online) => "me".into(),
            (AudioSource::System, _) => "them".into(),
        },
        src: heard.text.clone(),
        src_lang: heard.lang.clone(),
        dst_lang: dst_lang.to_string(),
        voice: heard.voice,
        end: Some(round2(heard.end)),
        fixes: if heard.fixes.is_empty() {
            None
        } else {
            Some(heard.fixes.clone())
        },
        ..TranscriptLine::default()
    }
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// 12 位十六进制行 id，与 C# 版 `Guid.NewGuid().ToString("N")[..12]` 对齐。
fn new_line_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..12].to_string()
}

/// 两路音频到达顺序可能交错：始终按时间插入，逐字稿保持时间顺序。
fn insert_line(lines: &mut Vec<TranscriptLine>, line: TranscriptLine) {
    let mut at = lines.len();
    while at > 0 && lines[at - 1].t > line.t {
        at -= 1;
    }
    lines.insert(at, line);
}

/// 界面正在显示的那一句草稿；译文回来时用来补齐。
struct LastPartial {
    seq: u64,
    source: AudioSource,
    text: String,
    lang: String,
    start: f64,
    dst: Option<String>,
}

/// 一场进行中的会议。
pub struct MeetingController {
    store: SessionStore,
    listen: ListenEngine,
    session: Session,
    state: MeetingState,
    started: Instant,
    paused_total: Duration,
    paused_at: Option<Instant>,
    dirty: bool,
    last_save: Instant,
    dst_lang: String,
    mode: MeetingMode,
    translate: bool,
    translator: Option<TranslationWorker>,
    /// 本地录音；没有开启「保留录音」时为 None。
    recorder: Option<Recorder>,
    last_partial: Option<LastPartial>,
    latest_partial_seq: u64,
    draft_in_flight: bool,
    last_draft_at: Option<Instant>,
}

impl MeetingController {
    /// `options.dst_lang` 是逐字稿译文的目标语言。
    pub fn start(
        store: SessionStore,
        listen: ListenEngine,
        options: MeetingOptions,
    ) -> Result<Self> {
        let now = Utc::now();
        let mut id = Session::new_live_id(now);
        // 同一秒开两场：id 也要唯一。
        while store.all().iter().any(|session| session.id == id) {
            id.push('b');
        }
        let mut session = Session::new(id, Session::default_title(now), now);
        if options.mode == MeetingMode::Room {
            session.mode = Some(MeetingMode::Room);
        }
        // 先把文件夹和空记录写下来：中途崩溃也能看到这场会议还在进行。
        store.save(&session)?;
        log::debug(format!("meeting: 开始 {}", session.id));
        let translator = options.translator.map(TranslationWorker::start);
        let recorder = if options.keep_audio {
            match Recorder::create(&crate::paths::paths().recordings(), &session.id) {
                Ok(recorder) => Some(recorder),
                Err(error) => {
                    log::debug(format!("meeting: 无法开始录音 ({error})"));
                    None
                }
            }
        } else {
            None
        };
        Ok(Self {
            store,
            listen,
            session,
            state: MeetingState::Listening,
            started: Instant::now(),
            paused_total: Duration::ZERO,
            paused_at: None,
            dirty: false,
            last_save: Instant::now(),
            dst_lang: options.dst_lang,
            mode: options.mode,
            translate: options.translate,
            translator,
            recorder,
            last_partial: None,
            latest_partial_seq: 0,
            draft_in_flight: false,
            last_draft_at: None,
        })
    }

    pub fn id(&self) -> &str {
        &self.session.id
    }

    pub fn state(&self) -> MeetingState {
        self.state
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    /// 会议里插入一张截图；结束会议时随 `session.json` 一起落盘。
    pub fn add_snapshot(&mut self, snapshot: MeetingSnapshot) {
        self.session
            .snapshots
            .get_or_insert_with(Vec::new)
            .push(snapshot);
    }

    /// 会中实时纪要刷新后写回内存，随下一次定时保存落盘。
    pub fn set_notes(&mut self, notes: MeetingNotes) {
        self.session.notes = Some(notes);
        self.dirty = true;
    }

    /// 正在进行的时长（秒），不含暂停。
    pub fn elapsed_seconds(&self) -> f64 {
        let paused = self.paused_total
            + self
                .paused_at
                .map(|at| at.elapsed())
                .unwrap_or(Duration::ZERO);
        self.started.elapsed().saturating_sub(paused).as_secs_f64()
    }

    /// 送入一帧并返回新产生的增量；暂停期间直接丢弃。
    pub fn push(&mut self, frame: &AudioFrame) -> Vec<MeetingEvent> {
        if self.state != MeetingState::Listening {
            return Vec::new();
        }
        if let Some(recorder) = self.recorder.as_mut() {
            recorder.write(frame);
        }
        self.listen.push(frame);
        let mut events = self.collect_listen_events();
        events.extend(self.collect_translation_results());
        self.maybe_save();
        events
    }

    /// 暂停或继续；返回新状态。
    pub fn set_paused(&mut self, paused: bool) -> MeetingState {
        match (paused, self.state) {
            (true, MeetingState::Listening) => {
                self.state = MeetingState::Paused;
                self.paused_at = Some(Instant::now());
                self.last_partial = None;
            }
            (false, MeetingState::Paused) => {
                if let Some(at) = self.paused_at.take() {
                    self.paused_total += at.elapsed();
                }
                self.state = MeetingState::Listening;
            }
            _ => {}
        }
        self.state
    }

    pub fn set_mic_enabled(&mut self, enabled: bool) {
        self.listen.set_mic_enabled(enabled);
    }

    pub fn mic_enabled(&self) -> bool {
        self.listen.mic_enabled()
    }

    /// 实时面板里改译入语言；已经写下的行保持原译文，只影响之后的新句子。
    pub fn set_target(&mut self, dst_lang: String) {
        self.dst_lang = dst_lang;
    }

    pub fn target(&self) -> &str {
        &self.dst_lang
    }

    /// 实时面板里随时打开或关掉字幕翻译；关掉后不再发新的翻译请求。
    pub fn set_translation(&mut self, enabled: bool) {
        self.translate = enabled;
    }

    pub fn translation_enabled(&self) -> bool {
        self.translate
    }

    /// 结束会议：把还在说的内容识别完、翻完、写盘；空会议直接删掉。
    /// 返回保存的会议 id（空会议为 None）和最后一批逐字稿事件。
    pub fn stop(&mut self) -> Result<(Option<String>, Vec<MeetingEvent>)> {
        self.state = MeetingState::Ending;
        self.listen.finish();
        let mut events = self.collect_listen_events();
        // 把已提交的句子翻译等完，最后一批译文也要写进记录。
        if let Some(worker) = self.translator.as_mut() {
            worker.finish();
        }
        events.extend(self.collect_translation_results());
        self.last_partial = None;
        self.paused_at = None;
        self.session.ended_at = Some(Utc::now());
        // 关闭两路录音；没有声音的那一路已经在 finish 里删掉。
        let recordings = match self.recorder.take() {
            Some(mut recorder) => recorder.finish(),
            None => Vec::new(),
        };

        let saved = if self.session.lines.is_empty() {
            let folder = self.store.folder(&self.session.id);
            if let Err(error) = std::fs::remove_dir_all(&folder) {
                log::debug(format!("meeting: 删除空会议失败 ({error})"));
            }
            record::discard(&recordings);
            log::debug(format!("meeting: 空会议不保存 {}", self.session.id));
            None
        } else {
            if !recordings.is_empty() {
                match record::archive(&self.store.folder(&self.session.id), &recordings) {
                    Ok(Some(audio)) => {
                        self.session.has_audio = true;
                        log::debug(format!("meeting: 录音已归档 {}", audio.display()));
                    }
                    Ok(None) => log::debug("meeting: 录音为空，未归档"),
                    Err(error) => log::debug(format!("meeting: 归档录音失败 ({error})")),
                }
            }
            record::discard(&recordings);
            self.store.save(&self.session)?;
            log::debug(format!("meeting: 结束 {}", self.session.id));
            Some(self.session.id.clone())
        };
        self.state = MeetingState::Idle;
        Ok((saved, events))
    }

    fn collect_listen_events(&mut self) -> Vec<MeetingEvent> {
        let mut events = Vec::new();
        for event in self.listen.drain() {
            match event {
                ListenEvent::Partial {
                    source,
                    text,
                    lang,
                    start,
                } => {
                    self.latest_partial_seq += 1;
                    let seq = self.latest_partial_seq;
                    self.last_partial = Some(LastPartial {
                        seq,
                        source,
                        text: text.clone(),
                        lang: lang.clone(),
                        start,
                        dst: None,
                    });
                    self.submit_draft(seq, &text, &lang);
                    events.push(MeetingEvent::Partial {
                        source,
                        text,
                        lang,
                        start,
                        dst: None,
                    });
                }
                ListenEvent::Final(heard) => {
                    let line = line_from_heard(&heard, &self.dst_lang, self.mode);
                    self.submit_line_translation(&line);
                    insert_line(&mut self.session.lines, line.clone());
                    self.dirty = true;
                    self.last_partial = None;
                    events.push(MeetingEvent::Line(line));
                }
            }
        }
        events
    }

    /// 提交正式句子的翻译；草稿每秒最多一次、且同时只有一条在飞。
    fn submit_draft(&mut self, seq: u64, text: &str, lang: &str) {
        if !self.translate {
            return;
        }
        let Some(worker) = self.translator.as_ref() else {
            return;
        };
        if same_language(lang, &self.dst_lang) || self.draft_in_flight {
            return;
        }
        let due = self
            .last_draft_at
            .map(|at| at.elapsed() >= DRAFT_EVERY)
            .unwrap_or(true);
        if !due {
            return;
        }
        self.draft_in_flight = true;
        self.last_draft_at = Some(Instant::now());
        worker.submit(Job {
            kind: JobKind::Draft {
                seq,
                target: self.dst_lang.clone(),
            },
            text: text.to_string(),
            source: lang.to_string(),
            shown: None,
        });
    }

    fn submit_line_translation(&self, line: &TranscriptLine) {
        if !self.translate {
            return;
        }
        let Some(worker) = self.translator.as_ref() else {
            return;
        };
        if same_language(&line.src_lang, &self.dst_lang) || line.src.is_empty() {
            return;
        }
        worker.submit(Job {
            kind: JobKind::Line {
                line_id: line.id.clone(),
                target: self.dst_lang.clone(),
            },
            text: line.src.clone(),
            source: line.src_lang.clone(),
            shown: None,
        });
    }

    fn collect_translation_results(&mut self) -> Vec<MeetingEvent> {
        let results = match self.translator.as_ref() {
            Some(worker) => worker.drain(),
            None => return Vec::new(),
        };
        let mut events = Vec::new();
        for result in results {
            match result.kind {
                JobKind::Line { line_id, .. } => {
                    let Some(out) = result.text else {
                        continue;
                    };
                    let Some(line) = self
                        .session
                        .lines
                        .iter_mut()
                        .find(|line| line.id == line_id)
                    else {
                        continue;
                    };
                    if line.dst.as_deref() == Some(out.as_str()) {
                        continue;
                    }
                    line.dst = Some(out);
                    self.dirty = true;
                    events.push(MeetingEvent::Line(line.clone()));
                }
                JobKind::Draft { seq, .. } => {
                    self.draft_in_flight = false;
                    let Some(out) = result.text else {
                        continue;
                    };
                    let Some(last) = self.last_partial.as_mut() else {
                        continue;
                    };
                    if last.seq != seq {
                        // 更晚的草稿已经显示，旧译文丢掉。
                        continue;
                    }
                    last.dst = Some(out.clone());
                    events.push(MeetingEvent::Partial {
                        source: last.source,
                        text: last.text.clone(),
                        lang: last.lang.clone(),
                        start: last.start,
                        dst: Some(out),
                    });
                }
            }
        }
        events
    }

    fn maybe_save(&mut self) {
        if !self.dirty || self.last_save.elapsed() < SAVE_EVERY {
            return;
        }
        match self.store.save(&self.session) {
            Ok(()) => {
                self.dirty = false;
                self.last_save = Instant::now();
            }
            Err(error) => log::debug(format!("meeting: 保存失败 ({error})")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line_at(t: f64, text: &str) -> TranscriptLine {
        TranscriptLine {
            id: new_line_id(),
            t,
            src: text.into(),
            ..TranscriptLine::default()
        }
    }

    #[test]
    fn lines_are_kept_in_time_order() {
        let mut lines = Vec::new();
        insert_line(&mut lines, line_at(5.0, "第三句"));
        insert_line(&mut lines, line_at(1.0, "第一句"));
        insert_line(&mut lines, line_at(3.0, "第二句"));
        let times: Vec<f64> = lines.iter().map(|line| line.t).collect();
        assert_eq!(times, vec![1.0, 3.0, 5.0]);
    }

    #[test]
    fn heard_line_maps_channel_and_language() {
        let heard = HeardLine {
            source: AudioSource::Mic,
            text: "你好".into(),
            lang: "zh-CN".into(),
            start: 1.234,
            end: 2.345,
            voice: Some(3),
            fixes: Vec::new(),
        };
        let line = line_from_heard(&heard, "en", MeetingMode::Online);
        assert_eq!(line.speaker, "me");
        assert_eq!(line.t, 1.23);
        assert_eq!(line.end, Some(2.35));
        assert_eq!(line.voice, Some(3));
        assert_eq!(line.fixes, None);
        assert_eq!(line.src_lang, "zh-CN");
        assert_eq!(line.dst_lang, "en");
        assert_eq!(line.id.len(), 12);
        assert!(line.id.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn room_mode_treats_the_mic_as_many_speakers() {
        let heard = HeardLine {
            source: AudioSource::Mic,
            text: "大家好".into(),
            lang: "zh-CN".into(),
            start: 0.5,
            end: 1.5,
            voice: Some(2),
            fixes: Vec::new(),
        };
        let line = line_from_heard(&heard, "en", MeetingMode::Room);
        assert_eq!(line.speaker, "them");
        assert_eq!(line.voice, Some(2));
    }

    #[test]
    fn states_have_stable_ids_for_the_ui() {
        assert_eq!(MeetingState::Idle.id(), "idle");
        assert_eq!(MeetingState::Listening.id(), "listening");
        assert_eq!(MeetingState::Paused.id(), "paused");
    }
}
