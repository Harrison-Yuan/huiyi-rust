//! 全局右 Option 监听：在任意前台应用里按住右 Option 说话。
//!
//! 用 CGEventTap 监听 `flagsChanged`，按右 Option 的虚拟键码 61 判断按下/松开。
//! 需要「系统设置 → 隐私与安全性 → 辅助功能」授权；未授权时事件收不到。

use core_foundation::runloop::CFRunLoop;
use core_graphics::event::{
    CGEvent, CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventTapProxy, CGEventType, CallbackResult, EventField,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// 右侧 Option 的虚拟键码。
const KEYCODE_RIGHT_OPTION: i64 = 61;

/// 未授权时给用户的提示。
pub const HOTKEY_PERMISSION_HINT: &str =
    "无法监听全局右 Option：请在「系统设置 → 隐私与安全性 → 辅助功能」里允许会译，然后重启应用。";

/// 右 Option 的按下与松开。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TalkEvent {
    Press,
    Release,
}

/// 全局按键监听；线程在应用生命周期内持续运行。
pub struct GlobalHotkey {
    _join: Option<JoinHandle<()>>,
}

impl GlobalHotkey {
    /// 开始监听；`on_event` 在监听线程里被调用。
    pub fn start<F>(on_event: F) -> Result<Self, String>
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
            Ok(Ok(())) => Ok(Self { _join: Some(join) }),
            Ok(Err(error)) => Err(error),
            Err(_) => Err("按键监听启动超时".into()),
        }
    }
}
