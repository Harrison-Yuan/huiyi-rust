//! 实时收听：两路 16 kHz 帧分别送进 Silero VAD，切成语音片段。
//!
//! 这一层只知道“哪里有人在说话”，不做识别；识别与逐字稿属于下一阶段。
//! 参考实现：`huiyi/src/HuiYi.Core/Speech/ListenEngine.cs`。

use crate::asr::SAMPLE_RATE;
use crate::audio::{AudioFrame, AudioSource};
use crate::error::Result;
use crate::models::ModelStore;
use crate::vad::{Vad, VadOptions};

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

/// 单路（麦克风或系统声音）的 VAD。
pub struct ChannelListener {
    source: AudioSource,
    vad: Vad,
    /// 因为通道关闭而跳过、没有送进 VAD 的样本数，用来保持时间轴对齐。
    skipped: i64,
}

impl ChannelListener {
    pub fn create(store: &ModelStore, source: AudioSource, options: VadOptions) -> Result<Self> {
        Ok(Self {
            source,
            vad: Vad::create(store, options)?,
            skipped: 0,
        })
    }

    pub fn source(&self) -> AudioSource {
        self.source
    }

    /// 送入一块 16 kHz 音频，返回这一块切好的片段。
    pub fn push(&mut self, samples: &[f32]) -> Vec<SpeechSegment> {
        self.vad.accept(samples);
        self.take()
    }

    /// 通道暂时关闭：只推进时间轴，不产生片段。
    pub fn skip(&mut self, samples: usize) {
        self.skipped += samples as i64;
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
                let start = (self.skipped + start.max(0)) as f64 / SAMPLE_RATE as f64;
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

/// 双通道收听：麦克风与系统声音各自断句，互不干扰。
pub struct ListenEngine {
    mic: ChannelListener,
    system: ChannelListener,
    mic_enabled: bool,
}

impl ListenEngine {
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
}
