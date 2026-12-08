//! 平台服务。当前实现 macOS Keychain 与麦克风电平；系统音频采集在下一阶段接入 ScreenCaptureKit。

pub mod keychain;
pub mod mic;
pub mod system_audio;

pub use keychain::KeychainStore;
pub use mic::{MicEvent, MicMonitor};
pub use system_audio::{SystemAudioEvent, SystemAudioMonitor};

pub const PLATFORM_NAME: &str = if cfg!(target_os = "macos") {
    "macOS"
} else if cfg!(target_os = "windows") {
    "Windows"
} else {
    "Linux"
};
