//! 云同步：远端清单、端到端加密、WebDAV 传输。
//!
//! 同步只搬运已结束的会议、词库、模板、分组与声纹库；录音、密钥和日志永不上传。
//! 参考实现：`huiyi/src/HuiYi.Core/Sync/`。

pub mod crypto;
pub mod engine;
pub mod metadata;
pub mod models;
pub mod s3;
pub mod settings;
pub mod transport;

pub use crypto::CryptoError;
pub use engine::{sync, SessionSync, SyncCredentials, SyncError, E2EE_PATH, MANIFEST_PATH};
pub use metadata::{MetadataSync, GLOSSARY_PATH, ORGANIZATION_PATH, TEMPLATES_PATH};
pub use s3::S3Transport;
pub use models::{
    BlobRef, E2eeHeader, LocalSyncItem, LocalSyncState, SessionEntry, SyncManifest, SyncState,
    SyncSummary,
};
pub use settings::{
    find_preset, infer_region, is_s3, SyncBackendKind, SyncPresetInfo, SyncSettings,
    SyncValidationError, PASSPHRASE_KEY_ID, PASSWORD_KEY_ID, PRESETS,
};
pub use transport::{
    Blob, BlobStatus, PutResult, PutStatus, SyncFailure, Transport, TransportError,
    WebDavTransport,
};

/// 按设置构造传输层：WebDAV 或 S3 兼容存储。
pub fn transport_for(
    settings: &SyncSettings,
    secret: &str,
) -> Result<Box<dyn Transport>, TransportError> {
    match settings.backend_kind() {
        SyncBackendKind::WebDav => Ok(Box::new(WebDavTransport::new(
            &settings.normalized_server_url(),
            &settings.normalized_folder(),
            settings.username.trim(),
            secret,
        )?)),
        SyncBackendKind::S3 => Ok(Box::new(S3Transport::new(
            &settings.normalized_server_url(),
            &settings.bucket,
            &settings.effective_region(),
            &settings.normalized_folder(),
            settings.username.trim(),
            secret,
            settings.path_style,
        )?)),
    }
}
