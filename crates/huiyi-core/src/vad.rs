//! Silero VAD：把 16 kHz 音频流切成语音片段。
//!
//! 参考实现：`huiyi/src/HuiYi.Core/Speech/ListenEngine.cs` 里的 VAD 用法。

use crate::asr::SAMPLE_RATE;
use crate::error::{CoreError, Result};
use crate::models::ModelStore;
use sherpa_onnx::{SileroVadModelConfig, VadModelConfig, VoiceActivityDetector};

/// VAD 参数；默认值对应实时收听：半秒静音断句，最长 12 秒强制切开。
#[derive(Clone, Copy, Debug)]
pub struct VadOptions {
    pub threshold: f32,
    pub min_silence_duration: f32,
    pub min_speech_duration: f32,
    pub max_speech_duration: f32,
    pub window_size: i32,
    /// 内部环形缓冲的秒数，至少覆盖最长语音。
    pub buffer_seconds: f32,
}

impl Default for VadOptions {
    fn default() -> Self {
        Self {
            threshold: 0.5,
            min_silence_duration: 0.5,
            min_speech_duration: 0.25,
            max_speech_duration: 12.0,
            window_size: 512,
            buffer_seconds: 30.0,
        }
    }
}

/// Silero VAD 包装。
pub struct Vad {
    inner: VoiceActivityDetector,
    options: VadOptions,
}

impl Vad {
    pub fn create(store: &ModelStore, options: VadOptions) -> Result<Self> {
        if !store.is_vad_ready() {
            return Err(CoreError::Message("Silero VAD 模型尚未下载".into()));
        }
        let config = VadModelConfig {
            silero_vad: SileroVadModelConfig {
                model: Some(
                    store
                        .path_of("silero_vad.onnx")
                        .to_string_lossy()
                        .into_owned(),
                ),
                threshold: options.threshold,
                min_silence_duration: options.min_silence_duration,
                min_speech_duration: options.min_speech_duration,
                max_speech_duration: options.max_speech_duration,
                window_size: options.window_size,
            },
            sample_rate: SAMPLE_RATE as i32,
            num_threads: 1,
            provider: Some("cpu".into()),
            debug: false,
            ..Default::default()
        };
        let inner = VoiceActivityDetector::create(&config, options.buffer_seconds)
            .ok_or_else(|| CoreError::Message("无法加载 Silero VAD 模型".into()))?;
        Ok(Self { inner, options })
    }

    pub fn options(&self) -> VadOptions {
        self.options
    }

    /// 送入一块 16 kHz 单声道音频；切出的片段会自动排进队列。
    pub fn accept(&self, samples: &[f32]) {
        if !samples.is_empty() {
            self.inner.accept_waveform(samples);
        }
    }

    /// 当前是否处于语音中（尚未断句）。
    pub fn detected(&self) -> bool {
        self.inner.detected()
    }

    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    /// 取出队首片段及其在输入流里的起点（样本数）；调用前需要先 `front` 再 `pop`，这里一并处理。
    pub fn pop_ready(&self) -> Option<(i64, Vec<f32>)> {
        let segment = self.inner.front()?;
        let start = segment.start();
        let samples = segment.samples().to_vec();
        drop(segment);
        self.inner.pop();
        Some((start, samples))
    }

    /// 取出当前所有已切好的片段。
    pub fn take_ready(&self) -> Vec<(i64, Vec<f32>)> {
        let mut segments = Vec::new();
        while let Some(segment) = self.pop_ready() {
            segments.push(segment);
        }
        segments
    }

    /// 结束输入时把仍在说话的部分也交出来。
    pub fn flush(&self) {
        self.inner.flush();
    }

    pub fn clear(&self) {
        self.inner.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_force_a_break_at_twelve_seconds() {
        let options = VadOptions::default();
        assert_eq!(options.max_speech_duration, 12.0);
        assert!(options.min_silence_duration > 0.0);
        assert!(options.buffer_seconds > options.max_speech_duration);
    }

    #[test]
    fn missing_vad_model_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let store = ModelStore::new(dir.path());
        assert!(Vad::create(&store, VadOptions::default()).is_err());
    }
}
