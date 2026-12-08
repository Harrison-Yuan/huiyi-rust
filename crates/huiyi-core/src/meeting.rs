//! 一场会议的控制器：收听 → 逐字稿 → 定时写 `session.json`。
//!
//! 与 C# 版一样，控制器本身不依赖界面；Tauri 把它的状态和逐字稿转成事件发给界面。
//! 参考实现：`huiyi/src/HuiYi.Core/MeetingController.cs`、`Sessions.cs`。

use crate::audio::{AudioFrame, AudioSource};
use crate::error::Result;
use crate::listen::{HeardLine, ListenEngine, ListenEvent};
use crate::log;
use crate::session::{Session, SessionStore, TranscriptLine};
use chrono::Utc;
use std::time::{Duration, Instant};

/// 逐字稿最多每 2 秒落盘一次，避免频繁写文件。
const SAVE_EVERY: Duration = Duration::from_secs(2);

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

/// 控制器产出的增量，交给 Tauri 转发给界面。
#[derive(Clone, Debug)]
pub enum MeetingEvent {
    /// 正在说的这一句。
    Partial {
        source: AudioSource,
        text: String,
        lang: String,
        start: f64,
    },
    /// 新写入逐字稿的一行。
    Line(TranscriptLine),
    State(MeetingState),
}

/// 把识别结果变成 `session.json` 里的一行。
fn line_from_heard(heard: &HeardLine, dst_lang: &str) -> TranscriptLine {
    TranscriptLine {
        id: new_line_id(),
        t: round2(heard.start),
        speaker: match heard.source {
            AudioSource::Mic => "me".into(),
            AudioSource::System => "them".into(),
        },
        src: heard.text.clone(),
        src_lang: heard.lang.clone(),
        dst_lang: dst_lang.to_string(),
        end: Some(round2(heard.end)),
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
}

impl MeetingController {
    /// `dst_lang` 是逐字稿译文的目标语言；翻译在下一阶段接上，先按设置记下来。
    pub fn start(
        store: SessionStore,
        listen: ListenEngine,
        dst_lang: impl Into<String>,
    ) -> Result<Self> {
        let now = Utc::now();
        let mut id = Session::new_live_id(now);
        // 同一秒开两场：id 也要唯一。
        while store.all().iter().any(|session| session.id == id) {
            id.push('b');
        }
        let session = Session::new(id, Session::default_title(now), now);
        // 先把文件夹和空记录写下来：中途崩溃也能看到这场会议还在进行。
        store.save(&session)?;
        log::debug(format!("meeting: 开始 {}", session.id));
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
            dst_lang: dst_lang.into(),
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
        self.listen.push(frame);
        let events = self.collect_listen_events();
        self.maybe_save();
        events
    }

    /// 暂停或继续；返回新状态。
    pub fn set_paused(&mut self, paused: bool) -> MeetingState {
        match (paused, self.state) {
            (true, MeetingState::Listening) => {
                self.state = MeetingState::Paused;
                self.paused_at = Some(Instant::now());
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

    /// 结束会议：把还在说的内容识别完、写盘；空会议直接删掉。
    /// 返回保存的会议 id（空会议为 None）和最后一批逐字稿事件。
    pub fn stop(&mut self) -> Result<(Option<String>, Vec<MeetingEvent>)> {
        self.state = MeetingState::Ending;
        self.listen.finish();
        let events = self.collect_listen_events();
        self.paused_at = None;
        self.session.ended_at = Some(Utc::now());

        let saved = if self.session.lines.is_empty() {
            let folder = self.store.folder(&self.session.id);
            if let Err(error) = std::fs::remove_dir_all(&folder) {
                log::debug(format!("meeting: 删除空会议失败 ({error})"));
            }
            log::debug(format!("meeting: 空会议不保存 {}", self.session.id));
            None
        } else {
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
                } => events.push(MeetingEvent::Partial {
                    source,
                    text,
                    lang,
                    start,
                }),
                ListenEvent::Final(heard) => {
                    let line = line_from_heard(&heard, &self.dst_lang);
                    insert_line(&mut self.session.lines, line.clone());
                    self.dirty = true;
                    events.push(MeetingEvent::Line(line));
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
        };
        let line = line_from_heard(&heard, "en");
        assert_eq!(line.speaker, "me");
        assert_eq!(line.t, 1.23);
        assert_eq!(line.end, Some(2.35));
        assert_eq!(line.src_lang, "zh-CN");
        assert_eq!(line.dst_lang, "en");
        assert_eq!(line.id.len(), 12);
        assert!(line.id.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn states_have_stable_ids_for_the_ui() {
        assert_eq!(MeetingState::Idle.id(), "idle");
        assert_eq!(MeetingState::Listening.id(), "listening");
        assert_eq!(MeetingState::Paused.id(), "paused");
    }
}
