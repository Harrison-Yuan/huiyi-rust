//! 实时收听：两路 16 kHz 帧分别送进 Silero VAD，切句后交给识别器。
//!
//! 两路各有自己的 VAD 和断句时间轴，共用同一个识别器；识别在单独的工作线程里做，
//! 不阻塞采集回调。有人正在说话时，每约 600 ms 把最近几秒重新识别一次，作为实时草稿。
//! 参考实现：`huiyi/src/HuiYi.Core/Speech/ListenEngine.cs`。

use crate::asr::{Recognizer, SAMPLE_RATE};
use crate::audio::{AudioFrame, AudioSource};
use crate::diarize::{Tagger, Voiceprints};
use crate::error::Result;
use crate::glossary::Glossary;
use crate::models::{AsrModel, ModelStore};
use crate::session::LineFix;
use crate::vad::{Vad, VadOptions};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// 实时草稿的刷新间隔。
const PARTIAL_EVERY: Duration = Duration::from_millis(600);
/// 草稿只识别最近这么多秒：长句每次刷新都整段解码太贵。
const PARTIAL_SECONDS: usize = 6;

/// 一段被 VAD 切出来的语音。
#[derive(Clone, Debug)]
pub struct SpeechSegment {
    pub source: AudioSource,
    /// 16 kHz 单声道样本，可直接送去识别。
    pub samples: Vec<f32>,
    /// 起点，从开始收听算起的秒数。
    pub start: f64,
    /// 终点，从开始收听算起的秒数。
    pub end: f64,
}

impl SpeechSegment {
    pub fn seconds(&self) -> f64 {
        self.end - self.start
    }
}

/// 一句识别完成的语音。
#[derive(Clone, Debug)]
pub struct HeardLine {
    pub source: AudioSource,
    pub text: String,
    pub lang: String,
    /// 从开始收听算起的秒数。
    pub start: f64,
    pub end: f64,
    /// 声纹分出来的声音编号（从 0 开始）；没启用分人时为 None。
    pub voice: Option<i32>,
    /// 词库改过的词。
    pub fixes: Vec<LineFix>,
}

/// 收听过程中产生的事件。
#[derive(Clone, Debug)]
pub enum ListenEvent {
    /// 正在说的这一句的草稿。
    Partial {
        source: AudioSource,
        text: String,
        lang: String,
        start: f64,
    },
    /// 一句说完的最终结果。
    Final(HeardLine),
}

/// 单路通道的时间轴：跳过（暂停、关闭麦克风）与送入 VAD 的样本数。
///
/// 暂停时只 `skip`、不产生片段；恢复后 `advance` 接着数。这样 VAD 给出的相对位置
/// 换算出来始终是「从开始收听算起」的绝对秒数，暂停前后不会跳变。
#[derive(Clone, Copy, Debug, Default)]
pub struct Timeline {
    skipped: i64,
    fed: i64,
}

impl Timeline {
    /// 跳过一批样本：只推进时间，不送进 VAD。
    pub fn skip(&mut self, samples: usize) {
        self.skipped += samples as i64;
    }

    /// 送入一批样本：推进时间并计数。
    pub fn advance(&mut self, samples: usize) {
        self.fed += samples as i64;
    }

    /// 已处理的总样本数（含跳过的）。
    pub fn position(&self) -> i64 {
        self.skipped + self.fed
    }

    /// 相对输入采样率的位置换算成秒；VAD 片段用它对齐绝对时间。
    pub fn seconds(&self) -> f64 {
        self.position() as f64 / SAMPLE_RATE as f64
    }

    pub fn skipped(&self) -> i64 {
        self.skipped
    }
}

/// 单路（麦克风或系统声音）的 VAD。
pub struct ChannelListener {
    source: AudioSource,
    vad: Vad,
    timeline: Timeline,
}

impl ChannelListener {
    pub fn create(store: &ModelStore, source: AudioSource, options: VadOptions) -> Result<Self> {
        Ok(Self {
            source,
            vad: Vad::create(store, options)?,
            timeline: Timeline::default(),
        })
    }

    pub fn source(&self) -> AudioSource {
        self.source
    }

    /// 已处理的样本数（含跳过的），用来算片段的绝对时间。
    pub fn position(&self) -> i64 {
        self.timeline.position()
    }

    pub fn detected(&self) -> bool {
        self.vad.detected()
    }

    /// 送入一块 16 kHz 音频，返回这一块切好的片段。
    pub fn push(&mut self, samples: &[f32]) -> Vec<SpeechSegment> {
        self.timeline.advance(samples.len());
        self.vad.accept(samples);
        self.take()
    }

    /// 通道暂时关闭：只推进时间轴，不产生片段。
    pub fn skip(&mut self, samples: usize) {
        self.timeline.skip(samples);
    }

    /// 结束输入时把仍在说话的部分也交出来。
    pub fn flush(&mut self) -> Vec<SpeechSegment> {
        self.vad.flush();
        self.take()
    }

    fn take(&self) -> Vec<SpeechSegment> {
        self.vad
            .take_ready()
            .into_iter()
            .map(|(start, samples)| {
                let start = (self.timeline.skipped() + start.max(0)) as f64 / SAMPLE_RATE as f64;
                let end = start + samples.len() as f64 / SAMPLE_RATE as f64;
                SpeechSegment {
                    source: self.source,
                    samples,
                    start,
                    end,
                }
            })
            .collect()
    }

    pub fn clear(&self) {
        self.vad.clear();
    }
}

/// 双通道收听：麦克风与系统声音各自断句，互不干扰（只有 VAD，不做识别）。
pub struct SegmentEngine {
    mic: ChannelListener,
    system: ChannelListener,
    mic_enabled: bool,
}

impl SegmentEngine {
    pub fn create(store: &ModelStore) -> Result<Self> {
        let options = VadOptions::default();
        Ok(Self {
            mic: ChannelListener::create(store, AudioSource::Mic, options)?,
            system: ChannelListener::create(store, AudioSource::System, options)?,
            mic_enabled: true,
        })
    }

    pub fn set_mic_enabled(&mut self, enabled: bool) {
        self.mic_enabled = enabled;
    }

    pub fn mic_enabled(&self) -> bool {
        self.mic_enabled
    }

    /// 按帧来源送进对应通道；麦克风关闭时只推进时间轴。
    pub fn push(&mut self, frame: &AudioFrame) -> Vec<SpeechSegment> {
        match frame.source {
            AudioSource::Mic if self.mic_enabled => self.mic.push(&frame.samples),
            AudioSource::Mic => {
                self.mic.skip(frame.samples.len());
                Vec::new()
            }
            AudioSource::System => self.system.push(&frame.samples),
        }
    }

    /// 结束收听：把两路还在说话的部分都交出来。
    pub fn flush(&mut self) -> Vec<SpeechSegment> {
        let mut segments = self.mic.flush();
        segments.extend(self.system.flush());
        segments.sort_by(|a, b| {
            a.start
                .partial_cmp(&b.start)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        segments
    }

    pub fn clear(&self) {
        self.mic.clear();
        self.system.clear();
    }
}

struct Channel {
    listener: ChannelListener,
    /// 这一句从开始到现在的样本，用来生成实时草稿。
    partial: Vec<f32>,
    last_partial: Option<Instant>,
}

enum Job {
    Partial {
        source: AudioSource,
        samples: Vec<f32>,
        start: f64,
    },
    Final {
        source: AudioSource,
        samples: Vec<f32>,
        start: f64,
        end: f64,
    },
}

/// 完整的实时收听：VAD → 识别，两路并行输入、串行解码。
pub struct ListenEngine {
    mic: Channel,
    system: Channel,
    mic_enabled: bool,
    sender: Option<Sender<Job>>,
    worker: Option<JoinHandle<()>>,
    events: Arc<Mutex<Vec<ListenEvent>>>,
}

impl ListenEngine {
    /// 创建时会加载识别模型（约 240 MB），模型未下载时返回明确错误。
    pub fn create(
        store: &ModelStore,
        model: AsrModel,
        threads: usize,
        language: Option<&str>,
    ) -> Result<Self> {
        Self::create_with(store, model, threads, language, false, false)
    }

    /// `speaker_voices` 打开声纹分人，`glossary` 打开词库纠正。
    pub fn create_with(
        store: &ModelStore,
        model: AsrModel,
        threads: usize,
        language: Option<&str>,
        speaker_voices: bool,
        glossary: bool,
    ) -> Result<Self> {
        let recognizer = Arc::new(Recognizer::create(store, model, threads, language)?);
        let voiceprints = if speaker_voices {
            match Voiceprints::create(store) {
                Ok(prints) => Some(Arc::new(prints)),
                Err(error) => {
                    crate::log::debug(format!("voices: 声纹不可用 ({error})"));
                    None
                }
            }
        } else {
            None
        };
        let glossary = if glossary {
            let loaded = Glossary::load(&crate::glossary::file_in(&crate::paths::paths().roaming));
            if loaded.is_empty() {
                None
            } else {
                Some(Arc::new(loaded))
            }
        } else {
            None
        };
        let (sender, receiver) = mpsc::channel::<Job>();
        let events = Arc::new(Mutex::new(Vec::new()));
        let worker_events = Arc::clone(&events);
        let worker = thread::Builder::new()
            .name("huiyi-listen".into())
            .spawn(move || run_worker(receiver, recognizer, worker_events, voiceprints, glossary))
            .map_err(|error| {
                crate::error::CoreError::Message(format!("无法启动识别线程：{error}"))
            })?;
        let options = VadOptions::default();
        Ok(Self {
            mic: Channel {
                listener: ChannelListener::create(store, AudioSource::Mic, options)?,
                partial: Vec::new(),
                last_partial: None,
            },
            system: Channel {
                listener: ChannelListener::create(store, AudioSource::System, options)?,
                partial: Vec::new(),
                last_partial: None,
            },
            mic_enabled: true,
            sender: Some(sender),
            worker: Some(worker),
            events,
        })
    }

    pub fn set_mic_enabled(&mut self, enabled: bool) {
        self.mic_enabled = enabled;
        if !enabled {
            self.mic.partial.clear();
            self.mic.last_partial = None;
        }
    }

    pub fn mic_enabled(&self) -> bool {
        self.mic_enabled
    }

    /// 送入一帧；识别结果稍后通过 `drain` 取走。
    pub fn push(&mut self, frame: &AudioFrame) {
        let Some(sender) = self.sender.clone() else {
            return;
        };
        let channel = match frame.source {
            AudioSource::Mic if self.mic_enabled => &mut self.mic,
            AudioSource::Mic => {
                self.mic.listener.skip(frame.samples.len());
                return;
            }
            AudioSource::System => &mut self.system,
        };

        // 草稿缓冲：只留最近几秒。
        channel.partial.extend_from_slice(&frame.samples);
        let cap = PARTIAL_SECONDS * SAMPLE_RATE as usize;
        if channel.partial.len() > cap {
            let excess = channel.partial.len() - cap;
            channel.partial.drain(..excess);
        }

        let segments = channel.listener.push(&frame.samples);
        if !segments.is_empty() {
            // 这一句结束了：草稿作废，等下一句重新开始。
            channel.partial.clear();
            channel.last_partial = None;
            for segment in segments {
                let _ = sender.send(Job::Final {
                    source: segment.source,
                    samples: segment.samples,
                    start: segment.start,
                    end: segment.end,
                });
            }
            return;
        }

        if !channel.listener.detected() || channel.partial.is_empty() {
            return;
        }
        let now = Instant::now();
        let due = channel
            .last_partial
            .map(|last| now.duration_since(last) >= PARTIAL_EVERY)
            .unwrap_or(true);
        if !due {
            return;
        }
        channel.last_partial = Some(now);
        let end = channel.listener.position() as f64 / SAMPLE_RATE as f64;
        let start = end - channel.partial.len() as f64 / SAMPLE_RATE as f64;
        let _ = sender.send(Job::Partial {
            source: channel.listener.source(),
            samples: channel.partial.clone(),
            start,
        });
    }

    /// 取走已经就绪的事件；通常每帧调用一次。
    pub fn drain(&self) -> Vec<ListenEvent> {
        match self.events.lock() {
            Ok(mut events) => std::mem::take(&mut *events),
            Err(poisoned) => std::mem::take(&mut *poisoned.into_inner()),
        }
    }

    /// 结束收听：把两路仍在说的内容也识别完，并等识别线程退出。
    pub fn finish(&mut self) {
        let Some(sender) = self.sender.take() else {
            return;
        };
        let mic = self.mic.listener.flush();
        let system = self.system.listener.flush();
        for segment in mic.into_iter().chain(system) {
            let _ = sender.send(Job::Final {
                source: segment.source,
                samples: segment.samples,
                start: segment.start,
                end: segment.end,
            });
        }
        drop(sender);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        self.mic.partial.clear();
        self.system.partial.clear();
    }
}

impl Drop for ListenEngine {
    fn drop(&mut self) {
        self.finish();
    }
}

fn run_worker(
    receiver: Receiver<Job>,
    recognizer: Arc<Recognizer>,
    events: Arc<Mutex<Vec<ListenEvent>>>,
    voices: Option<Arc<Voiceprints>>,
    glossary: Option<Arc<Glossary>>,
) {
    let mut tagger = Tagger::with_default_threshold();
    while let Ok(job) = receiver.recv() {
        let found = match job {
            Job::Partial {
                source,
                samples,
                start,
            } => {
                let recognized = recognizer.recognize(&samples);
                let (text, _) = apply_glossary(&glossary, &recognized.text);
                if text.is_empty() {
                    Vec::new()
                } else {
                    vec![ListenEvent::Partial {
                        source,
                        text,
                        lang: recognized.lang,
                        start,
                    }]
                }
            }
            Job::Final {
                source,
                samples,
                start,
                end,
            } => {
                // 两个人接着说话、中间没有停顿时，VAD 会并成一句；
                // 句内声纹突变就在这里切开，各自识别、各自分人。
                let cuts = voices
                    .as_ref()
                    .map(|prints| prints.find_changes(&samples))
                    .unwrap_or_default();
                let mut pieces = Vec::with_capacity(cuts.len() + 1);
                let mut from = 0;
                for cut in cuts {
                    if cut > from && cut < samples.len() {
                        pieces.push((from, cut));
                        from = cut;
                    }
                }
                pieces.push((from, samples.len()));
                let mut found = Vec::new();
                for (from, to) in pieces {
                    let slice = &samples[from..to];
                    let recognized = recognizer.recognize(slice);
                    let (text, fixes) = apply_glossary(&glossary, &recognized.text);
                    if text.is_empty() {
                        continue;
                    }
                    // 声纹只在完整句子上算；太短的句子 embed 会直接返回 None。
                    let voice = voices
                        .as_ref()
                        .and_then(|prints| prints.embed(slice))
                        .map(|embedding| tagger.assign(&embedding));
                    let offset = from as f64 / SAMPLE_RATE as f64;
                    let part_end = start + to as f64 / SAMPLE_RATE as f64;
                    found.push(ListenEvent::Final(HeardLine {
                        source,
                        text,
                        lang: recognized.lang,
                        start: start + offset,
                        end: if to == samples.len() { end } else { part_end },
                        voice,
                        fixes,
                    }));
                }
                found
            }
        };
        if !found.is_empty() {
            let mut queued = match events.lock() {
                Ok(events) => events,
                Err(poisoned) => poisoned.into_inner(),
            };
            queued.extend(found);
        }
    }
}

fn apply_glossary(glossary: &Option<Arc<Glossary>>, text: &str) -> (String, Vec<LineFix>) {
    match glossary {
        Some(glossary) => glossary.apply(text),
        None => (text.to_string(), Vec::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segment_seconds_is_end_minus_start() {
        let segment = SpeechSegment {
            source: AudioSource::System,
            samples: vec![0.0; 16_000],
            start: 1.5,
            end: 2.5,
        };
        assert!((segment.seconds() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn heard_line_keeps_source_and_time() {
        let line = HeardLine {
            source: AudioSource::Mic,
            text: "你好".into(),
            lang: "zh-CN".into(),
            start: 2.0,
            end: 3.5,
            voice: None,
            fixes: Vec::new(),
        };
        assert_eq!(line.source, AudioSource::Mic);
        assert!((line.end - line.start - 1.5).abs() < 1e-9);
    }

    #[test]
    fn paused_samples_keep_the_timeline_moving() {
        // 送 1 秒 → 暂停 2 秒（只在时间轴上跳过）→ 再送 1 秒。
        let mut timeline = Timeline::default();
        timeline.advance(16_000);
        assert!((timeline.seconds() - 1.0).abs() < 1e-9);

        timeline.skip(32_000);
        assert!((timeline.seconds() - 3.0).abs() < 1e-9);
        // 跳过不算「送进 VAD」，恢复后 VAD 自己的相对位置仍从 1 秒接着数。
        assert_eq!(timeline.position(), 48_000);

        timeline.advance(16_000);
        assert!((timeline.seconds() - 4.0).abs() < 1e-9);
    }

    #[test]
    fn skipping_does_not_shift_back_the_next_segment() {
        // VAD 给出的片段相对位置加上「跳过的样本数」，才是绝对起点。
        let mut timeline = Timeline::default();
        timeline.skip(16_000);
        // VAD 在恢复后 0.5 秒处切出一句，绝对起点应该是 1.5 秒。
        let start = (timeline.skipped() + 8_000) as f64 / SAMPLE_RATE as f64;
        assert!((start - 1.5).abs() < 1e-9);
    }
}
