//! 离线语音识别：sherpa-onnx 包装，默认 SenseVoice，可选 Whisper。
//!
//! 识别只接受 16 kHz 单声道 f32；调用方负责把系统声音或麦克风重采样到该格式。
//! 参考实现：`huiyi/src/HuiYi.Core/Speech/Recognizer.cs`。

use crate::audio::LinearResampler;
use crate::error::{CoreError, Result};
use crate::models::{AsrModel, ModelStore};
use sherpa_onnx::{
    OfflineRecognizerConfig, OfflineSenseVoiceModelConfig, OfflineWhisperModelConfig, Wave,
};
use std::path::Path;
use std::sync::Mutex;

/// 识别与 VAD 都固定使用 16 kHz 单声道。
pub const SAMPLE_RATE: u32 = 16_000;

/// 一次识别结果。`tokens` 与 `times` 一一对应，时间从片段开头算起（秒）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recognized {
    pub text: String,
    pub lang: String,
    pub tokens: Vec<String>,
    pub times: Vec<f32>,
}

/// 离线识别器；内部串行解码，可跨线程共享。
pub struct Recognizer {
    model: AsrModel,
    language: Option<String>,
    inner: sherpa_onnx::OfflineRecognizer,
    gate: Mutex<()>,
}

impl Recognizer {
    /// 模型未下载或文件不完整时返回错误，调用方应先 `ModelStore::ensure`。
    pub fn create(
        store: &ModelStore,
        model: AsrModel,
        threads: usize,
        language: Option<&str>,
    ) -> Result<Self> {
        if !store.is_ready(model) {
            return Err(CoreError::Message(format!(
                "{} 的模型文件不完整，请先下载",
                model.display_name()
            )));
        }
        let language = language
            .map(str::trim)
            .filter(|value| !value.is_empty() && !value.eq_ignore_ascii_case("auto"))
            .map(str::to_string);

        let mut config = OfflineRecognizerConfig::default();
        config.feat_config.sample_rate = SAMPLE_RATE as i32;
        config.feat_config.feature_dim = 80;
        config.decoding_method = Some("greedy_search".into());
        config.model_config.num_threads = threads.max(1) as i32;
        config.model_config.provider = Some("cpu".into());
        config.model_config.debug = false;

        if model.is_whisper() {
            let base = model == AsrModel::WhisperBase;
            let encoder = if base {
                "whisper-base/base-encoder.int8.onnx"
            } else {
                "whisper-small/small-encoder.int8.onnx"
            };
            let decoder = if base {
                "whisper-base/base-decoder.int8.onnx"
            } else {
                "whisper-small/small-decoder.int8.onnx"
            };
            let tokens = if base {
                "whisper-base/base-tokens.txt"
            } else {
                "whisper-small/small-tokens.txt"
            };
            config.model_config.whisper = OfflineWhisperModelConfig {
                encoder: Some(path_string(store, encoder)),
                decoder: Some(path_string(store, decoder)),
                language: Some(whisper_language_code(language.as_deref())),
                task: Some("transcribe".into()),
                tail_paddings: -1,
                ..Default::default()
            };
            config.model_config.tokens = Some(path_string(store, tokens));
        } else {
            config.model_config.sense_voice = OfflineSenseVoiceModelConfig {
                model: Some(path_string(store, "sense-voice/model.int8.onnx")),
                language: Some("auto".into()),
                use_itn: true,
            };
            config.model_config.tokens = Some(path_string(store, "sense-voice/tokens.txt"));
        }

        let inner = sherpa_onnx::OfflineRecognizer::create(&config)
            .ok_or_else(|| CoreError::Message(format!("无法加载 {} 模型", model.display_name())))?;
        Ok(Self {
            model,
            language,
            inner,
            gate: Mutex::new(()),
        })
    }

    pub fn model(&self) -> AsrModel {
        self.model
    }

    /// 识别一段 16 kHz 单声道音频；静音或过短时返回空结果，不进入解码。
    pub fn recognize(&self, samples: &[f32]) -> Recognized {
        if is_silent(samples) {
            return Recognized::default();
        }
        let _guard = self
            .gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let stream = self.inner.create_stream();
        stream.accept_waveform(SAMPLE_RATE as i32, samples);
        self.inner.decode(&stream);
        let Some(result) = stream.get_result() else {
            return Recognized::default();
        };
        let text = result.text.trim().to_string();
        let lang = match &self.language {
            Some(language) => normalize_lang(language),
            None => normalize_lang(&result.lang),
        };
        Recognized {
            text,
            lang,
            tokens: result.tokens,
            times: result.timestamps.unwrap_or_default(),
        }
    }
}

fn path_string(store: &ModelStore, relative_path: &str) -> String {
    store.path_of(relative_path).to_string_lossy().into_owned()
}

/// 读取单声道 WAV；立体声或多声道文件由调用方先转换。
pub struct WaveData {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

pub fn read_wave(path: &Path) -> Result<WaveData> {
    let wave = Wave::read(&path.to_string_lossy()).ok_or_else(|| {
        CoreError::Message(format!(
            "无法读取 WAV（需要单声道 PCM）：{}",
            path.display()
        ))
    })?;
    Ok(WaveData {
        samples: wave.samples().to_vec(),
        sample_rate: wave.sample_rate() as u32,
    })
}

/// 读取 WAV 并转换成识别需要的 16 kHz 单声道。
pub fn read_wave_16k(path: &Path) -> Result<Vec<f32>> {
    let wave = read_wave(path)?;
    Ok(to_16k(wave.samples, wave.sample_rate))
}

/// 把任意采样率降到 16 kHz；已是 16 kHz 时原样返回。
pub fn to_16k(samples: Vec<f32>, sample_rate: u32) -> Vec<f32> {
    if sample_rate == 0 || sample_rate == SAMPLE_RATE {
        return samples;
    }
    LinearResampler::new(sample_rate, SAMPLE_RATE).process(&samples)
}

/// 数字静音（被静音的麦克风、补零的空隙）或过短片段直接跳过：解码器会在上面除零。
pub fn is_silent(samples: &[f32]) -> bool {
    samples.len() < (SAMPLE_RATE as usize / 10) || !samples.iter().any(|value| value.abs() > 1e-5)
}

/// 把识别器返回的语言标签（如 `<|zh|>`、`zh`）归一成项目里的写法。
pub fn normalize_lang(tag: &str) -> String {
    let tag = tag
        .trim()
        .trim_matches(|c| c == '<' || c == '|' || c == '>');
    match tag.to_ascii_lowercase().as_str() {
        "zh" | "zh-cn" | "cmn" => "zh-CN".into(),
        "zh-tw" | "zh-hant" => "zh-TW".into(),
        "en" | "en-us" | "en-gb" => "en".into(),
        "ja" | "jp" => "ja".into(),
        "ko" | "kr" => "ko".into(),
        "yue" => "yue".into(),
        "" => String::new(),
        other => other.to_string(),
    }
}

/// 把项目语言码换成 Whisper 需要的 ISO 639-1；`auto` 返回空串。
pub fn whisper_language_code(code: Option<&str>) -> String {
    let Some(code) = code.map(str::trim).filter(|value| !value.is_empty()) else {
        return String::new();
    };
    if code.eq_ignore_ascii_case("auto") {
        return String::new();
    }
    let lower = code.to_ascii_lowercase();
    if lower.starts_with("zh") {
        return "zh".into();
    }
    match lower.split('-').next() {
        Some(prefix) if !prefix.is_empty() => prefix.to_string(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whisper_language_code_normalizes_project_codes() {
        assert_eq!(whisper_language_code(Some("zh-CN")), "zh");
        assert_eq!(whisper_language_code(Some("zh-TW")), "zh");
        assert_eq!(whisper_language_code(Some("en-US")), "en");
        assert_eq!(whisper_language_code(Some("de")), "de");
        assert_eq!(whisper_language_code(Some("auto")), "");
        assert_eq!(whisper_language_code(None), "");
    }

    #[test]
    fn recognizer_language_tags_are_normalized() {
        assert_eq!(normalize_lang("<|zh|>"), "zh-CN");
        assert_eq!(normalize_lang("<|en|>"), "en");
        assert_eq!(normalize_lang("ja"), "ja");
        assert_eq!(normalize_lang(""), "");
    }

    #[test]
    fn silence_and_clips_are_guarded() {
        assert!(is_silent(&[]));
        assert!(is_silent(&vec![0.0f32; SAMPLE_RATE as usize]));
        assert!(is_silent(&vec![0.1f32; 100]));
        assert!(!is_silent(&vec![0.1f32; SAMPLE_RATE as usize]));
    }

    #[test]
    fn missing_wave_is_an_error() {
        assert!(read_wave_16k(Path::new("/nonexistent/huiyi.wav")).is_err());
    }

    #[test]
    fn to_16k_keeps_16k_and_downmixes_48k() {
        let kept = to_16k(vec![0.25; 160], 16_000);
        assert_eq!(kept.len(), 160);
        let down = to_16k(vec![0.25; 4800], 48_000);
        assert!((down.len() as i64 - 1600).abs() <= 2);
    }
}
