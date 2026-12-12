use serde::{Deserialize, Serialize};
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
        if let Some(root) = configured_data_root() {
            return Self::with_data_dir(root);
        }
        #[cfg(target_os = "macos")]
        {
            let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
            return Self {
                roaming: default_data_root(),
                local: default_data_root(),
                logs: home.join("Library").join("Logs").join("HuiYi"),
            };
        }
        #[cfg(not(target_os = "macos"))]
        {
            Self::with_data_dir(default_data_root())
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

/// 平台默认的数据根目录；不受用户选择影响，用于展示与「恢复默认」。
pub fn default_data_root() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Library")
            .join("Application Support")
            .join("HuiYi")
    }
    #[cfg(not(target_os = "macos"))]
    {
        dirs::data_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("HuiYi")
    }
}

/// 数据目录指针文件。必须放在数据目录之外，否则改目录后读不到旧位置；
/// 单独用 Meetra 文件夹，避免和旧版 HuiYi 数据混在一起。
pub fn location_file() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Library")
            .join("Application Support")
            .join("Meetra")
            .join("location.json")
    }
    #[cfg(not(target_os = "macos"))]
    {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Meetra")
            .join("location.json")
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LocationFile {
    data_root: String,
}

/// 读指针文件里的数据目录；不存在或损坏时当作没设置过。
pub fn configured_data_root() -> Option<PathBuf> {
    let file = location_file();
    let text = std::fs::read_to_string(file).ok()?;
    parse_location(&text)
}

fn parse_location(text: &str) -> Option<PathBuf> {
    let parsed: LocationFile = serde_json::from_str(text).ok()?;
    let root = parsed.data_root.trim();
    if root.is_empty() {
        None
    } else {
        Some(PathBuf::from(root))
    }
}

/// 选择/清除数据目录。只写指针，不动数据；迁移由调用方先做。
pub fn set_configured_data_root(root: Option<&Path>) -> Result<(), String> {
    let file = location_file();
    match root {
        Some(dir) => {
            validate_data_root(dir)?;
            std::fs::create_dir_all(dir).map_err(|error| format!("无法创建目录：{error}"))?;
            let probe = dir.join(".meetra-write-test");
            std::fs::write(&probe, b"ok").map_err(|error| format!("这个目录不可写：{error}"))?;
            let _ = std::fs::remove_file(&probe);
            if let Some(parent) = file.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|error| format!("无法创建配置目录：{error}"))?;
            }
            write_location(&file, dir)
        }
        None => {
            if file.is_file() {
                std::fs::remove_file(&file).map_err(|error| format!("无法恢复默认：{error}"))?;
            }
            Ok(())
        }
    }
}

fn write_location(file: &Path, dir: &Path) -> Result<(), String> {
    let json = serde_json::to_string_pretty(&LocationFile {
        data_root: dir.to_string_lossy().into_owned(),
    })
    .map_err(|error| error.to_string())?;
    std::fs::write(file, json).map_err(|error| format!("无法保存位置：{error}"))
}

/// 明显不能用、或会把数据写进应用包里的目录直接拒绝。
pub fn validate_data_root(dir: &Path) -> Result<(), String> {
    if !dir.is_absolute() {
        return Err("请选择绝对路径的文件夹".into());
    }
    if dir
        .components()
        .any(|part| part.as_os_str().to_string_lossy().ends_with(".app"))
    {
        return Err("数据目录不能放在应用程序包（.app）里".into());
    }
    Ok(())
}

/// 把当前数据复制到新目录（旧目录保留），返回复制的字节数。
pub fn migrate_data(current: &Path, target: &Path) -> Result<u64, String> {
    if current == target {
        return Ok(0);
    }
    // 防止把新目录选到旧目录里（或反过来）导致无限递归。
    if target.starts_with(current) || current.starts_with(target) {
        return Err("新目录不能和当前数据目录互相包含".into());
    }
    validate_data_root(target)?;
    std::fs::create_dir_all(target).map_err(|error| format!("无法创建目录：{error}"))?;
    let mut bytes = 0;
    copy_dir(current, target, &mut bytes)?;
    Ok(bytes)
}

fn copy_dir(from: &Path, to: &Path, bytes: &mut u64) -> Result<(), String> {
    for entry in std::fs::read_dir(from).map_err(|error| format!("无法读取 {from:?}：{error}"))? {
        let entry = entry.map_err(|error| error.to_string())?;
        // 日志不迁：新目录从重启后重新写，也避免复制正在写的文件。
        if entry.file_name().to_string_lossy() == "logs" {
            continue;
        }
        let source = entry.path();
        let destination = to.join(entry.file_name());
        let kind = entry.file_type().map_err(|error| error.to_string())?;
        if kind.is_dir() {
            std::fs::create_dir_all(&destination)
                .map_err(|error| format!("无法创建 {destination:?}：{error}"))?;
            copy_dir(&source, &destination, bytes)?;
        } else if kind.is_file() {
            std::fs::copy(&source, &destination)
                .map_err(|error| format!("无法复制 {source:?}：{error}"))?;
            *bytes += entry.metadata().map(|item| item.len()).unwrap_or(0);
        }
    }
    Ok(())
}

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

    #[test]
    fn location_round_trips_through_a_pointer_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("location.json");
        let root = dir.path().join("MeetraData");

        write_location(&file, &root).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("dataRoot"));
        assert_eq!(parse_location(&text), Some(root));

        // 空字符串和坏 JSON 都当作没设置过，不能把数据目录解析成相对路径。
        assert_eq!(parse_location(r#"{"dataRoot":"  "}"#), None);
        assert_eq!(parse_location("not json"), None);
    }

    #[test]
    fn app_bundles_are_not_valid_data_roots() {
        assert!(validate_data_root(Path::new("/Applications/Meetra.app/Contents/Data")).is_err());
        assert!(validate_data_root(Path::new("relative/dir")).is_err());
        assert!(validate_data_root(Path::new("/tmp/meetra-data")).is_ok());
    }

    #[test]
    fn migrating_copies_data_but_leaves_logs_behind() {
        let dir = tempfile::tempdir().unwrap();
        let current = dir.path().join("old");
        let target = dir.path().join("new");
        std::fs::create_dir_all(current.join("Sessions")).unwrap();
        std::fs::create_dir_all(current.join("logs")).unwrap();
        std::fs::write(current.join("settings.json"), b"{}").unwrap();
        std::fs::write(current.join("Sessions").join("s1.json"), b"{}").unwrap();
        std::fs::write(current.join("logs").join("debug.log"), b"log").unwrap();

        let bytes = migrate_data(&current, &target).unwrap();
        assert!(bytes > 0);
        assert!(target.join("settings.json").is_file());
        assert!(target.join("Sessions").join("s1.json").is_file());
        assert!(!target.join("logs").exists());
        // 旧目录保留，迁移只是复制。
        assert!(current.join("settings.json").is_file());
    }

    #[test]
    fn migrating_into_itself_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let current = dir.path().join("old");
        std::fs::create_dir_all(current.join("inner")).unwrap();
        assert!(migrate_data(&current, &current.join("inner")).is_err());
    }
}
