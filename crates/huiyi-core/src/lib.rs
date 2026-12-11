//! 会译的领域层：不依赖界面，macOS / Windows / Linux 都能编译与测试。

pub mod ai;
pub mod asr;
pub mod audio;
pub mod codec;
pub mod diarize;
pub mod error;
pub mod export;
pub mod glossary;
pub mod import;
pub mod interpret;
pub mod keys;
pub mod listen;
pub mod log;
pub mod meeting;
pub mod models;
pub mod notes;
pub mod pairing;
pub mod paths;
pub mod providers;
pub mod record;
pub mod rediarize;
pub mod routing;
pub mod session;
pub mod settings;
pub mod speakers;
pub mod sync;
pub mod templates;
pub mod todos;
pub mod translate;
pub mod tts;
pub mod updates;
pub mod vad;
pub mod voice_clone;

pub const APP_NAME: &str = "会译";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
