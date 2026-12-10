//! 权限预检与引导：辅助功能、输入监控、麦克风、屏幕录制。
//!
//! 只读状态，不弹系统授权框；引导统一交给设置页的按钮跳到对应面板。
//! 事件监听能不能用，最可靠的判断是直接试建一个 listen-only event tap，
//! 因此 `tap_allowed()` 建完就丢，不留任何副作用。

use serde::Serialize;
#[cfg(target_os = "macos")]
use std::os::raw::{c_char, c_void};

/// 「系统设置 → 隐私与安全性」各面板的 URL 锚点。
pub const PANE_ACCESSIBILITY: &str = "com.apple.preference.security?Privacy_Accessibility";
pub const PANE_INPUT_MONITORING: &str = "com.apple.preference.security?Privacy_ListenEvent";
pub const PANE_MICROPHONE: &str = "com.apple.preference.security?Privacy_Microphone";
pub const PANE_SCREEN_RECORDING: &str = "com.apple.preference.security?Privacy_ScreenCapture";

/// 快捷键相关权限。
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HotkeyPermissions {
    /// 辅助功能（AXIsProcessTrusted）；未授权时全局按键收不到。
    pub accessibility: bool,
    /// 输入监控（CGPreflightListenEventAccess）；macOS 15 之前没有该 API，为 null。
    pub input_monitoring: Option<bool>,
    /// 事件监听是否可用（试建 event tap 的结果）。
    pub tap_allowed: bool,
}

#[cfg(target_os = "macos")]
#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> bool;
}

/// dlsym 的默认查找句柄（RTLD_DEFAULT），只在已加载的动态库里找符号。
#[cfg(target_os = "macos")]
const RTLD_DEFAULT: *mut c_void = -2isize as *mut c_void;

#[cfg(target_os = "macos")]
#[link(name = "System", kind = "dylib")]
extern "C" {
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

/// 系统有没有把「输入监控」授权给我们；旧系统没有对应 API 时返回 None。
#[cfg(target_os = "macos")]
pub fn input_monitoring_allowed() -> Option<bool> {
    // CGPreflightListenEventAccess 是 macOS 15 才导出的符号，直接 extern 声明会让
    // 旧系统启动时找不到符号，所以用 dlsym 探测。
    let name = std::ffi::CString::new("CGPreflightListenEventAccess").ok()?;
    let symbol = unsafe { dlsym(RTLD_DEFAULT, name.as_ptr()) };
    if symbol.is_null() {
        return None;
    }
    // SAFETY: 符号存在时其签名就是 `bool (void)`。
    let preflight = unsafe { std::mem::transmute::<*mut c_void, extern "C" fn() -> bool>(symbol) };
    Some(preflight())
}

#[cfg(not(target_os = "macos"))]
pub fn input_monitoring_allowed() -> Option<bool> {
    None
}

/// 辅助功能是否已授权。
#[cfg(target_os = "macos")]
pub fn accessibility_trusted() -> bool {
    unsafe { AXIsProcessTrusted() }
}

#[cfg(not(target_os = "macos"))]
pub fn accessibility_trusted() -> bool {
    true
}

/// 试建一个 listen-only event tap，判断按键监听能不能用。
#[cfg(target_os = "macos")]
pub fn tap_allowed() -> bool {
    use core_graphics::event::{
        CGEvent, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
        CGEventType, CallbackResult,
    };

    CGEventTap::new(
        CGEventTapLocation::HID,
        CGEventTapPlacement::HeadInsertEventTap,
        CGEventTapOptions::ListenOnly,
        vec![CGEventType::FlagsChanged],
        |_proxy, _kind, _event: &CGEvent| CallbackResult::Keep,
    )
    .is_ok()
}

#[cfg(not(target_os = "macos"))]
pub fn tap_allowed() -> bool {
    false
}

/// 汇总快捷键权限。
pub fn hotkey_permissions() -> HotkeyPermissions {
    HotkeyPermissions {
        accessibility: accessibility_trusted(),
        input_monitoring: input_monitoring_allowed(),
        tap_allowed: tap_allowed(),
    }
}

/// 打开「系统设置 → 隐私与安全性」里的指定面板。
#[cfg(target_os = "macos")]
pub fn open_privacy_pane(pane: &str) -> Result<(), String> {
    let url = format!("x-apple.systempreferences:{pane}");
    let status = std::process::Command::new("/usr/bin/open")
        .arg(&url)
        .status()
        .map_err(|error| format!("无法打开系统设置：{error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err("无法打开系统设置，请手动前往「隐私与安全性」。".into())
    }
}

#[cfg(not(target_os = "macos"))]
pub fn open_privacy_pane(_pane: &str) -> Result<(), String> {
    Err("当前平台没有对应的隐私设置面板。".into())
}

/// 给用户的引导文案：缺哪个权限就说哪个。
pub fn guidance(permissions: &HotkeyPermissions) -> Vec<&'static str> {
    let mut steps = Vec::new();
    if !permissions.accessibility {
        steps.push("在「系统设置 → 隐私与安全性 → 辅助功能」里勾选会译");
    }
    if permissions.input_monitoring == Some(false) {
        steps.push("在「系统设置 → 隐私与安全性 → 输入监控」里勾选会译");
    }
    if !permissions.tap_allowed {
        steps.push("授权后重启会译，全局按键监听才会生效");
    }
    steps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pane_urls_use_known_anchors() {
        assert!(PANE_ACCESSIBILITY.starts_with("com.apple.preference.security?"));
        assert!(PANE_INPUT_MONITORING.contains("Privacy_ListenEvent"));
        assert!(PANE_MICROPHONE.contains("Privacy_Microphone"));
        assert!(PANE_SCREEN_RECORDING.contains("Privacy_ScreenCapture"));
    }

    #[test]
    fn guidance_is_empty_when_everything_is_granted() {
        let granted = HotkeyPermissions {
            accessibility: true,
            input_monitoring: Some(true),
            tap_allowed: true,
        };
        assert!(guidance(&granted).is_empty());
    }

    #[test]
    fn guidance_skips_unknown_input_monitoring() {
        let missing = HotkeyPermissions {
            accessibility: true,
            input_monitoring: None,
            tap_allowed: false,
        };
        let steps = guidance(&missing);
        assert_eq!(steps.len(), 1);
        assert!(steps[0].contains("重启"));
    }

    #[test]
    fn permissions_probe_does_not_panic() {
        // 结果取决于本机授权状态，这里只保证调用安全。
        let _ = hotkey_permissions();
    }
}
