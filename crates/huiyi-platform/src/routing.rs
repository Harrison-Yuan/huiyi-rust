//! 音频设备枚举与虚拟麦克风：给设置页看设备、检测 BlackHole、切换默认输入。
//!
//! 判断“是不是虚拟麦克风”交给 `huiyi_core::routing`，这里负责用 cpal 列设备、查驱动文件、
//! 以及在装了 `SwitchAudioSource` 时切换/恢复默认输入。

use cpal::traits::{DeviceTrait, HostTrait};
use huiyi_core::routing;
use sha2::{Digest, Sha256};
use std::path::PathBuf;
#[cfg(target_os = "macos")]
use std::process::Command;

/// BlackHole 官方下载页。
pub const BLACKHOLE_DOWNLOAD_URL: &str = "https://existential.audio/blackhole/";

/// 当前系统音频设备概况。
#[derive(Clone, Debug, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Devices {
    pub input: Vec<String>,
    pub output: Vec<String>,
    pub default_input: Option<String>,
    pub virtual_mic: Option<String>,
}

/// 虚拟麦克风安装情况。
#[derive(Clone, Debug, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VirtualMicInfo {
    pub installed: bool,
    pub driver_path: Option<String>,
    pub sha256: Option<String>,
    /// 是否装了能切换默认输入的命令行工具。
    pub switch_tool: bool,
}

/// 麦克风还没授权时别去枚举输入设备：CoreAudio 会先把系统授权框弹出来，
/// 而我们要把授权留给首次启动引导和设置页，不让它在冷启动时抢先弹。
#[cfg(target_os = "macos")]
fn microphone_authorized() -> bool {
    crate::permissions::microphone_status() == "authorized"
}

/// 其它平台没有这种“一枚举就弹框”的行为，直接允许枚举，否则设备列表会是空的。
#[cfg(not(target_os = "macos"))]
fn microphone_authorized() -> bool {
    true
}

/// 当前默认输入设备名；用于判断麦克风有没有被拔掉或切走。
pub fn default_input_name() -> Option<String> {
    if !microphone_authorized() {
        return None;
    }
    cpal::default_host()
        .default_input_device()
        .and_then(|device| device.name().ok())
}

/// 列出系统音频设备；拿不到时返回空列表。
pub fn devices() -> Devices {
    let host = cpal::default_host();

    let input: Vec<String> = if microphone_authorized() {
        match host.input_devices() {
            Ok(iter) => iter.filter_map(|device| device.name().ok()).collect(),
            Err(_) => Vec::new(),
        }
    } else {
        Vec::new()
    };
    let output: Vec<String> = match host.output_devices() {
        Ok(iter) => iter.filter_map(|device| device.name().ok()).collect(),
        Err(_) => Vec::new(),
    };
    let default_input = default_input_name();
    let virtual_mic = routing::find_virtual_mic(&input).cloned();

    Devices {
        input,
        output,
        default_input,
        virtual_mic,
    }
}

/// BlackHole 驱动可执行文件的候选路径。
#[cfg(target_os = "macos")]
fn driver_candidates() -> Vec<PathBuf> {
    let base = "/Library/Audio/Plug-Ins/HAL";
    ["2ch", "16ch", "64ch"]
        .iter()
        .map(|channels| {
            PathBuf::from(base)
                .join(format!("BlackHole{channels}.driver"))
                .join("Contents/MacOS")
                .join(format!("BlackHole{channels}"))
        })
        .collect()
}

/// BlackHole 是 macOS 的 HAL 驱动，其它平台没有对应文件。
#[cfg(not(target_os = "macos"))]
fn driver_candidates() -> Vec<PathBuf> {
    Vec::new()
}

fn driver_binary() -> Option<PathBuf> {
    driver_candidates().into_iter().find(|path| path.is_file())
}

fn sha256_file(path: &PathBuf) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut file, &mut hasher).ok()?;
    Some(hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// 是否装了能切换默认输入的命令行工具。
#[cfg(target_os = "macos")]
pub fn switch_tool_installed() -> bool {
    Command::new("SwitchAudioSource")
        .arg("-c")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

/// 其它平台还没有对应的切换实现，如实报没有工具。
#[cfg(not(target_os = "macos"))]
pub fn switch_tool_installed() -> bool {
    false
}

/// 汇总虚拟麦克风安装情况；有驱动文件时顺便算一下 SHA-256。
pub fn virtual_mic_info() -> VirtualMicInfo {
    let driver = driver_binary();
    let detected = devices().virtual_mic.is_some();
    VirtualMicInfo {
        installed: driver.is_some() || detected,
        driver_path: driver.as_ref().map(|path| path.display().to_string()),
        sha256: driver.as_ref().and_then(sha256_file),
        switch_tool: switch_tool_installed(),
    }
}

/// 把默认输入切到指定设备。
///
/// macOS 没有稳定的系统命令直接改默认输入，这里用常见工具 `SwitchAudioSource`；
/// 没装时给出明确错误，调用方提示用户手动切换即可。
#[cfg(target_os = "macos")]
pub fn set_default_input(name: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("设备名为空".into());
    }
    let output = Command::new("SwitchAudioSource")
        .args(["-t", "input", "-s", name])
        .output()
        .map_err(|_| {
            "没有找到 SwitchAudioSource；请先安装它，或在「系统设置 → 声音」里手动切换默认输入。"
                .to_string()
        })?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr);
        let message = message.trim();
        return Err(if message.is_empty() {
            format!("切换默认输入到「{name}」失败")
        } else {
            message.to_string()
        });
    }
    Ok(())
}

/// 其它平台还没接系统默认输入切换，直接说明要手动改，别假装成功。
#[cfg(not(target_os = "macos"))]
pub fn set_default_input(name: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("设备名为空".into());
    }
    Err(format!(
        "当前平台还不支持自动切换默认输入；请在系统声音设置里把输入切到「{name}」"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_formats_lowercase() {
        assert_eq!(hex(&[0x00, 0x0f, 0xab, 0xff]), "000fabff");
        assert_eq!(hex(&[]), "");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn driver_candidates_cover_common_channels() {
        let names: Vec<String> = driver_candidates()
            .iter()
            .map(|path| path.display().to_string())
            .collect();
        assert!(names.iter().any(|name| name.contains("BlackHole2ch")));
        assert!(names.iter().any(|name| name.contains("BlackHole16ch")));
    }
}
