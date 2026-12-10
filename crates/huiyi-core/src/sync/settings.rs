//! 云同步设置：远端类型（WebDAV / S3）、地址归一化、区域推断与可用性校验。
//!
//! 与参考实现一致：密码、SecretKey、同步口令都不在 `settings.json` 里，
//! 只存平台密钥存储的 id（`sync-webdav-password`、`sync-e2ee-passphrase`）。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::OnceLock;

pub const NUTSTORE_URL: &str = "https://dav.jianguoyun.com/dav/";
pub const NUTSTORE_HELP_URL: &str = "https://www.jianguoyun.com/";
pub const PASSWORD_KEY_ID: &str = "sync-webdav-password";
pub const PASSPHRASE_KEY_ID: &str = "sync-e2ee-passphrase";

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncBackendKind {
    WebDav,
    S3,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncPresetInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: SyncBackendKind,
    pub default_endpoint: &'static str,
    pub default_region: &'static str,
    pub default_path_style: bool,
    pub help_url: Option<&'static str>,
}

pub const PRESETS: &[SyncPresetInfo] = &[
    SyncPresetInfo {
        id: "nutstore",
        name: "坚果云（WebDAV · 免费推荐）",
        kind: SyncBackendKind::WebDav,
        default_endpoint: NUTSTORE_URL,
        default_region: "",
        default_path_style: false,
        help_url: Some(NUTSTORE_HELP_URL),
    },
    SyncPresetInfo {
        id: "custom",
        name: "自定义 WebDAV（NAS / Alist / Nextcloud）",
        kind: SyncBackendKind::WebDav,
        default_endpoint: "",
        default_region: "",
        default_path_style: false,
        help_url: None,
    },
    SyncPresetInfo {
        id: "aliyun-oss",
        name: "阿里云 OSS",
        kind: SyncBackendKind::S3,
        default_endpoint: "https://oss-cn-hangzhou.aliyuncs.com",
        default_region: "cn-hangzhou",
        default_path_style: false,
        help_url: Some("https://oss.console.aliyun.com/"),
    },
    SyncPresetInfo {
        id: "tencent-cos",
        name: "腾讯云 COS",
        kind: SyncBackendKind::S3,
        default_endpoint: "https://cos.ap-shanghai.myqcloud.com",
        default_region: "ap-shanghai",
        default_path_style: false,
        help_url: Some("https://console.cloud.tencent.com/cos"),
    },
    SyncPresetInfo {
        id: "cloudflare-r2",
        name: "Cloudflare R2（免费 10 GB）",
        kind: SyncBackendKind::S3,
        default_endpoint: "",
        default_region: "auto",
        default_path_style: true,
        help_url: Some("https://dash.cloudflare.com/"),
    },
    SyncPresetInfo {
        id: "s3",
        name: "通用 S3 / MinIO",
        kind: SyncBackendKind::S3,
        default_endpoint: "https://s3.amazonaws.com",
        default_region: "us-east-1",
        default_path_style: false,
        help_url: None,
    },
];

pub fn find_preset(id: &str) -> &'static SyncPresetInfo {
    let wanted = id.trim();
    PRESETS
        .iter()
        .find(|preset| preset.id.eq_ignore_ascii_case(wanted))
        .unwrap_or(&PRESETS[0])
}

pub fn is_s3(id: &str) -> bool {
    find_preset(id).kind == SyncBackendKind::S3
}

/// 从常见 OSS / COS / R2 / S3 端点推断区域；推不出来就用预设默认值。
pub fn infer_region(preset: &str, endpoint: &str) -> String {
    if let Some(host) = host_of(endpoint) {
        if host.ends_with(".r2.cloudflarestorage.com") {
            return "auto".into();
        }
        if let Some(region) = capture(&host, r"(?:^|\.)oss-([a-z0-9-]+)\.aliyuncs\.com$") {
            return region;
        }
        if let Some(region) = capture(&host, r"(?:^|\.)cos\.([a-z0-9-]+)\.myqcloud\.com$") {
            return region;
        }
        if let Some(region) = capture(&host, r"(?:^|\.)s3[.-]([a-z0-9-]+)\.amazonaws\.com$") {
            return region;
        }
    }
    let preset = find_preset(preset);
    if preset.default_region.is_empty() {
        "us-east-1".into()
    } else {
        preset.default_region.into()
    }
}

fn host_of(endpoint: &str) -> Option<String> {
    reqwest::Url::parse(endpoint.trim())
        .ok()
        .map(|url| url.host_str().unwrap_or("").to_ascii_lowercase())
        .filter(|host| !host.is_empty())
}

fn capture(host: &str, pattern: &str) -> Option<String> {
    static CACHE: OnceLock<std::sync::Mutex<std::collections::HashMap<String, regex::Regex>>> =
        OnceLock::new();
    let cache = CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    let mut guard = cache.lock().ok()?;
    let regex = guard
        .entry(pattern.to_string())
        .or_insert_with(|| regex::Regex::new(pattern).expect("内置正则可以编译"));
    regex
        .captures(host)
        .and_then(|captures| captures.get(1))
        .map(|matched| matched.as_str().to_string())
}

/// `settings.json` 里的 `sync` 字段；密钥不在这里。
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct SyncSettings {
    pub enabled: bool,
    /// `PRESETS` 里的 id。
    pub preset: String,
    /// WebDAV 根地址或 S3 Endpoint。
    pub server_url: String,
    /// 远端子目录 / S3 key 前缀。
    pub remote_folder: String,
    /// WebDAV 用户名，或 S3 Access Key ID。
    pub username: String,
    pub bucket: String,
    pub region: String,
    pub path_style: bool,
    pub auto_sync: bool,
    pub encrypt_enabled: bool,
    pub device_id: String,
}

impl Default for SyncSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            preset: "nutstore".into(),
            server_url: NUTSTORE_URL.into(),
            remote_folder: "HuiYiSync".into(),
            username: String::new(),
            bucket: String::new(),
            region: String::new(),
            path_style: false,
            auto_sync: true,
            encrypt_enabled: false,
            device_id: String::new(),
        }
    }
}

impl SyncSettings {
    pub fn from_value(value: &Value) -> Self {
        if !value.is_object() {
            return Self::default();
        }
        serde_json::from_value(value.clone()).unwrap_or_default()
    }

    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or_else(|_| Value::Object(Default::default()))
    }

    pub fn backend_kind(&self) -> SyncBackendKind {
        find_preset(&self.preset).kind
    }

    /// 本机标识；跨设备判重与冲突日志用。
    pub fn ensure_device_id(&mut self) -> String {
        if self.device_id.trim().is_empty() {
            self.device_id = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
        }
        self.device_id.clone()
    }

    pub fn normalized_server_url(&self) -> String {
        let raw = self.server_url.trim();
        if raw.is_empty() {
            return String::new();
        }
        match self.backend_kind() {
            SyncBackendKind::WebDav => {
                if raw.ends_with('/') {
                    raw.to_string()
                } else {
                    format!("{raw}/")
                }
            }
            SyncBackendKind::S3 => raw.trim_end_matches('/').to_string(),
        }
    }

    pub fn normalized_folder(&self) -> String {
        let raw = self.remote_folder.trim().replace('\\', "/");
        let parts: Vec<&str> = raw
            .split('/')
            .filter(|part| !part.is_empty() && *part != "." && *part != "..")
            .collect();
        if parts.is_empty() {
            "HuiYiSync".into()
        } else {
            parts.join("/")
        }
    }

    pub fn effective_region(&self) -> String {
        let region = self.region.trim();
        if region.is_empty() {
            infer_region(&self.preset, &self.server_url)
        } else {
            region.to_string()
        }
    }

    /// 必填项齐不齐；密码与口令在密钥存储里，单独传进来判断。
    pub fn validate(
        &self,
        secret: Option<&str>,
        passphrase: Option<&str>,
    ) -> Result<(), SyncValidationError> {
        let url = self.normalized_server_url();
        match reqwest::Url::parse(&url) {
            Ok(parsed) if matches!(parsed.scheme(), "http" | "https") => {}
            _ => return Err(SyncValidationError::InvalidServerUrl),
        }
        if self.backend_kind() == SyncBackendKind::S3 && self.bucket.trim().is_empty() {
            return Err(SyncValidationError::MissingBucket);
        }
        if self.username.trim().is_empty() {
            return Err(SyncValidationError::MissingUsername);
        }
        if secret.map(str::trim).unwrap_or("").is_empty() {
            return Err(SyncValidationError::MissingPassword);
        }
        if self.encrypt_enabled && passphrase.map(str::trim).unwrap_or("").is_empty() {
            return Err(SyncValidationError::MissingPassphrase);
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncValidationError {
    InvalidServerUrl,
    MissingBucket,
    MissingUsername,
    MissingPassword,
    MissingPassphrase,
}

impl std::fmt::Display for SyncValidationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let message = match self {
            Self::InvalidServerUrl => "服务器地址不合法",
            Self::MissingBucket => "还没有填 Bucket",
            Self::MissingUsername => "还没有填用户名 / Access Key",
            Self::MissingPassword => "还没有填密码 / Secret Key",
            Self::MissingPassphrase => "开启了端到端加密，但还没有填同步口令",
        };
        write!(formatter, "{message}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_cover_webdav_and_s3() {
        assert_eq!(PRESETS.len(), 6);
        assert_eq!(find_preset("bear").id, "nutstore");
        assert_eq!(find_preset("ALIYUN-OSS").id, "aliyun-oss");
        assert!(is_s3("cloudflare-r2"));
        assert!(!is_s3("custom"));
        assert_eq!(find_preset("nutstore").default_endpoint, NUTSTORE_URL);
    }

    #[test]
    fn infers_regions_from_known_hosts() {
        assert_eq!(
            infer_region("aliyun-oss", "https://oss-cn-beijing.aliyuncs.com"),
            "cn-beijing"
        );
        assert_eq!(
            infer_region("tencent-cos", "https://cos.ap-guangzhou.myqcloud.com"),
            "ap-guangzhou"
        );
        assert_eq!(
            infer_region("s3", "https://s3.eu-west-1.amazonaws.com"),
            "eu-west-1"
        );
        assert_eq!(
            infer_region("cloudflare-r2", "https://abc.r2.cloudflarestorage.com"),
            "auto"
        );
        assert_eq!(infer_region("nutstore", "https://dav.jianguoyun.com/dav/"), "us-east-1");
        assert_eq!(infer_region("aliyun-oss", ""), "cn-hangzhou");
    }

    #[test]
    fn normalizes_urls_and_folders() {
        let settings = SyncSettings {
            preset: "custom".into(),
            server_url: "https://dav.example.com/dav".into(),
            remote_folder: " \\HuiYi//sync/../ ".into(),
            ..SyncSettings::default()
        };
        assert_eq!(settings.normalized_server_url(), "https://dav.example.com/dav/");
        assert_eq!(settings.normalized_folder(), "HuiYi/sync");

        let s3 = SyncSettings {
            preset: "s3".into(),
            server_url: "https://s3.example.com/".into(),
            remote_folder: "  ".into(),
            ..SyncSettings::default()
        };
        assert_eq!(s3.normalized_server_url(), "https://s3.example.com");
        assert_eq!(s3.normalized_folder(), "HuiYiSync");
    }

    #[test]
    fn validation_points_at_the_missing_field() {
        let mut settings = SyncSettings {
            server_url: String::new(),
            ..SyncSettings::default()
        };
        assert_eq!(
            settings.validate(None, None).unwrap_err(),
            SyncValidationError::InvalidServerUrl
        );

        settings.server_url = NUTSTORE_URL.into();
        assert_eq!(
            settings.validate(None, None).unwrap_err(),
            SyncValidationError::MissingUsername
        );

        settings.username = "me@example.com".into();
        assert_eq!(
            settings.validate(None, None).unwrap_err(),
            SyncValidationError::MissingPassword
        );
        assert!(settings.validate(Some("pass"), None).is_ok());

        settings.encrypt_enabled = true;
        assert_eq!(
            settings.validate(Some("pass"), Some("  ")).unwrap_err(),
            SyncValidationError::MissingPassphrase
        );
        assert!(settings.validate(Some("pass"), Some("口令")).is_ok());

        settings.preset = "aliyun-oss".into();
        settings.bucket = "  ".into();
        assert_eq!(
            settings.validate(Some("pass"), Some("口令")).unwrap_err(),
            SyncValidationError::MissingBucket
        );
    }

    #[test]
    fn settings_round_trip_through_value() {
        let settings = SyncSettings {
            enabled: true,
            username: "me".into(),
            encrypt_enabled: true,
            ..SyncSettings::default()
        };
        let value = settings.to_value();
        let loaded = SyncSettings::from_value(&value);
        assert!(loaded.enabled);
        assert!(loaded.encrypt_enabled);
        assert_eq!(loaded.username, "me");
        assert_eq!(loaded.normalized_folder(), "HuiYiSync");

        let garbage = SyncSettings::from_value(&serde_json::json!("nope"));
        assert!(!garbage.enabled);
        assert_eq!(garbage.preset, "nutstore");
    }

    #[test]
    fn device_id_is_created_once() {
        let mut settings = SyncSettings::default();
        let first = settings.ensure_device_id();
        assert_eq!(first.len(), 12);
        assert_eq!(settings.ensure_device_id(), first);
    }
}
