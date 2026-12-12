//! 系统首选语言。设置里的「跟随系统」靠它决定字幕译成哪门语言，
//! 不再把中文写死；识别不出来时给出保守的默认值。

/// 会译使用的语言码，例如 `zh-CN`、`zh-TW`、`en`、`ja`。
pub fn system_language() -> String {
    normalize(&raw_language()).unwrap_or_else(|| "zh-CN".into())
}

#[cfg(target_os = "macos")]
fn raw_language() -> String {
    use objc2_foundation::NSLocale;
    NSLocale::currentLocale().languageIdentifier().to_string()
}

#[cfg(not(target_os = "macos"))]
fn raw_language() -> String {
    // Windows 与 Linux 上先读环境变量；读不到时按简体中文处理。
    std::env::var("LANG").unwrap_or_default()
}

/// `zh-Hans-CN` → `zh-CN`，`en_US` → `en`；认不出的返回 None。
fn normalize(raw: &str) -> Option<String> {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }
    if lower.starts_with("zh") {
        let traditional = ["hant", "tw", "hk", "mo"]
            .iter()
            .any(|tag| lower.contains(tag));
        return Some(if traditional { "zh-TW" } else { "zh-CN" }.into());
    }
    if lower.starts_with("yue") {
        return Some("yue".into());
    }
    let base = lower.split(['-', '_']).next().unwrap_or("");
    (base.len() == 2 && base.chars().all(|c| c.is_ascii_alphabetic())).then(|| base.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_identifiers_are_normalized() {
        assert_eq!(normalize("zh-Hans-CN").as_deref(), Some("zh-CN"));
        assert_eq!(normalize("zh-Hant-HK").as_deref(), Some("zh-TW"));
        assert_eq!(normalize("zh_TW").as_deref(), Some("zh-TW"));
        assert_eq!(normalize("en_US").as_deref(), Some("en"));
        assert_eq!(normalize("ja-JP").as_deref(), Some("ja"));
        assert_eq!(normalize("yue-HK").as_deref(), Some("yue"));
        assert_eq!(normalize("C"), None);
        assert_eq!(normalize("").as_deref(), None);
        assert!(!system_language().is_empty());
    }
}
