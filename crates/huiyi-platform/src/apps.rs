//! 会议应用检测：从 NSWorkspace 的进程列表里认出常见的会议软件。
//!
//! 只读进程列表，不申请任何权限；用来在开会前提示「要不要开始记录」。

/// 常见会议应用的 bundle id 与显示名。
const MEETING_APPS: &[(&str, &str)] = &[
    ("us.zoom.xos", "Zoom"),
    ("com.tencent.meeting", "腾讯会议"),
    ("com.electron.lark", "飞书"),
    ("com.bytedance.larkoffice", "飞书"),
    ("com.alibaba.DingTalkMac", "钉钉"),
    ("com.microsoft.teams2", "Microsoft Teams"),
    ("com.microsoft.teams", "Microsoft Teams"),
    ("com.cisco.webexmeetingsapp", "Webex"),
    ("com.apple.FaceTime", "FaceTime"),
];

/// 正在运行的会议应用。
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingApp {
    pub bundle_id: String,
    pub name: String,
    /// 进程号；`mic_users` 用它查 CoreAudio 客户端。
    pub pid: i32,
}

#[cfg(target_os = "macos")]
pub fn running_meeting_apps() -> Vec<MeetingApp> {
    use objc2_app_kit::NSWorkspace;

    let workspace = NSWorkspace::sharedWorkspace();
    let mut found = Vec::new();
    for app in workspace.runningApplications().to_vec() {
        let Some(bundle) = app.bundleIdentifier() else {
            continue;
        };
        let bundle = bundle.to_string();
        let Some((_, fallback)) = MEETING_APPS.iter().find(|(id, _)| *id == bundle) else {
            continue;
        };
        let name = app
            .localizedName()
            .map(|value| value.to_string())
            .unwrap_or_else(|| fallback.to_string());
        found.push(MeetingApp {
            bundle_id: bundle,
            name,
            pid: app.processIdentifier(),
        });
    }
    found
}

#[cfg(not(target_os = "macos"))]
pub fn running_meeting_apps() -> Vec<MeetingApp> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 只验证能读到进程列表且字段完整；机器上没开会议软件时结果为空是正常的。
    #[test]
    fn lists_running_apps_without_panicking() {
        for app in running_meeting_apps() {
            assert!(!app.bundle_id.is_empty());
            assert!(!app.name.is_empty());
            assert!(app.pid > 0);
        }
    }
}
