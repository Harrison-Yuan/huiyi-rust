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
    // 其它平台没有「辅助功能」这一层授权，如实报未授权，界面才不会显示「已授权」却收不到按键。
    false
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

/// 采集相关权限：麦克风与屏幕录制。
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaPermissions {
    /// 麦克风：`authorized` / `denied` / `restricted` / `not-determined` / `unknown`。
    pub microphone: String,
    /// 屏幕录制（ScreenCaptureKit 采系统声音要用）。
    pub screen_recording: bool,
}

impl MediaPermissions {
    pub fn microphone_ready(&self) -> bool {
        self.microphone == "authorized"
    }
}

/// 麦克风授权状态；用 AVFoundation 的 `AVCaptureDevice` 查询，不会弹授权框。
#[cfg(target_os = "macos")]
pub fn microphone_status() -> &'static str {
    use objc2::msg_send;
    use objc2::runtime::AnyClass;
    use objc2_foundation::NSString;

    // AVMediaTypeAudio 就是字符串 "soun"；框架没链接时类查不到，如实返回 unknown。
    #[link(name = "AVFoundation", kind = "framework")]
    extern "C" {}

    let Some(class) = AnyClass::get(c"AVCaptureDevice") else {
        return "unknown";
    };
    let media = NSString::from_str("soun");
    // SAFETY: authorizationStatusForMediaType: 是类方法，参数为 NSString，返回 NSInteger。
    let status: isize = unsafe { msg_send![class, authorizationStatusForMediaType: &*media] };
    match status {
        0 => "not-determined",
        1 => "restricted",
        2 => "denied",
        3 => "authorized",
        _ => "unknown",
    }
}

#[cfg(not(target_os = "macos"))]
pub fn microphone_status() -> &'static str {
    "unknown"
}

/// 屏幕录制是否已授权（只查询，不弹框）。
#[cfg(target_os = "macos")]
pub fn screen_recording_allowed() -> bool {
    core_graphics::access::ScreenCaptureAccess.preflight()
}

#[cfg(not(target_os = "macos"))]
pub fn screen_recording_allowed() -> bool {
    // 只有 macOS 的 ScreenCaptureKit 需要这层授权；其它平台还没有系统声音采集，如实报未授权。
    false
}

/// 请求屏幕录制授权：系统会弹一次授权框，返回请求后的状态。
///
/// 首次调用会把这个进程加进「屏幕录制」列表，用户勾选后需要重启应用才生效。
#[cfg(target_os = "macos")]
pub fn request_screen_recording() -> bool {
    core_graphics::access::ScreenCaptureAccess.request()
}

#[cfg(not(target_os = "macos"))]
pub fn request_screen_recording() -> bool {
    // 该平台没有「屏幕录制」授权可申请，直接如实返回 false，避免界面显示已授权。
    false
}

/// 汇总采集权限。
pub fn media_permissions() -> MediaPermissions {
    MediaPermissions {
        microphone: microphone_status().to_string(),
        screen_recording: screen_recording_allowed(),
    }
}

/// 采集权限的引导文案。
#[cfg(target_os = "macos")]
pub fn media_guidance(permissions: &MediaPermissions) -> Vec<&'static str> {
    let mut steps = Vec::new();
    match permissions.microphone.as_str() {
        "authorized" => {}
        "not-determined" => steps.push("第一次开始记录时会弹出麦克风授权，点「允许」即可"),
        "denied" | "restricted" => {
            steps.push("在「系统设置 → 隐私与安全性 → 麦克风」里勾选会译")
        }
        _ => steps.push("查不到麦克风授权状态，开始记录时按提示授权"),
    }
    if !permissions.screen_recording {
        steps.push("在「系统设置 → 隐私与安全性 → 屏幕录制」里勾选会译，然后重启会译");
        steps.push("录屏授权前只能录麦克风，听不到电脑里的声音");
    }
    steps
}

/// 采集权限的引导文案；非 macOS 没有屏幕录制这一层，只讲麦克风。
#[cfg(not(target_os = "macos"))]
pub fn media_guidance(permissions: &MediaPermissions) -> Vec<&'static str> {
    let mut steps = Vec::new();
    if !permissions.microphone_ready() {
        steps.push("第一次开始记录时会申请麦克风权限；没声音就到「设置 → 隐私和安全性 → 麦克风」里允许会译");
    }
    steps.push("当前平台暂不支持采集电脑里的声音，只能录麦克风");
    steps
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

#[cfg(target_os = "windows")]
pub fn open_privacy_pane(_pane: &str) -> Result<(), String> {
    // Windows 只有麦克风隐私开关，忽略具体面板直接打开它。
    let status = std::process::Command::new("cmd")
        .args(["/C", "start", "", "ms-settings:privacy-microphone"])
        .status()
        .map_err(|error| format!("无法打开系统设置：{error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err("无法打开系统设置，请手动前往「设置 → 隐私和安全性 → 麦克风」。".into())
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn open_privacy_pane(_pane: &str) -> Result<(), String> {
    Err("当前平台没有对应的隐私设置面板。".into())
}

/// 给用户的引导文案：缺哪个权限就说哪个。
#[cfg(target_os = "macos")]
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

/// 非 macOS 没有辅助功能/输入监控这套授权，全局热键也还没实现，直接说明现状。
#[cfg(not(target_os = "macos"))]
pub fn guidance(_permissions: &HotkeyPermissions) -> Vec<&'static str> {
    vec!["当前平台还没有全局按住说话；窗口在前台时按住右 Alt 也能触发同传"]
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

    #[cfg(target_os = "macos")]
    #[test]
    fn guidance_is_empty_when_everything_is_granted() {
        let granted = HotkeyPermissions {
            accessibility: true,
            input_monitoring: Some(true),
            tap_allowed: true,
        };
        assert!(guidance(&granted).is_empty());
    }

    #[cfg(target_os = "macos")]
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

    #[cfg(target_os = "macos")]
    #[test]
    fn media_guidance_names_missing_pieces() {
        let granted = MediaPermissions {
            microphone: "authorized".into(),
            screen_recording: true,
        };
        assert!(media_guidance(&granted).is_empty());

        let denied = MediaPermissions {
            microphone: "denied".into(),
            screen_recording: false,
        };
        let steps = media_guidance(&denied);
        assert!(steps.iter().any(|step| step.contains("麦克风")));
        assert!(steps.iter().any(|step| step.contains("屏幕录制")));

        let pending = MediaPermissions {
            microphone: "not-determined".into(),
            screen_recording: true,
        };
        let steps = media_guidance(&pending);
        assert_eq!(steps.len(), 1);
        assert!(steps[0].contains("允许"));
    }

    #[test]
    fn media_probe_reports_a_known_microphone_state() {
        let permissions = media_permissions();
        let known = ["authorized", "denied", "restricted", "not-determined", "unknown"];
        assert!(
            known.contains(&permissions.microphone.as_str()),
            "未知的麦克风状态：{}",
            permissions.microphone
        );
    }
}
