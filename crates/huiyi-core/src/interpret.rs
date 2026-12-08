//! 同声传译：决定读什么、什么时候读。
//!
//! 硬规则：只朗读成功翻译出来的文本，绝不把原文读进会议。
//! 参考实现：`huiyi/src/HuiYi.Core/SpeakEngine.cs`。

/// 真正要读出来的文字：没有译文、译文为空、译文和原文一样，都不读。
pub fn spoken_text(source: &str, translation: Option<&str>) -> Option<String> {
    let text = translation?.trim();
    if text.is_empty() {
        return None;
    }
    if text == source.trim() {
        return None;
    }
    Some(text.to_string())
}

/// 朗读一段文字；由平台层实现（macOS 用 `say`，后续可换成 PCM + 虚拟麦克风）。
pub trait Speaker {
    fn speak(&self, text: &str) -> Result<(), String>;
}

/// 一次同传尝试：只有译文可用时才调用 `speaker`，返回是否真的读了。
pub fn speak_translation(
    source: &str,
    translation: Option<&str>,
    speaker: &dyn Speaker,
) -> Result<bool, String> {
    match spoken_text(source, translation) {
        Some(text) => {
            speaker.speak(&text)?;
            Ok(true)
        }
        None => Ok(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Recorder {
        spoken: Mutex<Vec<String>>,
    }

    impl Speaker for Recorder {
        fn speak(&self, text: &str) -> Result<(), String> {
            self.spoken.lock().unwrap().push(text.to_string());
            Ok(())
        }
    }

    #[test]
    fn speaks_only_real_translations() {
        assert_eq!(
            spoken_text("你好", Some(" Hello ")),
            Some("Hello".to_string())
        );
        assert_eq!(spoken_text("你好", None), None);
        assert_eq!(spoken_text("你好", Some("   ")), None);
        assert_eq!(spoken_text("你好", Some("你好")), None);
    }

    #[test]
    fn speak_translation_calls_speaker_once() {
        let recorder = Recorder::default();
        assert!(speak_translation("今天开会", Some("Meeting today"), &recorder).unwrap());
        assert_eq!(recorder.spoken.lock().unwrap().as_slice(), ["Meeting today"]);
    }

    #[test]
    fn untranslated_text_is_not_spoken() {
        let recorder = Recorder::default();
        assert!(!speak_translation("今天开会", None, &recorder).unwrap());
        assert!(!speak_translation("今天开会", Some("今天开会"), &recorder).unwrap());
        assert!(recorder.spoken.lock().unwrap().is_empty());
    }
}
