use crate::error::Result;
use crate::log;
use crate::providers::{find_preset, ProviderPreset};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::path::Path;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayMode {
    Notes,
    Subtitles,
}

impl Default for DisplayMode {
    fn default() -> Self {
        Self::Notes
    }
}

/// 会议场景：线上会议分「电脑声音 / 麦克风」，线下多人会议只有麦克风，按声音分人。
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeetingMode {
    Online,
    Room,
}

impl Default for MeetingMode {
    fn default() -> Self {
        Self::Online
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpeakerDisplayMode {
    Name,
    NameWithNumber,
    NumberOnly,
}

impl Default for SpeakerDisplayMode {
    fn default() -> Self {
        Self::Name
    }
}

/// 同声传译的按住说话键。macOS 默认右 Option（⌥），其它平台可沿用右 Ctrl。
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpeakKey {
    RightCtrl,
    RightAlt,
    RightOption,
}

impl Default for SpeakKey {
    fn default() -> Self {
        Self::RightOption
    }
}

/// 用户设置的一个 AI 服务。密钥不在这里，只进平台密钥存储。
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct AiProvider {
    pub id: String,
    pub preset: String,
    pub name: String,
    pub base_url: String,
    pub model: String,
}

impl Default for AiProvider {
    fn default() -> Self {
        let id = uuid::Uuid::new_v4().simple().to_string()[..10].to_string();
        Self {
            id,
            preset: "custom".into(),
            name: String::new(),
            base_url: String::new(),
            model: String::new(),
        }
    }
}

impl AiProvider {
    pub fn info(&self) -> &'static ProviderPreset {
        find_preset(&self.preset)
    }

    pub fn from_preset(preset: &'static ProviderPreset) -> Self {
        Self {
            id: uuid::Uuid::new_v4().simple().to_string()[..10].to_string(),
            preset: preset.id.into(),
            name: preset.name.into(),
            base_url: preset.base_url.into(),
            model: preset.models.first().copied().unwrap_or("").into(),
        }
    }

    /// 允许用户填服务器地址，也允许直接填完整的 OpenAI 兼容地址。
    pub fn normalized_base_url(&self) -> String {
        self.info().normalize_base_url(&self.base_url)
    }
}

fn empty_object() -> Value {
    Value::Object(Map::new())
}

/// 所有设置，保存在 `settings.json`。未识别的字段会原样保留，方便和旧版互读。
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    pub providers: Vec<AiProvider>,
    pub active_provider_id: Option<String>,
    pub target: String,
    pub display: DisplayMode,
    pub ui_language: String,
    pub listen_mic: bool,
    pub listen_mic_id: Option<String>,
    pub hide_from_captures: bool,
    pub translation_on: bool,
    pub machine_translator: String,
    pub speaker_voices: bool,
    pub redo_speakers: bool,
    pub speaker_display: SpeakerDisplayMode,
    pub speaker_name_keywords: Option<Vec<String>>,
    pub meeting_mode: MeetingMode,
    pub live_notes: bool,
    pub glossary_on: bool,
    pub glossary_ai_check: bool,
    pub subtitle_font_size: f64,
    pub overlay_opacity: f64,
    pub default_template_id: String,
    pub notes_language: String,
    pub speak_enabled: bool,
    pub speak_key: SpeakKey,
    pub speak_target: String,
    pub voices: HashMap<String, String>,
    pub speak_monitor: bool,
    pub speak_route_mic: bool,
    pub speak_mic_id: Option<String>,
    pub speak_saved_mic_id: Option<String>,
    pub follow_meeting_apps: bool,
    pub silence_end: String,
    pub silence_minutes: i32,
    pub launch_at_login: bool,
    pub china_mirror: bool,
    pub asr_model: String,
    pub asr_language: String,
    pub use_remote_asr: bool,
    pub tray_click_starts: bool,
    pub snapshot_vision_on: bool,
    pub keep_audio: bool,
    pub audio_retention_days: i32,
    pub meeting_detect_prompt: bool,
    pub android_floating_subtitles: bool,
    pub onboarding_done: bool,

    // 这些结构暂时按 JSON 原样保留；后续迁到强类型时再逐项替换。
    pub voice_clone: Value,
    pub remote_asr: Value,
    pub sync: Value,

    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            providers: Vec::new(),
            active_provider_id: None,
            target: "auto".into(),
            // 字幕是这类工具最直观的价值，开会默认就把它摆出来；不想要可在设置里关掉。
            display: DisplayMode::Subtitles,
            ui_language: "auto".into(),
            listen_mic: true,
            listen_mic_id: None,
            hide_from_captures: false,
            // 双语是「会译」的核心卖点：默认就翻，免费机翻无需配置；不想发文字出去可在实时面板关掉。
            translation_on: true,
            machine_translator: "auto".into(),
            speaker_voices: true,
            redo_speakers: true,
            speaker_display: SpeakerDisplayMode::Name,
            speaker_name_keywords: None,
            meeting_mode: MeetingMode::Online,
            live_notes: true,
            glossary_on: true,
            glossary_ai_check: false,
            subtitle_font_size: 26.0,
            overlay_opacity: 1.0,
            default_template_id: "general".into(),
            notes_language: "auto".into(),
            speak_enabled: false,
            speak_key: SpeakKey::RightOption,
            speak_target: "auto".into(),
            voices: HashMap::new(),
            speak_monitor: false,
            speak_route_mic: true,
            speak_mic_id: None,
            speak_saved_mic_id: None,
            follow_meeting_apps: true,
            silence_end: "Prompt".into(),
            silence_minutes: 10,
            launch_at_login: false,
            china_mirror: true,
            asr_model: "sensevoice".into(),
            asr_language: "auto".into(),
            use_remote_asr: false,
            tray_click_starts: false,
            snapshot_vision_on: true,
            keep_audio: false,
            audio_retention_days: 30,
            meeting_detect_prompt: true,
            android_floating_subtitles: false,
            onboarding_done: false,
            voice_clone: empty_object(),
            remote_asr: empty_object(),
            sync: empty_object(),
            extra: Map::new(),
        }
    }
}

impl AppSettings {
    pub fn active_provider(&self) -> Option<&AiProvider> {
        self.active_provider_id
            .as_deref()
            .and_then(|id| self.providers.iter().find(|provider| provider.id == id))
            .or_else(|| self.providers.first())
    }

    /// 字幕译成哪门语言：「跟随系统」由调用方把系统首选语言传进来，领域层不碰平台。
    pub fn subtitle_language(&self, system: &str) -> String {
        let code = self.target.trim();
        if code.eq_ignore_ascii_case("auto") {
            system.to_string()
        } else {
            code.to_string()
        }
    }

    /// 同传译成哪门语言。默认 `auto` 取一门和你不同的常用语言：
    /// 中文系统说英语，其它系统说简体中文。
    pub fn speak_language(&self, system: &str) -> String {
        let code = self.speak_target.trim();
        if code.eq_ignore_ascii_case("auto") {
            if system.starts_with("zh") {
                "en".into()
            } else {
                "zh-CN".into()
            }
        } else {
            code.to_string()
        }
    }

    pub fn load(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(text) => match serde_json::from_str::<Self>(&text) {
                Ok(settings) => settings,
                Err(error) => {
                    log::debug(format!("settings: 无法解析，使用默认值 ({error})"));
                    Self::default()
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(error) => {
                log::debug(format!("settings: 无法读取，使用默认值 ({})", error.kind()));
                Self::default()
            }
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let temp = path.with_extension("json.tmp");
        let json = serde_json::to_string(self)?;
        std::fs::write(&temp, json)?;
        std::fs::rename(&temp, path)?;
        Ok(())
    }

    /// 给界面用：不含密钥，只告诉它哪个服务已经存了密钥。
    pub fn provider_ids(&self) -> Vec<String> {
        self.providers
            .iter()
            .map(|provider| provider.id.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_product() {
        let settings = AppSettings::default();
        assert_eq!(settings.target, "auto");
        assert!(settings.listen_mic);
        assert_eq!(settings.default_template_id, "general");
        assert_eq!(settings.speak_key, SpeakKey::RightOption);
        assert_eq!(settings.meeting_mode, MeetingMode::Online);
        // 双语是默认体验：新装用户第一场会议就该看到译文。
        assert!(settings.translation_on);
    }

    #[test]
    fn auto_languages_follow_the_system() {
        let mut settings = AppSettings::default();
        // 字幕方向：「跟随系统」解析成系统首选语言。
        assert_eq!(settings.subtitle_language("ja-JP"), "ja-JP");
        settings.target = "zh-TW".into();
        assert_eq!(settings.subtitle_language("en-US"), "zh-TW");

        // 同传方向：默认挑一门和我的语言不同的常用语言。
        assert_eq!(AppSettings::default().speak_language("zh-Hans-CN"), "en");
        assert_eq!(AppSettings::default().speak_language("en-US"), "zh-CN");
        settings.speak_target = "ja".into();
        assert_eq!(settings.speak_language("en-US"), "ja");
    }

    #[test]
    fn room_mode_is_read_back_from_disk() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        AppSettings {
            meeting_mode: MeetingMode::Room,
            ..AppSettings::default()
        }
        .save(&path)
        .unwrap();
        assert_eq!(AppSettings::load(&path).meeting_mode, MeetingMode::Room);
    }

    #[test]
    fn unknown_fields_survive_a_round_trip() {
        let text = r#"{"target":"en","futureThing":{"enabled":true},"providers":[]}"#;
        let settings: AppSettings = serde_json::from_str(text).unwrap();
        assert_eq!(settings.target, "en");
        assert!(settings.extra.contains_key("futureThing"));
        let json = serde_json::to_string(&settings).unwrap();
        assert!(json.contains("futureThing"));
    }

    #[test]
    fn enums_use_pascal_case_names() {
        let settings = AppSettings {
            display: DisplayMode::Subtitles,
            speaker_display: SpeakerDisplayMode::NumberOnly,
            meeting_mode: MeetingMode::Room,
            ..AppSettings::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        assert!(json.contains("\"display\":\"Subtitles\""));
        assert!(json.contains("\"speakerDisplay\":\"NumberOnly\""));
        assert!(json.contains("\"meetingMode\":\"Room\""));
    }

    #[test]
    fn provider_from_preset_uses_its_first_model() {
        let preset = find_preset("deepseek");
        let provider = AiProvider::from_preset(preset);
        assert_eq!(provider.preset, "deepseek");
        assert_eq!(provider.base_url, preset.base_url);
        assert_eq!(provider.model, preset.models[0]);
    }

    #[test]
    fn settings_round_trip_keeps_values() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let settings = AppSettings {
            target: "ja".into(),
            translation_on: true,
            ..AppSettings::default()
        };
        settings.save(&path).unwrap();
        let loaded = AppSettings::load(&path);
        assert_eq!(loaded.target, "ja");
        assert!(loaded.translation_on);
    }

    #[test]
    fn every_default_field_survives_a_disk_round_trip() {
        // 先算一遍两份默认值的指纹，再走「存盘 → 读回」，任何字段被漏掉都会不一样。
        let defaults = AppSettings::default();
        let before = serde_json::to_value(&defaults).unwrap();

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        defaults.save(&path).unwrap();
        let reloaded = AppSettings::load(&path);
        let after = serde_json::to_value(&reloaded).unwrap();
        assert_eq!(before, after, "存盘读回后有字段丢失或改了名");

        // 再存一次：两次落盘内容一致，说明没有随机字段（例如每次新建 id）。
        let first = std::fs::read_to_string(&path).unwrap();
        reloaded.save(&path).unwrap();
        assert_eq!(first, std::fs::read_to_string(&path).unwrap());
    }

    #[test]
    fn edited_fields_are_written_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let provider = AiProvider {
            id: "p1".into(),
            preset: "deepseek".into(),
            name: "DeepSeek".into(),
            base_url: "https://api.deepseek.com/v1".into(),
            model: "deepseek-chat".into(),
        };
        let settings = AppSettings {
            providers: vec![provider],
            active_provider_id: Some("p1".into()),
            target: "en".into(),
            display: DisplayMode::Subtitles,
            speaker_display: SpeakerDisplayMode::NameWithNumber,
            subtitle_font_size: 28.0,
            overlay_opacity: 0.75,
            hide_from_captures: true,
            launch_at_login: true,
            use_remote_asr: true,
            keep_audio: true,
            ..AppSettings::default()
        };
        settings.save(&path).unwrap();
        let loaded = AppSettings::load(&path);
        assert_eq!(loaded.active_provider().map(|item| item.id.as_str()), Some("p1"));
        assert_eq!(loaded.display, DisplayMode::Subtitles);
        assert_eq!(loaded.speaker_display, SpeakerDisplayMode::NameWithNumber);
        assert_eq!(loaded.subtitle_font_size, 28.0);
        assert_eq!(loaded.overlay_opacity, 0.75);
        assert!(loaded.hide_from_captures);
        assert!(loaded.launch_at_login);
        assert!(loaded.use_remote_asr);
        assert!(loaded.keep_audio);
    }
}
