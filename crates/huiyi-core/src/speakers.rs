//! 发言人标签：把同一路里的不同声音编号、命名，再按显示模式拼成界面上的名字。
//!
//! 只有说到两句“像样的话”的声音才会拿到编号，避免一声噪声就冒出一个发言人。
//! 参考实现：`huiyi/src/HuiYi.Core/Speakers.cs` 的 `SpeakerLabels`。

use crate::session::{Session, TranscriptLine};
use crate::settings::{MeetingMode, SpeakerDisplayMode};
use std::collections::HashMap;

/// 一个声音说到几句才会显示编号。
pub const SHOWN_AFTER: usize = 2;

/// 一行足够长，能用来判断是谁在说：三个词，或四个汉字。
pub fn substantive(text: &str) -> bool {
    let words = text
        .split_whitespace()
        .filter(|word| word.chars().any(char::is_alphabetic))
        .count();
    if words >= 3 {
        return true;
    }
    text.chars()
        .filter(|c| {
            matches!(*c, '\u{3040}'..='\u{30FF}' | '\u{4E00}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7AF}')
        })
        .count()
        >= 4
}

/// 声音编号 → 会议里的第几个发言人（从 1 开始，按出现顺序固定）。
pub fn voice_numbers(session: &Session) -> HashMap<i32, usize> {
    let mut count: HashMap<i32, usize> = HashMap::new();
    let mut first_seen: HashMap<i32, usize> = HashMap::new();
    let mut reached: HashMap<i32, usize> = HashMap::new();
    for (index, line) in session.lines.iter().enumerate() {
        if line.speaker != "them" {
            continue;
        }
        let Some(voice) = line.voice else {
            continue;
        };
        first_seen.entry(voice).or_insert(index);
        if !substantive(&line.src) {
            continue;
        }
        let seen = count.entry(voice).or_insert(0);
        *seen += 1;
        if *seen == SHOWN_AFTER {
            reached.insert(voice, index);
        }
    }
    // 用户起过名字的声音从第一句就显示，贴标签后立刻能看到。
    if let Some(names) = &session.voice_names {
        for (voice, index) in &first_seen {
            if reached.contains_key(voice) {
                continue;
            }
            if names
                .get(&voice.to_string())
                .map(|name| !name.trim().is_empty())
                .unwrap_or(false)
            {
                reached.insert(*voice, *index);
            }
        }
    }
    let mut ordered: Vec<(i32, usize)> = reached.into_iter().collect();
    ordered.sort_by_key(|(_, index)| *index);
    ordered
        .into_iter()
        .enumerate()
        .map(|(position, (voice, _))| (voice, position + 1))
        .collect()
}

/// 按显示模式拼出标签。
pub fn format(number: usize, name: Option<&str>, mode: SpeakerDisplayMode) -> String {
    let number_label = format!("发言人 {number}");
    let name = name.map(str::trim).unwrap_or("");
    match mode {
        SpeakerDisplayMode::NumberOnly => number_label,
        SpeakerDisplayMode::NameWithNumber => {
            if name.is_empty() {
                number_label
            } else {
                format!("{name}（{number_label}）")
            }
        }
        SpeakerDisplayMode::Name => {
            if name.is_empty() {
                number_label
            } else {
                name.to_string()
            }
        }
    }
}

/// 一场会议里所有声音的编号与名字。
pub struct SpeakerLabels {
    numbers: HashMap<i32, usize>,
    names: HashMap<usize, String>,
    mode: SpeakerDisplayMode,
    /// 线下多人会议：没有编号的声音也不该叫「对方」。
    room: bool,
}

impl SpeakerLabels {
    /// 这一行在界面上显示成谁。
    pub fn of(&self, line: &TranscriptLine) -> String {
        if line.speaker == "me" {
            return "我".into();
        }
        let unknown = if self.room { "发言人" } else { "对方" };
        let Some(voice) = line.voice else {
            return unknown.into();
        };
        let Some(number) = self.numbers.get(&voice) else {
            return unknown.into();
        };
        format(
            *number,
            self.names.get(number).map(String::as_str),
            self.mode,
        )
    }

    pub fn count(&self) -> usize {
        self.names
            .keys()
            .copied()
            .chain(self.numbers.values().copied())
            .max()
            .unwrap_or(0)
    }
}

/// 按会议自己的显示模式（没有就用设置里的默认值）准备标签。
pub fn labels(session: &Session, fallback: SpeakerDisplayMode) -> SpeakerLabels {
    let numbers = voice_numbers(session);
    let mut names: HashMap<usize, String> = HashMap::new();
    if let Some(user_names) = &session.voice_names {
        for (voice, number) in &numbers {
            if let Some(name) = user_names
                .get(&voice.to_string())
                .map(|name| name.trim())
                .filter(|name| !name.is_empty())
            {
                names.insert(*number, name.to_string());
            }
        }
    }
    if let Some(guesses) = &session.voice_guesses {
        let mut guessed: Vec<(usize, String, usize)> = numbers
            .iter()
            .filter(|(_, number)| !names.contains_key(number))
            .filter_map(|(voice, number)| {
                guesses
                    .get(&voice.to_string())
                    .filter(|guess| !guess.name.trim().is_empty())
                    .map(|guess| {
                        let lines = session
                            .lines
                            .iter()
                            .filter(|line| line.speaker == "them" && line.voice == Some(*voice))
                            .count();
                        (*number, guess.name.trim().to_string(), lines)
                    })
            })
            .collect();
        // 猜名不能重名：说得多的那个声音保留这个名字。
        guessed.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(&b.0)));
        for (number, name, _) in guessed {
            let taken = names
                .values()
                .any(|existing| existing.eq_ignore_ascii_case(&name));
            if !taken {
                names.insert(number, name);
            }
        }
    }
    SpeakerLabels {
        numbers,
        names,
        mode: session.speaker_display.unwrap_or(fallback),
        room: session.mode == Some(MeetingMode::Room),
    }
}

/// 改名界面用：会议里出现过的声音。
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceInfo {
    pub voice: i32,
    /// 会显示成第几个发言人；还不到阈值时为 None。
    pub number: Option<usize>,
    /// 用户起的名字。
    pub name: String,
    /// AI 猜的名字（用户没改名时显示）。
    pub guess: Option<String>,
    pub lines: usize,
}

pub fn voices(session: &Session) -> Vec<VoiceInfo> {
    let numbers = voice_numbers(session);
    let mut counts: HashMap<i32, usize> = HashMap::new();
    for line in &session.lines {
        if line.speaker == "them" {
            if let Some(voice) = line.voice {
                *counts.entry(voice).or_insert(0) += 1;
            }
        }
    }
    let mut list: Vec<VoiceInfo> = counts
        .into_iter()
        .map(|(voice, lines)| VoiceInfo {
            voice,
            number: numbers.get(&voice).copied(),
            name: session
                .voice_names
                .as_ref()
                .and_then(|names| names.get(&voice.to_string()).cloned())
                .unwrap_or_default(),
            guess: session
                .voice_guesses
                .as_ref()
                .and_then(|guesses| guesses.get(&voice.to_string()).cloned())
                .map(|guess| guess.name),
            lines,
        })
        .collect();
    list.sort_by_key(|info| (info.number.unwrap_or(usize::MAX), info.voice));
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{TranscriptLine, VoiceGuess};

    fn line(t: f64, speaker: &str, voice: Option<i32>, src: &str) -> TranscriptLine {
        TranscriptLine {
            id: format!("l{t}"),
            t,
            speaker: speaker.into(),
            voice,
            src: src.into(),
            ..TranscriptLine::default()
        }
    }

    fn session(lines: Vec<TranscriptLine>) -> Session {
        let mut session = Session::new("id", "会议", chrono::Utc::now());
        session.lines = lines;
        session
    }

    #[test]
    fn substantive_needs_three_words_or_four_cjk() {
        assert!(substantive("we should ship it"));
        assert!(substantive("下周就发布"));
        assert!(!substantive("好的"));
        assert!(!substantive("yes"));
    }

    #[test]
    fn voices_appear_after_two_substantive_lines() {
        let session = session(vec![
            line(0.0, "them", Some(0), "你好"),
            line(1.0, "them", Some(1), "我们先看第一项"),
            line(2.0, "them", Some(0), "好的没问题"),
            line(3.0, "them", Some(1), "这一项上周已经完成"),
            line(4.0, "them", Some(0), "这件事我来跟进"),
        ]);
        let numbers = voice_numbers(&session);
        assert_eq!(numbers.get(&1), Some(&1));
        assert_eq!(numbers.get(&0), Some(&2));
    }

    #[test]
    fn a_single_short_line_does_not_make_a_speaker() {
        let session = session(vec![
            line(0.0, "them", Some(1), "我们先看第一项"),
            line(1.0, "them", Some(1), "这一项上周已经完成"),
            line(2.0, "them", Some(0), "嗯"),
        ]);
        let numbers = voice_numbers(&session);
        assert_eq!(numbers.get(&1), Some(&1));
        assert_eq!(numbers.get(&0), None);
    }

    #[test]
    fn named_voice_shows_from_its_first_line() {
        let mut session = session(vec![
            line(0.0, "them", Some(3), "简短"),
            line(1.0, "them", Some(0), "我们先看第一项"),
            line(2.0, "them", Some(0), "这一项上周已经完成"),
        ]);
        session.voice_names = Some(HashMap::from([("3".to_string(), "小王".to_string())]));
        let numbers = voice_numbers(&session);
        assert_eq!(numbers.get(&3), Some(&1));
        assert_eq!(numbers.get(&0), Some(&2));
    }

    #[test]
    fn numbered_voice_letter_for_room_meetings() {
        let mut session = session(vec![
            line(0.0, "them", Some(0), "我们先看第一项"),
            line(1.0, "them", None, "嗯"),
        ]);
        session.mode = Some(MeetingMode::Room);
        let labels = labels(&session, SpeakerDisplayMode::Name);
        // 还没凑够两句的声音不编号，但线下会议里是「发言人」而不是「对方」。
        assert_eq!(labels.of(&session.lines[1]), "发言人");
    }

    #[test]
    fn labels_follow_display_mode() {
        let mut session = session(vec![
            line(0.0, "me", None, "我来主持"),
            line(1.0, "them", Some(0), "我们先看第一项"),
            line(2.0, "them", Some(0), "这一项上周已经完成"),
        ]);
        session.voice_names = Some(HashMap::from([("0".to_string(), "何同学".to_string())]));

        let by_name = labels(&session, SpeakerDisplayMode::Name);
        assert_eq!(by_name.of(&session.lines[0]), "我");
        assert_eq!(by_name.of(&session.lines[1]), "何同学");

        let with_number = labels(&session, SpeakerDisplayMode::NameWithNumber);
        assert_eq!(with_number.of(&session.lines[1]), "何同学（发言人 1）");

        let number_only = labels(&session, SpeakerDisplayMode::NumberOnly);
        assert_eq!(number_only.of(&session.lines[1]), "发言人 1");
        assert_eq!(number_only.count(), 1);
    }

    #[test]
    fn ai_guesses_never_name_two_voices_alike() {
        let mut session = session(vec![
            line(0.0, "them", Some(0), "我先说两句"),
            line(1.0, "them", Some(0), "这一项上周已经完成"),
            line(2.0, "them", Some(1), "我也说两句"),
            line(3.0, "them", Some(1), "这一项今天会完成"),
        ]);
        session.voice_guesses = Some(HashMap::from([
            (
                "0".to_string(),
                VoiceGuess {
                    name: "小王".into(),
                    evidence: "自称小王".into(),
                },
            ),
            (
                "1".to_string(),
                VoiceGuess {
                    name: "小王".into(),
                    evidence: "被叫小王".into(),
                },
            ),
        ]));
        let labels = labels(&session, SpeakerDisplayMode::Name);
        // 两个声音说的一样多，编号小的保留名字，另一个退回编号。
        assert_eq!(labels.of(&session.lines[0]), "小王");
        assert_eq!(labels.of(&session.lines[2]), "发言人 2");
    }

    #[test]
    fn voice_list_orders_by_number() {
        let session = session(vec![
            line(0.0, "them", Some(1), "我先说两句"),
            line(1.0, "them", Some(1), "这一项上周已经完成"),
            line(2.0, "them", Some(0), "我也说两句"),
            line(3.0, "them", Some(0), "这一项今天会完成"),
        ]);
        let list = voices(&session);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].voice, 1);
        assert_eq!(list[0].number, Some(1));
        assert_eq!(list[0].lines, 2);
    }
}
