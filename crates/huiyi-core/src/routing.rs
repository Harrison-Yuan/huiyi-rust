//! 虚拟麦克风识别：判断系统里有没有能把译文灌进会议软件的虚拟声卡。
//!
//! 常见的是 BlackHole；也顺带认 Loopback、Soundflower。
//! 只做名字匹配，真实设备枚举交给平台层（cpal）。

/// 认得出来的虚拟声卡名字片段（大小写不敏感）。
pub const VIRTUAL_MIC_HINTS: &[&str] = &["blackhole", "loopback", "soundflower"];

/// 从输入设备名里挑出虚拟麦克风；没有就返回 None。
pub fn find_virtual_mic<'a>(names: &'a [String]) -> Option<&'a String> {
    for hint in VIRTUAL_MIC_HINTS {
        if let Some(found) = names
            .iter()
            .find(|name| name.to_ascii_lowercase().contains(hint))
        {
            return Some(found);
        }
    }
    None
}

/// 给出没装虚拟麦克风时的提示。
pub fn missing_virtual_mic_hint() -> &'static str {
    "没有找到虚拟麦克风（BlackHole）。安装 BlackHole 2ch 后，会议软件才能听到同传译文。"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn detects_blackhole_case_insensitively() {
        let devices = names(&["MacBook Pro 麦克风", "BlackHole 2ch", "外接麦克风"]);
        assert_eq!(
            find_virtual_mic(&devices).map(String::as_str),
            Some("BlackHole 2ch")
        );
    }

    #[test]
    fn detects_other_virtual_devices() {
        assert_eq!(
            find_virtual_mic(&names(&["Loopback Audio"])).map(String::as_str),
            Some("Loopback Audio")
        );
        assert_eq!(
            find_virtual_mic(&names(&["Soundflower (2ch)"])).map(String::as_str),
            Some("Soundflower (2ch)")
        );
    }

    #[test]
    fn returns_none_without_virtual_device() {
        assert!(find_virtual_mic(&names(&["MacBook Pro 麦克风"])).is_none());
        assert!(find_virtual_mic(&[]).is_none());
    }
}
