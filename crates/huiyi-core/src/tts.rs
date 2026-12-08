//! 文本转语音：用 macOS 自带 `say` 合成，再用 `afconvert` 转成 16 kHz 单声道 PCM。
//!
//! 这里只做到「合成 PCM / 朗读一段」；把 PCM 灌进虚拟麦克风留给后续的麦克风路由。
//! 其它平台运行时会在 `say` 缺失时返回错误，但本层不依赖任何原生框架，编译不受影响。

use crate::interpret::Speaker;
use crate::record::read_wav;
use std::process::Command;

/// 统一输出的采样率，和识别、录音一致。
pub const SAMPLE_RATE: u32 = 16_000;

/// 系统里的一个朗读声音。
#[derive(Clone, Debug, serde::Serialize)]
pub struct Voice {
    pub name: String,
    pub lang: String,
}

/// 列出系统可用声音。`say -v ?` 每行形如 `Tingting  zh_CN  # 你好`。
pub fn voices() -> Vec<Voice> {
    let Ok(output) = Command::new("say").arg("-v").arg("?").output() else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut list = Vec::new();
    for line in text.lines() {
        let Some((left, _)) = line.split_once('#') else {
            continue;
        };
        let mut parts: Vec<&str> = left.split_whitespace().collect();
        if parts.len() < 2 {
            continue;
        }
        let lang = parts.pop().unwrap_or_default().to_string();
        if !lang.contains('_') {
            continue;
        }
        let name = parts.join(" ");
        if name.is_empty() {
            continue;
        }
        list.push(Voice { name, lang });
    }
    list
}

/// 按目标语言挑声音：先精确匹配（`zh-CN` ↔ `zh_CN`），再退到同语种前缀。
pub fn pick_voice<'a>(voices: &'a [Voice], lang: &str) -> Option<&'a Voice> {
    let wanted = lang.trim().replace('-', "_").to_ascii_lowercase();
    if wanted.is_empty() {
        return None;
    }
    if let Some(found) = voices
        .iter()
        .find(|voice| voice.lang.to_ascii_lowercase() == wanted)
    {
        return Some(found);
    }
    let prefix = wanted.split('_').next().unwrap_or("");
    voices
        .iter()
        .find(|voice| voice.lang.to_ascii_lowercase().starts_with(prefix))
}

/// 合成一段 16 kHz 单声道 PCM；`voice` 为空时用系统默认声音。
pub fn synth_to_pcm(text: &str, voice: Option<&str>) -> Result<(Vec<f32>, u32), String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("没有要朗读的文字".into());
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_nanos())
        .unwrap_or(0);
    let base = std::env::temp_dir().join(format!("huiyi-tts-{}-{stamp}", std::process::id()));
    let aiff = base.with_extension("aiff");
    let wav = base.with_extension("wav");

    let mut cmd = Command::new("say");
    cmd.arg("-o").arg(&aiff);
    if let Some(voice) = voice.map(str::trim).filter(|value| !value.is_empty()) {
        cmd.arg("-v").arg(voice);
    }
    cmd.arg(text);
    let output = cmd
        .output()
        .map_err(|error| format!("无法启动 say：{error}"))?;
    if !output.status.success() {
        let _ = std::fs::remove_file(&aiff);
        let message = String::from_utf8_lossy(&output.stderr);
        return Err(format!("合成失败：{}", message.trim()));
    }

    let convert = Command::new("afconvert")
        .args(["-f", "WAVE", "-d", "LEI16@16000", "-c", "1"])
        .arg(&aiff)
        .arg(&wav)
        .output()
        .map_err(|error| format!("无法启动 afconvert：{error}"))?;
    let _ = std::fs::remove_file(&aiff);
    if !convert.status.success() {
        let _ = std::fs::remove_file(&wav);
        let message = String::from_utf8_lossy(&convert.stderr);
        return Err(format!("转码失败：{}", message.trim()));
    }

    let result = read_wav(&wav).map_err(|error| error.to_string());
    let _ = std::fs::remove_file(&wav);
    result
}

/// 用 `say` 直接朗读；不需要把 PCM 灌进别的设备时用。
pub struct SaySpeaker {
    pub voice: Option<String>,
}

impl Speaker for SaySpeaker {
    fn speak(&self, text: &str) -> Result<(), String> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(());
        }
        let mut cmd = Command::new("say");
        if let Some(voice) = self.voice.as_deref().filter(|value| !value.is_empty()) {
            cmd.arg("-v").arg(voice);
        }
        cmd.arg(text);
        let status = cmd
            .status()
            .map_err(|error| format!("无法启动 say：{error}"))?;
        if !status.success() {
            return Err("朗读失败".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<Voice> {
        vec![
            Voice {
                name: "Tingting".into(),
                lang: "zh_CN".into(),
            },
            Voice {
                name: "Samantha".into(),
                lang: "en_US".into(),
            },
        ]
    }

    #[test]
    fn picks_exact_language_then_prefix() {
        let voices = sample();
        assert_eq!(pick_voice(&voices, "zh-CN").unwrap().name, "Tingting");
        assert_eq!(pick_voice(&voices, "en").unwrap().name, "Samantha");
        assert!(pick_voice(&voices, "fr-FR").is_none());
    }
}
