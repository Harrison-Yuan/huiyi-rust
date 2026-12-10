//! 系统通知：会议保存、纪要生成完成时提一句，免得用户一直盯着窗口。
//!
//! 用 `NSUserNotification`（虽然官方标记为废弃，但不需要额外授权弹窗，
//! 也不会像 `UNUserNotificationCenter` 那样要求处理 delegate）。

#[cfg(target_os = "macos")]
#[allow(deprecated)]
pub fn notify(title: &str, body: &str) -> Result<(), String> {
    use objc2_foundation::{NSUserNotification, NSUserNotificationCenter, NSString};

    let notification = NSUserNotification::new();
    notification.setTitle(Some(&NSString::from_str(title)));
    notification.setInformativeText(Some(&NSString::from_str(body)));
    NSUserNotificationCenter::defaultUserNotificationCenter()
        .deliverNotification(&notification);
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub fn notify(_title: &str, _body: &str) -> Result<(), String> {
    Ok(())
}
