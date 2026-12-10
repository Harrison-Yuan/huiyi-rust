//! 截图插图：调系统自带的 `screencapture -i` 选区域，存成 PNG。
//!
//! 用命令行而不是 ScreenCaptureKit：`-i` 的十字选区、Esc 取消、跨多屏
//! 都是系统行为，和 C# 版点「截图插入」的体验一致。

use std::path::Path;

#[cfg(target_os = "macos")]
pub fn capture_interactive(path: &Path) -> Result<(), String> {
    // 先删掉同名旧图，避免脚本失败时把旧截图当成本次结果。
    let _ = std::fs::remove_file(path);
    let status = std::process::Command::new("/usr/sbin/screencapture")
        .args(["-i", "-x", "-t", "png"])
        .arg(path)
        .status()
        .map_err(|error| format!("无法启动截图：{error}"))?;
    if !status.success() || !path.exists() {
        return Err("截图已取消".into());
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub fn capture_interactive(_path: &Path) -> Result<(), String> {
    Err("截图目前只支持 macOS".into())
}
