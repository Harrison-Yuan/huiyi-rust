//! 悬浮字幕窗口的原生调整：置顶、跨 Space、全屏应用上方、点击穿透、防截屏。
//!
//! Tauri 的窗口配置只能表达一部分，剩下的要直接改 `NSWindow`：
//! - `collectionBehavior` 让它出现在所有 Space，并浮在全屏应用上方；
//! - `hidesOnDeactivate = false` 保证切到会议软件时不消失；
//! - `ignoresMouseEvents` 让点击穿过去，会议软件继续拿到键盘焦点；
//! - `sharingType = .none` 让它不出现在屏幕共享与录屏里。

/// 悬浮窗口的开关。
#[derive(Clone, Copy, Debug)]
pub struct FloatingOptions {
    /// 屏幕共享与录屏里隐藏（默认开启）。
    pub hide_from_captures: bool,
    /// 点击穿透：不接收鼠标事件，因此不会抢焦点。
    pub click_through: bool,
}

impl Default for FloatingOptions {
    fn default() -> Self {
        Self {
            hide_from_captures: true,
            click_through: true,
        }
    }
}

#[cfg(target_os = "macos")]
pub fn configure(window: *mut std::ffi::c_void, options: FloatingOptions) -> Result<(), String> {
    use objc2_app_kit::{
        NSStatusWindowLevel, NSWindow, NSWindowCollectionBehavior, NSWindowSharingType,
    };

    if window.is_null() {
        return Err("窗口句柄为空".into());
    }
    // SAFETY: 句柄来自 Tauri 的 `ns_window()`，由窗口自身持有；调用方保证在主线程执行。
    let window: &NSWindow = unsafe { &*(window as *const NSWindow) };
    window.setLevel(NSStatusWindowLevel);
    window.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
    window.setHidesOnDeactivate(false);
    window.setIgnoresMouseEvents(options.click_through);
    window.setSharingType(if options.hide_from_captures {
        NSWindowSharingType::None
    } else {
        NSWindowSharingType::ReadOnly
    });
    Ok(())
}

/// 只切换「屏幕共享里是否可见」，不动其它悬浮属性。
#[cfg(target_os = "macos")]
pub fn set_hidden_from_captures(
    window: *mut std::ffi::c_void,
    hidden: bool,
) -> Result<(), String> {
    use objc2_app_kit::{NSWindow, NSWindowSharingType};

    if window.is_null() {
        return Err("窗口句柄为空".into());
    }
    // SAFETY: 同 `configure`。
    let window: &NSWindow = unsafe { &*(window as *const NSWindow) };
    window.setSharingType(if hidden {
        NSWindowSharingType::None
    } else {
        NSWindowSharingType::ReadOnly
    });
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub fn configure(_window: *mut std::ffi::c_void, _options: FloatingOptions) -> Result<(), String> {
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub fn set_hidden_from_captures(
    _window: *mut std::ffi::c_void,
    _hidden: bool,
) -> Result<(), String> {
    Ok(())
}
