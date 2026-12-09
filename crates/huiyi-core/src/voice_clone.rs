//! 云端音色克隆（「我的声音」）：把用户的一段朗读上传到云端复刻音色，
//! 同传时用复刻出来的声音朗读译文。
//!
//! 参考实现：`huiyi/src/HuiYi.Core/VoiceClone.cs`。这里做三件事：
//! 1. 平台元数据（硅基流动 / 阿里云百炼 / MiniMax）与模型清单；
//! 2. 设置读写（存在 `settings.json` 的 `voiceClone` 里，密钥不落盘）；
//! 3. 复刻与合成的 HTTP 协议，统一输出 24 kHz 单声道 PCM。
//!
//! 密钥只从平台密钥存储读，日志不写密钥、朗读文本与音频内容。

use crate::settings::{AppSettings, AiProvider};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;

/// 云端合成固定输出 24 kHz 单声道 PCM16。
pub const CLOUD_SAMPLE_RATE: u32 = 24_000;

/// 复刻时默认让用户朗读的一段中文，约 10 秒。
pub const DEFAULT_SAMPLE_TEXT: &str =
    "你好，欢迎参加今天的会议。接下来我会用清晰平稳的语速介绍项目进展与核心安排，谢谢大家。";

/// 一个支持的云端音色克隆平台。
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VoiceCloneProviderInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub models: &'static [&'static str],
    pub default_base_url: &'static str,
    pub key_url: &'static str,
    /// 硅基流动需要提供参考朗读原文；百炼、MiniMax 不需要。
    pub needs_sample_text: bool,
}

pub const SILICONFLOW: &str = "siliconflow";
pub const BAILIAN: &str = "bailian";
pub const MINIMAX: &str = "minimax";

pub const PROVIDERS: &[VoiceCloneProviderInfo] = &[
    VoiceCloneProviderInfo {
        id: SILICONFLOW,
        name: "硅基流动",
        models: &["FunAudioLLM/CosyVoice2-0.5B", "IndexTeam/IndexTTS-2"],
        default_base_url: "https://api.siliconflow.cn/v1",
        key_url: "https://cloud.siliconflow.cn/account/ak",
        needs_sample_text: true,
    },
    VoiceCloneProviderInfo {
        id: BAILIAN,
        name: "阿里云百炼",
        models: &["qwen3-tts-vc"],
        default_base_url: "https://dashscope.aliyuncs.com",
        key_url: "https://bailian.console.aliyun.com/",
        needs_sample_text: false,
    },
    VoiceCloneProviderInfo {
        id: MINIMAX,
        name: "MiniMax",
        models: &["speech-2.8-turbo", "speech-2.8-hd"],
        default_base_url: "https://api.minimaxi.com/v1",
        key_url: "https://platform.minimaxi.com/",
        needs_sample_text: false,
    },
];

/// 按 id 找平台；未知 id 退回第一个（硅基流动）。
pub fn find_provider(id: &str) -> &'static VoiceCloneProviderInfo {
    PROVIDERS
        .iter()
        .find(|provider| provider.id.eq_ignore_ascii_case(id.trim()))
        .unwrap_or(&PROVIDERS[0])
}

/// 独立密钥在平台密钥存储里的 id，例如 `voice-clone-siliconflow`。
pub fn key_id(provider: &str) -> String {
    format!("voice-clone-{}", find_provider(provider).id)
}

/// `settings.json` 里的 `voiceClone`；密钥不在这里。
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct VoiceCloneSettings {
    pub enabled: bool,
    pub provider: String,
    /// 平台 id → 模型名。
    pub models: HashMap<String, String>,
    /// 平台 id → 复刻后的音色 id / URI。
    pub voice_ids: HashMap<String, String>,
}

impl Default for VoiceCloneSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: SILICONFLOW.into(),
            models: HashMap::new(),
            voice_ids: HashMap::new(),
        }
    }
}

impl VoiceCloneSettings {
    /// 从 `settings.json` 的原始 JSON 读出；字段缺失或类型不对时退回默认值。
    pub fn from_value(value: &Value) -> Self {
        if !value.is_object() {
            return Self::default();
        }
        serde_json::from_value(value.clone()).unwrap_or_default()
    }

    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or_else(|_| json!({}))
    }

    /// 平台当前模型；没设置时用该平台第一个模型。
    pub fn model_for(&self, provider: &str) -> String {
        let info = find_provider(provider);
        lookup(&self.models, info.id)
            .filter(|model| !model.trim().is_empty())
            .unwrap_or_else(|| info.models.first().copied().unwrap_or_default().to_string())
    }

    pub fn voice_id_for(&self, provider: &str) -> Option<String> {
        lookup(&self.voice_ids, find_provider(provider).id).filter(|id| !id.trim().is_empty())
    }

    pub fn set_model(&mut self, provider: &str, model: Option<&str>) {
        let id = find_provider(provider).id;
        remove_case_insensitive(&mut self.models, id);
        if let Some(model) = model.map(str::trim).filter(|model| !model.is_empty()) {
            self.models.insert(id.into(), model.into());
        }
    }

    pub fn set_voice_id(&mut self, provider: &str, voice_id: Option<&str>) {
        let id = find_provider(provider).id;
        remove_case_insensitive(&mut self.voice_ids, id);
        if let Some(voice_id) = voice_id.map(str::trim).filter(|id| !id.is_empty()) {
            self.voice_ids.insert(id.into(), voice_id.into());
        }
    }
}

fn lookup(map: &HashMap<String, String>, key: &str) -> Option<String> {
    if let Some(value) = map.get(key) {
        return Some(value.clone());
    }
    map.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, value)| value.clone())
}

fn remove_case_insensitive(map: &mut HashMap<String, String>, key: &str) {
    let hits: Vec<String> = map
        .keys()
        .filter(|k| k.eq_ignore_ascii_case(key))
        .cloned()
        .collect();
    for hit in hits {
        map.remove(&hit);
    }
}

/// 复刻 / 合成要用的密钥和地址。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Credentials {
    pub key: String,
    pub base_url: String,
    /// 密钥来自已配置的 AI 服务，而不是独立保存的音色密钥。
    pub reused_from_ai: bool,
}

/// 先找独立保存的音色密钥；没有就复用同平台的 AI 服务密钥。
pub fn resolve_credentials(
    settings: &AppSettings,
    provider: &str,
    read_key: impl Fn(&str) -> Option<String>,
) -> Option<Credentials> {
    let info = find_provider(provider);
    if let Some(key) = read_key(&key_id(info.id)).filter(|key| !key.trim().is_empty()) {
        return Some(Credentials {
            key,
            base_url: info.default_base_url.trim_end_matches('/').to_string(),
            reused_from_ai: false,
        });
    }
    let matched = settings
        .active_provider()
        .filter(|candidate| candidate.preset.eq_ignore_ascii_case(info.id))
        .and_then(|candidate| read_key(&candidate.id).map(|key| (candidate, key)))
        .or_else(|| {
            settings
                .providers
                .iter()
                .filter(|candidate| candidate.preset.eq_ignore_ascii_case(info.id))
                .find_map(|candidate| read_key(&candidate.id).map(|key| (candidate, key)))
        })?;
    let (candidate, key) = matched;
    if key.trim().is_empty() {
        return None;
    }
    Some(Credentials {
        key,
        base_url: platform_base_url(info, Some(candidate)),
        reused_from_ai: true,
    })
}

fn platform_base_url(info: &VoiceCloneProviderInfo, provider: Option<&AiProvider>) -> String {
    let raw = provider
        .map(|provider| provider.base_url.trim())
        .unwrap_or_default();
    if info.id == BAILIAN {
        extract_origin(raw).unwrap_or_else(|| info.default_base_url.trim_end_matches('/').into())
    } else {
        normalize_base_url(raw, info.default_base_url)
    }
}

/// 把用户填的 Base URL 规整成可用的前缀；不合法时退回平台默认值。
pub fn normalize_base_url(value: &str, fallback: &str) -> String {
    let trimmed = value.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return fallback.trim_end_matches('/').to_string();
    }
    match reqwest::Url::parse(trimmed) {
        Ok(url) if matches!(url.scheme(), "http" | "https") => trimmed.to_string(),
        _ => fallback.trim_end_matches('/').to_string(),
    }
}

/// 只保留协议 + 主机名（百炼的接口挂在站点根上，不带 `/v1`）。
pub fn extract_origin(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    let url = reqwest::Url::parse(trimmed).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    Some(url.origin().ascii_serialization())
}

/// 把会译的语言码映射成百炼的 `language_type`。
pub fn map_dashscope_language(language: Option<&str>) -> &'static str {
    let Some(language) = language.map(str::trim).filter(|value| !value.is_empty()) else {
        return "Auto";
    };
    let primary = language
        .split(['-', '_'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match primary.as_str() {
        "zh" | "yue" => "Chinese",
        "en" => "English",
        "ja" => "Japanese",
        "ko" => "Korean",
        "de" => "German",
        "fr" => "French",
        "ru" => "Russian",
        "pt" => "Portuguese",
        "es" => "Spanish",
        "it" => "Italian",
        _ => "Auto",
    }
}

/// 去掉 RIFF/WAVE 头，只留 `data` 段；不是 WAV 就原样返回。
pub fn strip_wav_header(bytes: &[u8]) -> Vec<u8> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return bytes.to_vec();
    }
    let mut pos = 12usize;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        let start = pos + 8;
        let available = bytes.len() - start;
        if id == b"data" {
            if available == 0 {
                return Vec::new();
            }
            let length = if size == 0 || size > available {
                available
            } else {
                size
            };
            return bytes[start..start + length].to_vec();
        }
        if size > available {
            break;
        }
        let next = start + size + (size & 1);
        if next <= pos || next > bytes.len() {
            break;
        }
        pos = next;
    }
    Vec::new()
}

/// PCM16 小端 → f32；尾部落单的半个样本丢掉，保证偶数对齐。
pub fn pcm16_to_f32(bytes: &[u8]) -> Vec<f32> {
    bytes
        .chunks_exact(2)
        .map(|pair| i16::from_le_bytes([pair[0], pair[1]]) as f32 / 32_768.0)
        .collect()
}

/// 上传样本时用的安全文件名：只留 ASCII 字母、数字、`_`、`-`。
pub fn safe_ascii_file_name(name: &str) -> String {
    let stem = std::path::Path::new(name.trim())
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("");
    let clean: String = stem
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    let clean = if clean.is_empty() {
        "sample".to_string()
    } else {
        clean
    };
    format!("{clean}.wav")
}

fn mime_for(file_name: &str) -> &'static str {
    match std::path::Path::new(file_name)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase())
        .as_deref()
    {
        Some("mp3") => "audio/mpeg",
        Some("m4a") => "audio/mp4",
        Some("ogg") => "audio/ogg",
        Some("flac") => "audio/flac",
        Some("webm") => "audio/webm",
        _ => "audio/wav",
    }
}

/// 云端音色克隆客户端：复刻一段样本，再用复刻出的音色合成语音。
pub struct VoiceCloneClient {
    http: reqwest::blocking::Client,
    enroll_timeout: Duration,
    synthesize_timeout: Duration,
}

impl Default for VoiceCloneClient {
    fn default() -> Self {
        Self::new()
    }
}

impl VoiceCloneClient {
    pub fn new() -> Self {
        let http = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(120))
            .user_agent("HuiYi-Rust/0.1")
            .build()
            .unwrap_or_else(|_| reqwest::blocking::Client::new());
        Self {
            http,
            enroll_timeout: Duration::from_secs(60),
            synthesize_timeout: Duration::from_secs(45),
        }
    }

    /// 上传参考音频复刻音色，返回平台侧的音色 id（或 URI）。
    pub fn enroll(
        &self,
        provider: &str,
        credentials: &Credentials,
        model: &str,
        audio: &[u8],
        file_name: &str,
        sample_text: Option<&str>,
    ) -> Result<String, String> {
        if credentials.key.trim().is_empty() {
            return Err("还没有填音色克隆的 API Key".into());
        }
        if audio.is_empty() {
            return Err("声音样本是空的，先录一段再复刻".into());
        }
        let info = find_provider(provider);
        let model = if model.trim().is_empty() {
            info.models.first().copied().unwrap_or_default()
        } else {
            model.trim()
        };
        let file_name = safe_ascii_file_name(file_name);
        match info.id {
            MINIMAX => self.enroll_minimax(credentials, audio, &file_name),
            BAILIAN => self.enroll_bailian(credentials, model, audio, &file_name),
            _ => self.enroll_siliconflow(credentials, model, audio, &file_name, sample_text),
        }
    }

    /// 用复刻出的音色把一段文字合成为 24 kHz 单声道 PCM。
    pub fn synthesize(
        &self,
        provider: &str,
        credentials: &Credentials,
        model: &str,
        voice_id: &str,
        text: &str,
        language: Option<&str>,
    ) -> Result<(Vec<f32>, u32), String> {
        if credentials.key.trim().is_empty() || voice_id.trim().is_empty() {
            return Err("音色克隆还没有配置完整".into());
        }
        let text = text.trim();
        if text.is_empty() {
            return Err("没有要朗读的文字".into());
        }
        let info = find_provider(provider);
        let model = if model.trim().is_empty() {
            info.models.first().copied().unwrap_or_default()
        } else {
            model.trim()
        };
        let bytes = match info.id {
            MINIMAX => self.synthesize_minimax(credentials, model, voice_id, text)?,
            BAILIAN => self.synthesize_bailian(credentials, model, voice_id, text, language)?,
            _ => self.synthesize_siliconflow(credentials, model, voice_id, text)?,
        };
        let samples = pcm16_to_f32(&bytes);
        if samples.is_empty() {
            return Err("云端没有返回音频".into());
        }
        Ok((samples, CLOUD_SAMPLE_RATE))
    }

    // ── 硅基流动 ──────────────────────────────────────────────────────────────

    fn enroll_siliconflow(
        &self,
        credentials: &Credentials,
        model: &str,
        audio: &[u8],
        file_name: &str,
        sample_text: Option<&str>,
    ) -> Result<String, String> {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.as_secs())
            .unwrap_or(0);
        let custom_name = format!("huiyi_{stamp}");
        let prompt = sample_text
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .unwrap_or(DEFAULT_SAMPLE_TEXT);

        let part = reqwest::blocking::multipart::Part::bytes(audio.to_vec())
            .file_name(file_name.to_string())
            .mime_str(mime_for(file_name))
            .map_err(|error| format!("无法准备上传：{error}"))?;
        let form = reqwest::blocking::multipart::Form::new()
            .text("model", model.to_string())
            .text("customName", custom_name)
            .text("text", prompt.to_string())
            .part("file", part);

        let url = format!("{}/uploads/audio/voice", credentials.base_url);
        let response = self
            .http
            .post(url)
            .timeout(self.enroll_timeout)
            .bearer_auth(&credentials.key)
            .multipart(form)
            .send()
            .map_err(|error| format!("网络错误：{error}"))?;
        let value = self.json(response)?;
        value
            .get("uri")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|uri| !uri.is_empty())
            .map(str::to_string)
            .ok_or_else(|| "复刻成功但没拿到音色 ID".to_string())
    }

    fn synthesize_siliconflow(
        &self,
        credentials: &Credentials,
        model: &str,
        voice_id: &str,
        text: &str,
    ) -> Result<Vec<u8>, String> {
        let body = json!({
            "model": model,
            "input": text,
            "voice": voice_id,
            "response_format": "pcm",
            "sample_rate": CLOUD_SAMPLE_RATE,
        });
        let url = format!("{}/audio/speech", credentials.base_url);
        let response = self
            .http
            .post(url)
            .timeout(self.synthesize_timeout)
            .bearer_auth(&credentials.key)
            .json(&body)
            .send()
            .map_err(|error| format!("网络错误：{error}"))?;
        let response = self.ensure_success(response)?;
        response
            .bytes()
            .map(|bytes| bytes.to_vec())
            .map_err(|error| format!("读取音频失败：{error}"))
    }

    // ── 阿里云百炼（DashScope）───────────────────────────────────────────────

    fn enroll_bailian(
        &self,
        credentials: &Credentials,
        model: &str,
        audio: &[u8],
        file_name: &str,
    ) -> Result<String, String> {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.as_secs())
            .unwrap_or(0);
        let preferred_name = format!("huiyi_{stamp}");
        let data_uri = format!(
            "data:{};base64,{}",
            mime_for(file_name),
            base64_encode(audio)
        );
        let body = json!({
            "model": "qwen-voice-enrollment",
            "input": {
                "action": "create",
                "target_model": model,
                "preferred_name": preferred_name,
                "audio": { "data": data_uri },
            },
        });
        let url = format!("{}/api/v1/services/audio/tts/customization", credentials.base_url);
        let response = self
            .http
            .post(url)
            .timeout(self.enroll_timeout)
            .bearer_auth(&credentials.key)
            .json(&body)
            .send()
            .map_err(|error| format!("网络错误：{error}"))?;
        let value = self.json(response)?;
        check_dashscope_error(&value)?;
        let voice = value
            .get("output")
            .and_then(|output| {
                output
                    .get("voice")
                    .or_else(|| output.get("voice_id"))
                    .and_then(Value::as_str)
            })
            .map(str::trim)
            .filter(|voice| !voice.is_empty())
            .map(str::to_string);
        voice.ok_or_else(|| "复刻成功但没拿到音色 ID".to_string())
    }

    fn synthesize_bailian(
        &self,
        credentials: &Credentials,
        model: &str,
        voice_id: &str,
        text: &str,
        language: Option<&str>,
    ) -> Result<Vec<u8>, String> {
        let body = json!({
            "model": model,
            "input": {
                "text": text,
                "voice": voice_id,
                "language_type": map_dashscope_language(language),
            },
        });
        let url = format!(
            "{}/api/v1/services/aigc/multimodal-generation/generation",
            credentials.base_url
        );
        let response = self
            .http
            .post(url)
            .timeout(self.synthesize_timeout)
            .bearer_auth(&credentials.key)
            .json(&body)
            .send()
            .map_err(|error| format!("网络错误：{error}"))?;
        let response = self.ensure_success(response)?;
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        let body_text = response
            .text()
            .map_err(|error| format!("读取音频失败：{error}"))?;

        if content_type.contains("event-stream") {
            let (chunks, url) = collect_dashscope_sse(&body_text)?;
            let pcm = chunks
                .iter()
                .map(|chunk| base64_decode(chunk))
                .collect::<Result<Vec<_>, _>>()?;
            if !pcm.is_empty() {
                return Ok(pcm.concat());
            }
            let wav = download_wav(&self.http, url.as_deref())?;
            return Ok(strip_wav_header(&wav));
        }

        // 非流式返回 JSON：音频要么是 base64，要么是一个带签名的下载地址。
        let value: Value =
            serde_json::from_str(&body_text).map_err(|error| format!("返回的不是 JSON：{error}"))?;
        check_dashscope_error(&value)?;
        let audio = value.get("output").and_then(|output| output.get("audio"));
        if let Some(data) = audio.and_then(|audio| audio.get("data")).and_then(Value::as_str) {
            if !data.is_empty() {
                return base64_decode(data);
            }
        }
        let url = audio
            .and_then(|audio| audio.get("url"))
            .and_then(Value::as_str)
            .map(str::to_string);
        let wav = download_wav(&self.http, url.as_deref())?;
        Ok(strip_wav_header(&wav))
    }

    // ── MiniMax ──────────────────────────────────────────────────────────────

    fn enroll_minimax(
        &self,
        credentials: &Credentials,
        audio: &[u8],
        file_name: &str,
    ) -> Result<String, String> {
        let part = reqwest::blocking::multipart::Part::bytes(audio.to_vec())
            .file_name(file_name.to_string())
            .mime_str(mime_for(file_name))
            .map_err(|error| format!("无法准备上传：{error}"))?;
        let form = reqwest::blocking::multipart::Form::new()
            .text("purpose", "voice_clone")
            .part("file", part);
        let url = format!("{}/files/upload", credentials.base_url);
        let response = self
            .http
            .post(url)
            .timeout(self.enroll_timeout)
            .bearer_auth(&credentials.key)
            .multipart(form)
            .send()
            .map_err(|error| format!("网络错误：{error}"))?;
        let value = self.json(response)?;
        check_minimax_error(&value)?;
        let file_id = value
            .get("file")
            .and_then(|file| file.get("file_id"))
            .cloned()
            .ok_or_else(|| "上传样本成功但没拿到文件 ID".to_string())?;

        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.as_nanos())
            .unwrap_or(0);
        let voice_id = format!("huiyi_v_{stamp:x}");
        let body = json!({ "file_id": file_id, "voice_id": voice_id });
        let url = format!("{}/voice_clone", credentials.base_url);
        let response = self
            .http
            .post(url)
            .timeout(self.enroll_timeout)
            .bearer_auth(&credentials.key)
            .json(&body)
            .send()
            .map_err(|error| format!("网络错误：{error}"))?;
        let value = self.json(response)?;
        check_minimax_error(&value)?;
        Ok(voice_id)
    }

    fn synthesize_minimax(
        &self,
        credentials: &Credentials,
        model: &str,
        voice_id: &str,
        text: &str,
    ) -> Result<Vec<u8>, String> {
        let body = json!({
            "model": model,
            "text": text,
            "stream": false,
            "voice_setting": { "voice_id": voice_id, "speed": 1.0, "vol": 1.0, "pitch": 0 },
            "audio_setting": { "sample_rate": CLOUD_SAMPLE_RATE, "format": "pcm", "channel": 1 },
            "output_format": "hex",
        });
        let url = format!("{}/t2a_v2", credentials.base_url);
        let response = self
            .http
            .post(url)
            .timeout(self.synthesize_timeout)
            .bearer_auth(&credentials.key)
            .json(&body)
            .send()
            .map_err(|error| format!("网络错误：{error}"))?;
        let value = self.json(response)?;
        check_minimax_error(&value)?;
        let hex = value
            .get("data")
            .and_then(|data| data.get("audio"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|hex| !hex.is_empty())
            .ok_or_else(|| "云端没有返回音频".to_string())?;
        hex_decode(hex)
    }

    // ── 通用 ────────────────────────────────────────────────────────────────

    fn ensure_success(
        &self,
        response: reqwest::blocking::Response,
    ) -> Result<reqwest::blocking::Response, String> {
        if response.status().is_success() {
            return Ok(response);
        }
        let status = response.status().as_u16();
        let text = response.text().unwrap_or_default();
        Err(format!("{status} {}", short_error(&text)))
    }

    fn json(&self, response: reqwest::blocking::Response) -> Result<Value, String> {
        let response = self.ensure_success(response)?;
        let text = response.text().unwrap_or_default();
        serde_json::from_str(&text).map_err(|_| "返回的不是 JSON".to_string())
    }
}

fn check_dashscope_error(value: &Value) -> Result<(), String> {
    let Some(code) = value.get("code").and_then(Value::as_str) else {
        return Ok(());
    };
    if value.get("output").is_some() {
        return Ok(());
    }
    let message = value
        .get("message")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    Err(if message.is_empty() {
        format!("百炼语音接口错误（{code}）")
    } else {
        format!("百炼语音接口错误（{code}）：{message}")
    })
}

fn check_minimax_error(value: &Value) -> Result<(), String> {
    let Some(base) = value.get("base_resp") else {
        return Ok(());
    };
    let Some(code) = base.get("status_code").and_then(Value::as_i64) else {
        return Ok(());
    };
    if code == 0 {
        return Ok(());
    }
    let message = base
        .get("status_msg")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    Err(if message.is_empty() {
        format!("MiniMax 接口错误（{code}）")
    } else {
        format!("MiniMax 接口错误（{code}）：{message}")
    })
}

/// 从 DashScope 的 SSE 文本里攒出音频片段（base64）和可能的下载地址。
fn collect_dashscope_sse(text: &str) -> Result<(Vec<String>, Option<String>), String> {
    let mut chunks = Vec::new();
    let mut url: Option<String> = None;
    for line in text.lines() {
        let line = line.trim();
        let payload = if let Some(rest) = line.strip_prefix("data:") {
            rest.trim()
        } else if line.starts_with('{') {
            line
        } else {
            continue;
        };
        if payload.is_empty() || payload == "[DONE]" {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(payload) else {
            continue;
        };
        check_dashscope_error(&value)?;
        let Some(audio) = value.get("output").and_then(|output| output.get("audio")) else {
            continue;
        };
        if let Some(data) = audio.get("data").and_then(Value::as_str).filter(|d| !d.is_empty()) {
            chunks.push(data.to_string());
        }
        if let Some(found) = audio.get("url").and_then(Value::as_str).filter(|u| !u.is_empty()) {
            url = Some(found.to_string());
        }
    }
    Ok((chunks, url))
}

fn download_wav(http: &reqwest::blocking::Client, url: Option<&str>) -> Result<Vec<u8>, String> {
    let url = url.ok_or_else(|| "云端没有返回音频".to_string())?;
    let parsed = reqwest::Url::parse(url).map_err(|_| "音频地址不合法".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("音频地址不合法".into());
    }
    // 带签名的 OSS 地址不接受额外的 Authorization 头。
    let response = http
        .get(parsed)
        .timeout(Duration::from_secs(45))
        .send()
        .map_err(|error| format!("下载音频失败：{error}"))?;
    if !response.status().is_success() {
        return Err(format!("下载音频失败：HTTP {}", response.status().as_u16()));
    }
    response
        .bytes()
        .map(|bytes| bytes.to_vec())
        .map_err(|error| format!("下载音频失败：{error}"))
}

/// 从平台错误 JSON 里取一句短说明；不包含请求头或密钥。
fn short_error(text: &str) -> String {
    let value = serde_json::from_str::<Value>(text).ok();
    let message = value
        .as_ref()
        .and_then(|value| {
            value
                .get("error")
                .and_then(|error| error.get("message"))
                .or_else(|| value.get("base_resp")?.get("status_msg"))
                .or_else(|| value.get("message"))
                .and_then(Value::as_str)
        })
        .unwrap_or(text);
    let message = message.trim().replace('\r', " ").replace('\n', " ");
    if message.is_empty() {
        return "请求失败".into();
    }
    message.chars().take(200).collect()
}

const BASE64_TABLE: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        out.push(BASE64_TABLE[(b[0] >> 2) as usize] as char);
        out.push(BASE64_TABLE[(((b[0] & 0b11) << 4) | (b[1] >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 {
            BASE64_TABLE[(((b[1] & 0b1111) << 2) | (b[2] >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            BASE64_TABLE[(b[2] & 0b111111) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn base64_decode(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for c in text.trim().bytes() {
        if c == b'=' || c.is_ascii_whitespace() {
            continue;
        }
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err("返回的音频不是合法 base64".into()),
        } as u32;
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

fn hex_decode(text: &str) -> Result<Vec<u8>, String> {
    if text.len() % 2 != 0 {
        return Err("返回的音频长度不对".into());
    }
    let mut out = Vec::with_capacity(text.len() / 2);
    let bytes = text.as_bytes();
    for pair in bytes.chunks(2) {
        let high = (pair[0] as char)
            .to_digit(16)
            .ok_or_else(|| "返回的音频不是合法十六进制".to_string())?;
        let low = (pair[1] as char)
            .to_digit(16)
            .ok_or_else(|| "返回的音频不是合法十六进制".to_string())?;
        out.push((high * 16 + low) as u8);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::AiProvider;

    fn settings_with(preset: &str, base_url: &str) -> (AppSettings, AiProvider) {
        let mut provider = AiProvider::from_preset(find_preset_for(preset));
        provider.base_url = base_url.into();
        let mut settings = AppSettings::default();
        settings.active_provider_id = Some(provider.id.clone());
        settings.providers = vec![provider.clone()];
        (settings, provider)
    }

    fn find_preset_for(id: &str) -> &'static crate::providers::ProviderPreset {
        crate::providers::find_preset(id)
    }

    #[test]
    fn providers_cover_three_clouds() {
        assert_eq!(PROVIDERS.len(), 3);
        assert_eq!(find_provider("siliconflow").id, SILICONFLOW);
        assert_eq!(find_provider("BAILIAN").id, BAILIAN);
        assert_eq!(find_provider("unknown").id, SILICONFLOW);
        assert_eq!(key_id("MiniMax"), "voice-clone-minimax");
        assert!(find_provider(SILICONFLOW).needs_sample_text);
        assert!(!find_provider(MINIMAX).needs_sample_text);
    }

    #[test]
    fn settings_round_trip_through_value() {
        let mut settings = VoiceCloneSettings::default();
        assert_eq!(settings.provider, SILICONFLOW);
        assert_eq!(
            settings.model_for(SILICONFLOW),
            "FunAudioLLM/CosyVoice2-0.5B"
        );
        assert!(settings.voice_id_for(SILICONFLOW).is_none());

        settings.enabled = true;
        settings.set_model(SILICONFLOW, Some("IndexTeam/IndexTTS-2"));
        settings.set_voice_id(SILICONFLOW, Some("uri-123"));
        let value = settings.to_value();
        let loaded = VoiceCloneSettings::from_value(&value);
        assert!(loaded.enabled);
        assert_eq!(loaded.model_for(SILICONFLOW), "IndexTeam/IndexTTS-2");
        assert_eq!(loaded.voice_id_for(SILICONFLOW).as_deref(), Some("uri-123"));
        // 大小写不同也认。
        assert_eq!(loaded.voice_id_for("SiliconFlow").as_deref(), Some("uri-123"));
    }

    #[test]
    fn from_value_tolerates_garbage() {
        let loaded = VoiceCloneSettings::from_value(&json!("nonsense"));
        assert_eq!(loaded.provider, SILICONFLOW);
        assert!(!loaded.enabled);
    }

    #[test]
    fn resolves_standalone_key_before_ai_provider() {
        let (settings, provider) = settings_with("siliconflow", "https://api.siliconflow.cn/v1/");
        let standalone = key_id(SILICONFLOW);
        let read = |id: &str| {
            if id == standalone {
                Some("voice-key".to_string())
            } else if id == provider.id {
                Some("ai-key".to_string())
            } else {
                None
            }
        };
        let credentials = resolve_credentials(&settings, SILICONFLOW, read).unwrap();
        assert_eq!(credentials.key, "voice-key");
        assert!(!credentials.reused_from_ai);
    }

    #[test]
    fn reuses_ai_key_and_normalizes_base_url() {
        let (settings, provider) = settings_with("bailian", "https://dashscope.aliyuncs.com/api/v1");
        let read = |id: &str| (id == provider.id).then(|| "ai-key".to_string());
        let credentials = resolve_credentials(&settings, BAILIAN, read).unwrap();
        assert_eq!(credentials.key, "ai-key");
        assert!(credentials.reused_from_ai);
        // 百炼接口挂在站点根上，去掉 /api/v1。
        assert_eq!(credentials.base_url, "https://dashscope.aliyuncs.com");
    }

    #[test]
    fn missing_keys_resolve_to_none() {
        let (settings, _) = settings_with("siliconflow", "");
        assert!(resolve_credentials(&settings, SILICONFLOW, |_| None).is_none());
    }

    #[test]
    fn strips_wav_header_with_extra_chunks() {
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&0u32.to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"JUNK");
        wav.extend_from_slice(&3u32.to_le_bytes());
        wav.extend_from_slice(&[1, 2, 3, 0]); // 含一个补齐字节
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&0u32.to_le_bytes()); // 流式录音的 0 长度
        wav.extend_from_slice(&[9, 8, 7, 6]);
        assert_eq!(strip_wav_header(&wav), vec![9, 8, 7, 6]);
        assert_eq!(strip_wav_header(b"not a wav"), b"not a wav".to_vec());
    }

    #[test]
    fn pcm16_drops_the_odd_trailing_byte() {
        let samples = pcm16_to_f32(&[0x00, 0x00, 0x00, 0x40, 0x7f]);
        assert_eq!(samples.len(), 2);
        assert_eq!(samples[1], 0.5);
    }

    #[test]
    fn maps_languages_for_dashscope() {
        assert_eq!(map_dashscope_language(Some("zh-CN")), "Chinese");
        assert_eq!(map_dashscope_language(Some("yue")), "Chinese");
        assert_eq!(map_dashscope_language(Some("en")), "English");
        assert_eq!(map_dashscope_language(Some("pt_BR")), "Portuguese");
        assert_eq!(map_dashscope_language(None), "Auto");
        assert_eq!(map_dashscope_language(Some("xx")), "Auto");
    }

    #[test]
    fn sanitizes_upload_file_names() {
        assert_eq!(safe_ascii_file_name("我的 样本.wav"), "sample.wav");
        assert_eq!(safe_ascii_file_name("take_01.mp3"), "take_01.wav");
        assert_eq!(safe_ascii_file_name("录音.wav"), "sample.wav");
    }

    #[test]
    fn base64_and_hex_round_trip() {
        let data = b"huiyi voice".to_vec();
        let encoded = base64_encode(&data);
        assert_eq!(base64_decode(&encoded).unwrap(), data);
        assert_eq!(hex_decode("6869").unwrap(), b"hi".to_vec());
        assert!(hex_decode("abc").is_err());
    }

    #[test]
    fn collects_dashscope_sse_chunks() {
        let text = concat!(
            "data: {\"output\":{\"audio\":{\"data\":\"aGk=\"}},\"code\":\"\"}\n\n",
            "data: {\"output\":{\"audio\":{\"url\":\"https://example.com/a.wav\"}}}\n\n",
            "data: [DONE]\n",
        );
        let (chunks, url) = collect_dashscope_sse(text).unwrap();
        assert_eq!(chunks, vec!["aGk=".to_string()]);
        assert_eq!(url.as_deref(), Some("https://example.com/a.wav"));
    }
}
