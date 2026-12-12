//! 平台服务：macOS Keychain、麦克风与系统声音采集；两路都输出 16 kHz 单声道帧。

pub mod apps;
pub mod floating;
pub mod keychain;
#[cfg(target_os = "macos")]
pub mod hotkey;
pub mod locale;
pub mod login_item;
pub mod mic;
pub mod mic_users;
pub mod notify;
pub mod permissions;
pub mod player;
pub mod routing;
pub mod snip;
pub mod system_audio;

pub use apps::{running_meeting_apps, MeetingApp};
pub use floating::{FloatingOptions, configure as configure_floating};
pub use keychain::KeychainStore;
pub use locale::system_language;
pub use mic::{MicEvent, MicMonitor};
pub use mic_users::{MicUsage, MicUser, mic_usage};
pub use permissions::{HotkeyPermissions, MediaPermissions,
                      guidance as permission_guidance, hotkey_permissions, media_guidance,
                      media_permissions, open_privacy_pane, request_screen_recording};
pub use player::Player;
pub use routing::{Devices, VirtualMicInfo};
pub use system_audio::{SystemAudioEvent, SystemAudioMonitor};

pub const PLATFORM_NAME: &str = if cfg!(target_os = "macos") {
    "macOS"
} else if cfg!(target_os = "windows") {
    "Windows"
} else {
    "Linux"
};
