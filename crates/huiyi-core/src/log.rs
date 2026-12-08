use crate::paths::paths;
use std::io::Write;
use std::sync::Mutex;

static GATE: Mutex<()> = Mutex::new(());

/// 调试日志只记耗时、状态和错误类型，绝不写逐字稿、译文或密钥。
pub fn debug(message: impl AsRef<str>) {
    let line = format!(
        "{} {}\n",
        chrono::Local::now().format("%H:%M:%S%.3f"),
        message.as_ref()
    );
    let _guard = GATE.lock();
    let p = paths();
    let _ = std::fs::create_dir_all(&p.logs);
    let file = p.debug_log();
    if let Ok(meta) = std::fs::metadata(&file) {
        // 超过 5 MB 就重新开始，避免长期运行把磁盘写满。
        if meta.len() > 5_000_000 {
            let _ = std::fs::remove_file(&file);
        }
    }
    if let Ok(mut out) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&file)
    {
        let _ = out.write_all(line.as_bytes());
    }
}
