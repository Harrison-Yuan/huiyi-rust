use std::fmt;

/// 平台密钥存储。macOS 用 Keychain，Windows 用 DPAPI；密钥绝不写进 settings、日志或导出。
pub trait KeyStore: Send + Sync {
    fn read(&self, provider_id: &str) -> Result<Option<String>, KeyError>;
    fn save(&self, provider_id: &str, key: &str) -> Result<(), KeyError>;
    fn remove(&self, provider_id: &str) -> Result<(), KeyError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyError(pub String);

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for KeyError {}

pub fn validate_provider_id(provider_id: &str) -> Result<(), KeyError> {
    if provider_id.is_empty()
        || provider_id == "."
        || provider_id == ".."
        || provider_id.contains('/')
        || provider_id.contains('\\')
        || provider_id.contains('\0')
    {
        return Err(KeyError("服务 id 不合法".into()));
    }
    Ok(())
}
