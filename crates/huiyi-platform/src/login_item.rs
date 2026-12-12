//! 登录启动：用 macOS 13 的 `SMAppService` 把应用注册成登录项。
//!
//! 不用 LaunchAgent plist：`SMAppService` 是系统推荐的做法，
//! 用户能在「系统设置 → 通用 → 登录项」里看到并随时关掉。

#[cfg(target_os = "macos")]
#[link(name = "ServiceManagement", kind = "framework")]
extern "C" {}

#[cfg(target_os = "macos")]
mod imp {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject};

    /// `SMAppServiceStatus`：0 未注册、1 已启用、2 等待用户批准、3 找不到。
    const STATUS_ENABLED: i64 = 1;
    const STATUS_REQUIRES_APPROVAL: i64 = 2;

    fn main_app_service() -> Result<*mut AnyObject, String> {
        let Some(class) = AnyClass::get(c"SMAppService") else {
            return Err("登录启动需要 macOS 13 或更新版本".into());
        };
        // SAFETY: 只发一条消息，不持有返回对象的所有权。
        let service: *mut AnyObject = unsafe { msg_send![class, mainAppService] };
        if service.is_null() {
            return Err("无法读取登录项".into());
        }
        Ok(service)
    }

    fn status(service: *mut AnyObject) -> i64 {
        // SAFETY: service 来自 `mainAppService`，由系统持有。
        unsafe { msg_send![service, status] }
    }

    pub fn set(enabled: bool) -> Result<(), String> {
        let service = main_app_service()?;
        let mut error: *mut AnyObject = std::ptr::null_mut();
        // SAFETY: Swift 的 `throws` 方法导出成 `...AndReturnError:`，第二个参数是 NSError**。
        let ok: bool = unsafe {
            if enabled {
                msg_send![service, registerAndReturnError: &mut error]
            } else {
                msg_send![service, unregisterAndReturnError: &mut error]
            }
        };
        if ok {
            Ok(())
        } else {
            Err(format!("登录项设置失败（状态 {}）", status(service)))
        }
    }

    pub fn enabled() -> Result<bool, String> {
        let service = main_app_service()?;
        let value = status(service);
        Ok(value == STATUS_ENABLED || value == STATUS_REQUIRES_APPROVAL)
    }
}

#[cfg(target_os = "macos")]
pub use imp::{enabled, set};

#[cfg(not(target_os = "macos"))]
pub fn set(_enabled: bool) -> Result<(), String> {
    // 其它平台还没接开机启动，返回错误而不是假装成功，否则界面开关会自己弹回去。
    Err("当前平台还不支持开机启动".into())
}

#[cfg(not(target_os = "macos"))]
pub fn enabled() -> Result<bool, String> {
    Ok(false)
}
