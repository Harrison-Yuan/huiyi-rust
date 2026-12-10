//! 云同步：远端清单、端到端加密、WebDAV 传输。
//!
//! 同步只搬运已结束的会议、词库、模板、分组与声纹库；录音、密钥和日志永不上传。
//! 参考实现：`huiyi/src/HuiYi.Core/Sync/`。

pub mod crypto;
pub mod engine;
pub mod metadata;
pub mod models;
pub mod settings;
pub mod transport;

pub use crypto::CryptoError;
pub use engine::{sync, SessionSync, SyncCredentials, SyncError, E2EE_PATH, MANIFEST_PATH};
pub use metadata::{MetadataSync, ORGANIZATION_PATH, GLOSSARY_PATH, TEMPLATES_PATH};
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
