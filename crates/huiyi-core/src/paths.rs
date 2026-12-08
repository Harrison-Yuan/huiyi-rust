use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// 会译的数据目录。设置与会议记录可漫游，模型、录音和日志留在本机。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    pub roaming: PathBuf,
    pub local: PathBuf,
    pub logs: PathBuf,
}

impl Paths {
    /// 按平台解析默认目录；`HUIYI_DATA` 可把设置与记录指到另一个目录（测试、演示）。
    pub fn resolve() -> Self {
        if let Some(data) = std::env::var_os("HUIYI_DATA").filter(|v| !v.is_empty()) {
            return Self::with_data_dir(PathBuf::from(data));
        }
        #[cfg(target_os = "macos")]
        {
            let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
            let app_support = home.join("Library").join("Application Support");
            return Self {
                roaming: app_support.join("HuiYi"),
                local: app_support.join("HuiYi"),
                logs: home.join("Library").join("Logs").join("HuiYi"),
            };
        }
        #[cfg(not(target_os = "macos"))]
        {
            let base = dirs::data_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join("HuiYi");
            Self {
                logs: base.join("logs"),
                roaming: base.clone(),
                local: base,
            }
        }
    }

    /// 设置、记录、模型和日志都放在同一个目录下，适合测试与 `HUIYI_DATA`。
    pub fn with_data_dir(dir: impl Into<PathBuf>) -> Self {
        let dir = dir.into();
        Self {
            roaming: dir.clone(),
            local: dir.clone(),
            logs: dir.join("logs"),
        }
    }

    pub fn ensure(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.roaming)?;
        std::fs::create_dir_all(&self.local)?;
        std::fs::create_dir_all(&self.logs)?;
        std::fs::create_dir_all(self.sessions())?;
        std::fs::create_dir_all(self.models())?;
        std::fs::create_dir_all(self.recordings())?;
        Ok(())
    }

    pub fn settings_file(&self) -> PathBuf {
        self.roaming.join("settings.json")
    }

    pub fn sessions(&self) -> PathBuf {
        self.roaming.join("Sessions")
    }

    pub fn models(&self) -> PathBuf {
        self.local.join("models")
    }

    pub fn recordings(&self) -> PathBuf {
        self.local.join("recordings")
    }

    pub fn debug_log(&self) -> PathBuf {
        self.logs.join("debug.log")
    }

    pub fn session_folder(&self, id: &str) -> PathBuf {
        self.sessions().join(safe_folder_name(id))
    }
}

/// 会议 id 只允许作为单层文件夹名，避免路径穿越。
fn safe_folder_name(id: &str) -> &str {
    if id.is_empty()
        || id == "."
        || id == ".."
        || id.contains('/')
        || id.contains('\\')
        || id.contains('\0')
    {
        "_invalid"
    } else {
        id
    }
}

static PATHS: OnceLock<Paths> = OnceLock::new();

/// 进程内共享的数据目录；首次访问时按平台解析。
pub fn paths() -> &'static Paths {
    PATHS.get_or_init(Paths::resolve)
}

/// 在启动早期固定目录；重复调用不会覆盖第一次的结果。
pub fn init_paths(value: Paths) -> &'static Paths {
    let _ = PATHS.set(value);
    paths()
}

/// 确保目录存在，并返回共享路径。
pub fn ensure_paths() -> std::io::Result<&'static Paths> {
    let p = paths();
    p.ensure()?;
    Ok(p)
}

/// 仅用于测试与诊断：判断一个路径是否在数据目录内。
pub fn is_inside(root: &Path, candidate: &Path) -> bool {
    candidate.starts_with(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_dir_override_has_expected_layout() {
        let p = Paths::with_data_dir("/tmp/huiyi-test");
        assert_eq!(
            p.settings_file(),
            PathBuf::from("/tmp/huiyi-test/settings.json")
        );
        assert_eq!(p.sessions(), PathBuf::from("/tmp/huiyi-test/Sessions"));
        assert_eq!(p.models(), PathBuf::from("/tmp/huiyi-test/models"));
        assert_eq!(
            p.debug_log(),
            PathBuf::from("/tmp/huiyi-test/logs/debug.log")
        );
    }

    #[test]
    fn unsafe_session_id_does_not_escape_root() {
        let p = Paths::with_data_dir("/tmp/huiyi-test");
        assert_eq!(p.session_folder("../../etc"), p.sessions().join("_invalid"));
    }
}
