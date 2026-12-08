use huiyi_core::keys::{validate_provider_id, KeyError, KeyStore};

const SERVICE: &str = "io.github.lingyichen.huiyi.rust";

#[cfg(target_os = "macos")]
mod imp {
    use super::*;
    use security_framework::passwords::{
        delete_generic_password, get_generic_password, set_generic_password,
    };

    /// 每个 AI 服务一条 Keychain 记录；account 是服务 id，service 是固定的应用标识。
    pub struct KeychainStore {
        service: String,
    }

    impl Default for KeychainStore {
        fn default() -> Self {
            Self::new()
        }
    }

    impl KeychainStore {
        pub fn new() -> Self {
            Self {
                service: SERVICE.into(),
            }
        }

        fn account(provider_id: &str) -> Result<&str, KeyError> {
            validate_provider_id(provider_id)?;
            Ok(provider_id)
        }
    }

    impl KeyStore for KeychainStore {
        fn read(&self, provider_id: &str) -> Result<Option<String>, KeyError> {
            let account = Self::account(provider_id)?;
            match get_generic_password(&self.service, account) {
                Ok(bytes) => {
                    let text = String::from_utf8(bytes)
                        .map_err(|_| KeyError("密钥不是有效的 UTF-8".into()))?;
                    let text = text.trim();
                    Ok((!text.is_empty()).then(|| text.to_string()))
                }
                Err(error) if error.code() == -25300 => Ok(None),
                Err(error) => Err(KeyError(format!("Keychain 读取失败（{}）", error.code()))),
            }
        }

        fn save(&self, provider_id: &str, key: &str) -> Result<(), KeyError> {
            let account = Self::account(provider_id)?;
            let key = key.trim();
            if key.is_empty() {
                return Err(KeyError("密钥为空".into()));
            }
            // set_generic_password 在已有条目上会返回重复错误，先删再写。
            let _ = delete_generic_password(&self.service, account);
            set_generic_password(&self.service, account, key.as_bytes())
                .map_err(|error| KeyError(format!("Keychain 保存失败（{}）", error.code())))
        }

        fn remove(&self, provider_id: &str) -> Result<(), KeyError> {
            let account = Self::account(provider_id)?;
            match delete_generic_password(&self.service, account) {
                Ok(()) => Ok(()),
                Err(error) if error.code() == -25300 => Ok(()),
                Err(error) => Err(KeyError(format!("Keychain 删除失败（{}）", error.code()))),
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::*;

    /// 非 macOS 平台暂时没有密钥存储；Windows 版会用 DPAPI 实现同一接口。
    pub struct KeychainStore;

    impl Default for KeychainStore {
        fn default() -> Self {
            Self
        }
    }

    impl KeychainStore {
        pub fn new() -> Self {
            Self
        }
    }

    impl KeyStore for KeychainStore {
        fn read(&self, _provider_id: &str) -> Result<Option<String>, KeyError> {
            Err(KeyError("当前平台还没有密钥存储".into()))
        }

        fn save(&self, _provider_id: &str, _key: &str) -> Result<(), KeyError> {
            Err(KeyError("当前平台还没有密钥存储".into()))
        }

        fn remove(&self, _provider_id: &str) -> Result<(), KeyError> {
            Err(KeyError("当前平台还没有密钥存储".into()))
        }
    }
}

pub use imp::KeychainStore;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unsafe_provider_ids() {
        let store = KeychainStore::new();
        assert!(store.read("../../etc").is_err());
        assert!(store.save("a/b", "key").is_err());
    }
}
