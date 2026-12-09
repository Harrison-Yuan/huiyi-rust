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

/// 一段语音的转写与翻译结果。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Interpretation {
    pub source: String,
    pub translation: Option<String>,
    pub spoke: bool,
}

/// 把一段音频跑完「识别 → 翻译 → 朗读」。
///
/// `muted` 为真（正在朗读、要防自回声）或没识别到内容时返回 `None`；
/// 译文不可用时不朗读，但会把原文和识别结果带回来。
pub fn interpret_segment(
    samples: &[f32],
    muted: bool,
    transcribe: impl FnOnce(&[f32]) -> Option<String>,
    translate: impl FnOnce(&str) -> Option<String>,
    speaker: &dyn Speaker,
) -> Result<Option<Interpretation>, String> {
    if muted || samples.is_empty() {
        return Ok(None);
    }
    let source = match transcribe(samples) {
        Some(text) if !text.trim().is_empty() => text.trim().to_string(),
        _ => return Ok(None),
    };
    let translation = translate(&source)
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty());
    let spoke = speak_translation(&source, translation.as_deref(), speaker)?;
    Ok(Some(Interpretation {
        source,
        translation,
        spoke,
    }))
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

    #[test]
    fn interpret_segment_runs_the_whole_chain() {
        let recorder = Recorder::default();
        let outcome = interpret_segment(
            &[0.1, 0.2],
            false,
            |_| Some(" 你好 ".into()),
            |_| Some("Hello".into()),
            &recorder,
        )
        .unwrap()
        .expect("应该返回结果");
        assert_eq!(outcome.source, "你好");
        assert_eq!(outcome.translation.as_deref(), Some("Hello"));
        assert!(outcome.spoke);
        assert_eq!(recorder.spoken.lock().unwrap().as_slice(), ["Hello"]);
    }

    #[test]
    fn interpret_segment_skips_when_muted_or_untranslated() {
        let recorder = Recorder::default();
        assert!(interpret_segment(&[0.1], true, |_| Some("你好".into()), |_| None, &recorder)
            .unwrap()
            .is_none());
        let outcome = interpret_segment(&[0.1], false, |_| Some("你好".into()), |_| None, &recorder)
            .unwrap()
            .expect("识别到内容应返回结果");
        assert!(outcome.translation.is_none());
        assert!(!outcome.spoke);
        assert!(recorder.spoken.lock().unwrap().is_empty());
    }
}
