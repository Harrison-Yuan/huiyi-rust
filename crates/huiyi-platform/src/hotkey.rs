//! 全局右 Option 监听：在任意前台应用里按住右 Option 说话。
//!
//! 主路径用 CGEventTap 监听 `flagsChanged`，按右 Option 的虚拟键码 61 判断按下/松开，
//! 需要「系统设置 → 隐私与安全性 → 辅助功能」授权；未授权时事件收不到。
//!
//! 兜底路径用 Carbon 的 `RegisterEventHotKey` 注册组合键 ⌃⌥Space。修饰键本身不会产生
//! keydown，所以 Carbon 只能挂在一个真实按键上，组合键跟主路径不一样；这条路不需要
//! 辅助功能权限，代价是会占用该组合键。系统偶尔漏发 keyUp，因此转发层做了按下/结束互转。

use core_foundation::runloop::CFRunLoop;
use core_graphics::event::{
    CGEvent, CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventTapProxy, CGEventType, CallbackResult, EventField,
};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// 右侧 Option 的虚拟键码。
const KEYCODE_RIGHT_OPTION: i64 = 61;

/// Carbon 兜底用的组合键：空格（键码 49）+ Control + Option。
const CARBON_KEYCODE_SPACE: u32 = 49;
const CARBON_MOD_CONTROL: u32 = 1 << 3;
const CARBON_MOD_OPTION: u32 = 1 << 2;

/// Carbon 兜底组合键的展示名。
pub const CARBON_COMBO_LABEL: &str = "⌃⌥Space";

/// 未授权时给用户的提示。
pub const HOTKEY_PERMISSION_HINT: &str =
    "无法监听全局右 Option：请在「系统设置 → 隐私与安全性 → 辅助功能」里允许会译，然后重启应用。";

/// 右 Option 的按下与松开。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TalkEvent {
    Press,
    Release,
}

/// 当前生效的监听方式。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HotkeyMode {
    /// CGEventTap，右 Option 按住说话。
    Tap,
    /// Carbon 兜底，⌃⌥Space 按住说话。
    Carbon,
}

const MODE_NONE: u8 = 0;
const MODE_TAP: u8 = 1;
const MODE_CARBON: u8 = 2;

static ACTIVE_MODE: AtomicU8 = AtomicU8::new(MODE_NONE);

/// 已经生效的监听方式；还没启动成功时是 None。
pub fn active_mode() -> Option<HotkeyMode> {
    match ACTIVE_MODE.load(Ordering::Relaxed) {
        MODE_TAP => Some(HotkeyMode::Tap),
        MODE_CARBON => Some(HotkeyMode::Carbon),
        _ => None,
    }
}

/// 按键监听句柄；线程或热键在应用生命周期内持续运行。
pub struct GlobalHotkey {
    mode: HotkeyMode,
    _join: Option<JoinHandle<()>>,
    _carbon: Option<CarbonHotkey>,
}

impl GlobalHotkey {
    /// 开始监听；`on_event` 在监听线程里被调用。
    ///
    /// 主路径（CGEventTap）失败时退回 Carbon 兜底，此时必须在主线程调用
    /// （应用启动的 setup 回调里就是主线程）。
    pub fn start<F>(on_event: F) -> Result<Self, String>
    where
        F: Fn(TalkEvent) + Send + Sync + 'static,
    {
        let on_event: Arc<dyn Fn(TalkEvent) + Send + Sync> = Arc::new(on_event);
        let permissions = crate::permissions::hotkey_permissions();

        if permissions.tap_allowed {
            let sender = Arc::clone(&on_event);
            match Self::start_tap(move |event| sender(event)) {
                Ok(join) => {
                    ACTIVE_MODE.store(MODE_TAP, Ordering::Relaxed);
                    return Ok(Self {
                        mode: HotkeyMode::Tap,
                        _join: Some(join),
                        _carbon: None,
                    });
                }
                Err(tap_error) => Self::start_carbon(on_event).map_err(|_| tap_error),
            }
        } else {
            Self::start_carbon(on_event)
        }
    }

    /// CGEventTap 主路径：独立线程跑 run loop。
    fn start_tap<F>(on_event: F) -> Result<JoinHandle<()>, String>
    where
        F: Fn(TalkEvent) + Send + 'static,
    {
        let pressed = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);
        let ready_ok = ready_tx.clone();

        let join = thread::Builder::new()
            .name("huiyi-hotkey".into())
            .spawn(move || {
                let was_pressed = Arc::clone(&pressed);
                let outcome = CGEventTap::with_enabled(
                    CGEventTapLocation::HID,
                    CGEventTapPlacement::HeadInsertEventTap,
                    CGEventTapOptions::ListenOnly,
                    vec![CGEventType::FlagsChanged],
                    move |_proxy: CGEventTapProxy, _etype, event: &CGEvent| {
                        let keycode =
                            event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE);
                        if keycode == KEYCODE_RIGHT_OPTION {
                            let alt = event
                                .get_flags()
                                .contains(CGEventFlags::CGEventFlagAlternate);
                            let was = was_pressed.swap(alt, Ordering::Relaxed);
                            if alt && !was {
                                on_event(TalkEvent::Press);
                            } else if !alt && was {
                                on_event(TalkEvent::Release);
                            }
                        }
                        CallbackResult::Keep
                    },
                    || {
                        let _ = ready_ok.send(Ok(()));
                        CFRunLoop::run_current();
                    },
                );
                if outcome.is_err() {
                    let _ = ready_tx.send(Err(HOTKEY_PERMISSION_HINT.to_string()));
                }
            })
            .map_err(|error| format!("无法启动按键监听线程：{error}"))?;

        match ready_rx.recv_timeout(Duration::from_secs(3)) {
            Ok(Ok(())) => Ok(join),
            Ok(Err(error)) => Err(error),
            Err(_) => Err("按键监听启动超时".into()),
        }
    }

    /// Carbon 兜底：注册 ⌃⌥Space，并把按下/松开转成同一套 TalkEvent。
    ///
    /// Carbon 偶尔漏发 keyUp（按住时又按了别的修饰键），所以这里做按下/结束互转：
    /// 已处于按下状态时再收到按下，就当作松开。
    fn start_carbon(
        on_event: Arc<dyn Fn(TalkEvent) + Send + Sync>,
    ) -> Result<Self, String> {
        let pressed = Arc::new(AtomicBool::new(false));
        let forward = Arc::clone(&on_event);
        let boxed: Box<dyn Fn(TalkEvent) + Send> = Box::new(move |event| {
            let was_pressed = pressed.load(Ordering::SeqCst);
            match event {
                TalkEvent::Press if was_pressed => {
                    pressed.store(false, Ordering::SeqCst);
                    forward(TalkEvent::Release);
                }
                TalkEvent::Press => {
                    pressed.store(true, Ordering::SeqCst);
                    forward(TalkEvent::Press);
                }
                TalkEvent::Release if was_pressed => {
                    pressed.store(false, Ordering::SeqCst);
                    forward(TalkEvent::Release);
                }
                TalkEvent::Release => {}
            }
        });

        carbon::install(boxed)?;
        ACTIVE_MODE.store(MODE_CARBON, Ordering::Relaxed);
        Ok(Self {
            mode: HotkeyMode::Carbon,
            _join: None,
            _carbon: Some(CarbonHotkey),
        })
    }

    /// 当前生效的监听方式。
    pub fn mode(&self) -> HotkeyMode {
        self.mode
    }
}

/// Carbon 热键的句柄；drop 时反注册。
pub struct CarbonHotkey;

impl Drop for CarbonHotkey {
    fn drop(&mut self) {
        carbon::uninstall();
    }
}

/// Carbon 组合键热键：只在主线程安装。
#[cfg(target_os = "macos")]
mod carbon {
    use super::{
        CARBON_KEYCODE_SPACE, CARBON_MOD_CONTROL, CARBON_MOD_OPTION, TalkEvent,
    };
    use std::os::raw::c_void;
    use std::sync::atomic::{AtomicPtr, Ordering};
    use std::sync::Mutex;

    /// Carbon 的 FourCC（大端四字符）。
    pub(super) const fn fourcc(bytes: &[u8; 4]) -> u32 {
        ((bytes[0] as u32) << 24)
            | ((bytes[1] as u32) << 16)
            | ((bytes[2] as u32) << 8)
            | bytes[3] as u32
    }

    const EVENT_CLASS_KEYBOARD: u32 = fourcc(b"khot");
    const EVENT_HOT_KEY_PRESSED: u32 = fourcc(b"khpd");
    const EVENT_HOT_KEY_RELEASED: u32 = fourcc(b"khpr");
    /// 我们的热键签名与编号。
    const HOT_KEY_SIGNATURE: u32 = fourcc(b"HuiY");
    const HOT_KEY_ID: u32 = 1;
    const NO_ERROR: i32 = 0;

    type EventTargetRef = *mut c_void;
    type EventHandlerCallRef = *mut c_void;
    type EventRef = *mut c_void;
    type EventHandlerUPP =
        unsafe extern "C" fn(EventHandlerCallRef, EventRef, *mut c_void) -> i32;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct EventTypeSpec {
        event_class: u32,
        event_kind: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct EventHotKeyID {
        signature: u32,
        id: u32,
    }

    #[link(name = "Carbon", kind = "framework")]
    extern "C" {
        fn GetApplicationEventTarget() -> EventTargetRef;
        fn InstallEventHandler(
            call_ref: EventHandlerCallRef,
            handler: EventHandlerUPP,
            num_types: u32,
            spec: *const EventTypeSpec,
            user_data: *mut c_void,
            installed: *mut EventHandlerCallRef,
        ) -> i32;
        fn RegisterEventHotKey(
            key_code: u32,
            modifiers: u32,
            hot_key_id: EventHotKeyID,
            target: EventTargetRef,
            options: u32,
            hot_key_ref: *mut *mut c_void,
        ) -> i32;
        fn UnregisterEventHotKey(hot_key_ref: *mut c_void) -> i32;
    }

    /// Carbon 回调只能拿到静态函数，因此用进程级唯一的转发闭包。
    static FORWARDER: Mutex<Option<Box<dyn Fn(TalkEvent) + Send>>> = Mutex::new(None);

    fn forward(event: TalkEvent) {
        if let Ok(guard) = FORWARDER.lock() {
            if let Some(callback) = guard.as_ref() {
                callback(event);
            }
        }
    }

    unsafe extern "C" fn on_pressed(
        _call_ref: EventHandlerCallRef,
        _event: EventRef,
        _user_data: *mut c_void,
    ) -> i32 {
        forward(TalkEvent::Press);
        NO_ERROR
    }

    unsafe extern "C" fn on_released(
        _call_ref: EventHandlerCallRef,
        _event: EventRef,
        _user_data: *mut c_void,
    ) -> i32 {
        forward(TalkEvent::Release);
        NO_ERROR
    }

    unsafe fn install_handler(handler: EventHandlerUPP, kind: u32) -> Result<(), String> {
        let spec = EventTypeSpec {
            event_class: EVENT_CLASS_KEYBOARD,
            event_kind: kind,
        };
        let status = InstallEventHandler(
            GetApplicationEventTarget(),
            handler,
            1,
            &spec,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        if status == NO_ERROR {
            Ok(())
        } else {
            Err(format!("InstallEventHandler 失败（{status}）"))
        }
    }

    /// 安装 Carbon 热键；`callback` 在 Carbon 事件派发线程（主线程）里被调用。
    pub fn install(callback: Box<dyn Fn(TalkEvent) + Send>) -> Result<(), String> {
        {
            let mut guard = FORWARDER
                .lock()
                .map_err(|_| "按键转发状态异常".to_string())?;
            *guard = Some(callback);
        }

        unsafe {
            let result = install_handler(on_pressed, EVENT_HOT_KEY_PRESSED)
                .and_then(|_| install_handler(on_released, EVENT_HOT_KEY_RELEASED));
            if let Err(error) = result {
                clear_forwarder();
                return Err(error);
            }
            let hot_key_id = EventHotKeyID {
                signature: HOT_KEY_SIGNATURE,
                id: HOT_KEY_ID,
            };
            let mut hot_key_ref: *mut c_void = std::ptr::null_mut();
            let status = RegisterEventHotKey(
                CARBON_KEYCODE_SPACE,
                CARBON_MOD_CONTROL | CARBON_MOD_OPTION,
                hot_key_id,
                GetApplicationEventTarget(),
                0,
                &mut hot_key_ref,
            );
            if status != NO_ERROR || hot_key_ref.is_null() {
                clear_forwarder();
                return Err(format!(
                    "RegisterEventHotKey 失败（{status}）：组合键可能已被其他应用占用"
                ));
            }
            HOT_KEY_REF.store(hot_key_ref, Ordering::Relaxed);
        }
        Ok(())
    }

    /// 反注册（进程级唯一热键）。
    pub fn uninstall() {
        unsafe {
            let hot_key_ref = HOT_KEY_REF.swap(std::ptr::null_mut(), Ordering::Relaxed);
            if !hot_key_ref.is_null() {
                UnregisterEventHotKey(hot_key_ref);
            }
        }
        clear_forwarder();
    }

    static HOT_KEY_REF: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

    fn clear_forwarder() {
        if let Ok(mut guard) = FORWARDER.lock() {
            *guard = None;
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod carbon {
    use super::{TalkEvent, HOTKEY_PERMISSION_HINT};

    /// 非 macOS 没有 Carbon 热键，只能提示用户去授权。
    pub fn install(_callback: Box<dyn Fn(TalkEvent) + Send>) -> Result<(), String> {
        Err(HOTKEY_PERMISSION_HINT.to_string())
    }

    pub fn uninstall() {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carbon_combo_is_a_real_key_with_modifiers() {
        // 修饰键本身不会产生 keydown，Carbon 只能挂在一个真实按键上。
        assert_ne!(CARBON_KEYCODE_SPACE, KEYCODE_RIGHT_OPTION as u32);
        assert_eq!(CARBON_MOD_CONTROL | CARBON_MOD_OPTION, 0b1100);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn fourcc_is_big_endian() {
        assert_eq!(carbon::fourcc(b"khot"), 0x6B68_6F74);
        assert_eq!(carbon::fourcc(b"khpd"), 0x6B68_7064);
    }
}
