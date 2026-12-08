//! AI 会议纪要：按模板写摘要、议题、结论、待办与术语。
//!
//! 提示词约定参考 `huiyi/src/HuiYi.Core/Notes.cs`、`NoteTemplates.cs`；模型偶尔会多写
//! 解释或 JSON 结尾带逗号，这里做宽松解析，解析失败就保留原文。

use crate::ai;
use crate::error::{CoreError, Result};
use crate::session::{MeetingNotes, TranscriptLine};
use crate::settings::AiProvider;
use chrono::Utc;
use regex::Regex;
use std::time::Duration;

/// 一个纪要模板；模板中心后续再加自定义模板。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoteTemplate {
    pub id: &'static str,
    pub name: &'static str,
    /// 写进提示词的关注点。
    pub focus: &'static str,
}

pub const TEMPLATES: [NoteTemplate; 7] = [
    NoteTemplate {
        id: "general",
        name: "通用会议",
        focus: "摘要、按时间排列的议题、结论、待办、专有名词。",
    },
    NoteTemplate {
        id: "weekly",
        name: "项目周会",
        focus: "按项目/议题总结进展、风险与阻塞、下周计划，待办要带负责人和时间。",
    },
    NoteTemplate {
        id: "standup",
        name: "每日站会",
        focus: "每人昨天做了什么、今天做什么、遇到什么阻塞。",
    },
    NoteTemplate {
        id: "review",
        name: "需求/方案评审",
        focus: "评审对象、关键结论、未达成一致的问题、需要补充的材料与待办。",
    },
    NoteTemplate {
        id: "customer",
        name: "客户拜访",
        focus: "客户需求与痛点、我方承诺、商务信息、后续跟进事项。",
    },
    NoteTemplate {
        id: "interview",
        name: "面试",
        focus: "候选人的经历与亮点、回答质量、风险点、是否进入下一轮。",
    },
    NoteTemplate {
        id: "retro",
        name: "复盘",
        focus: "做得好、做得不好、根因、改进措施与负责人。",
    },
];

pub fn template_by_id(id: &str) -> NoteTemplate {
    TEMPLATES
        .iter()
        .find(|template| template.id == id)
        .copied()
        .unwrap_or(TEMPLATES[0])
}

/// 生成纪要需要的 AI 配置。
#[derive(Clone, Debug)]
pub struct NotesConfig {
    pub provider: AiProvider,
    pub key: Option<String>,
}

impl NotesConfig {
    pub fn usable(&self) -> bool {
        ai::usable(&self.provider, self.key.as_deref())
    }
}

const SYSTEM_PROMPT: &str = "\
你是会议纪要助手。根据逐字稿写一份结构化会议纪要。\n\
只输出 JSON 对象，不要解释，不要 Markdown 代码块。JSON 结构：\n\
{\"title\":\"会议名称\",\"summary\":\"两三句话的摘要\",\"topics\":[{\"start\":秒数,\"title\":\"议题\",\"summary\":\"这一议题的结论\",\"points\":[\"要点\"]}],\"conclusions\":[{\"text\":\"结论\",\"t\":秒数}],\"todos\":[{\"text\":\"待办\",\"owner\":\"负责人\",\"due\":\"截止时间\",\"t\":秒数}],\"terms\":[{\"name\":\"专有名词\",\"note\":\"说明\",\"heard\":[\"可能被听成的写法\"]}]}\n\
秒数是这一条在会议里出现的时间（逐字稿每行开头的 mm:ss 换算成秒）。没有的信息用空字符串或空数组，不要编造。";

/// 把逐字稿压成提示词；超长会议先截断，分块合并留到后续。
fn transcript_text(lines: &[TranscriptLine], limit: usize) -> String {
    let mut out = String::new();
    for line in lines {
        let minutes = (line.t / 60.0).floor() as u32;
        let seconds = (line.t % 60.0).floor() as u32;
        let speaker = if line.speaker == "me" {
            "我"
        } else {
            "对方"
        };
        let row = format!(
            "[{:02}:{:02}] {}: {}\n",
            minutes, seconds, speaker, line.src
        );
        if out.len() + row.len() > limit {
            out.push_str("……（逐字稿过长，后面部分未包含）\n");
            break;
        }
        out.push_str(&row);
    }
    out
}

/// 用 AI 生成纪要；调用方在后台线程里执行，避免阻塞界面。
pub fn generate(
    config: &NotesConfig,
    lines: &[TranscriptLine],
    template_id: &str,
    language: &str,
) -> Result<MeetingNotes> {
    if !config.usable() {
        return Err(CoreError::Message("AI 服务未配置，无法生成纪要".into()));
    }
    if lines.is_empty() {
        return Err(CoreError::Message("还没有逐字稿".into()));
    }
    let template = template_by_id(template_id);
    let user = format!(
        "模板：{}\n关注：{}\n纪要语言：{}\n\n逐字稿：\n{}",
        template.name,
        template.focus,
        language,
        transcript_text(lines, 24_000)
    );
    let raw = ai::chat(
        &config.provider,
        config.key.as_deref(),
        SYSTEM_PROMPT,
        &user,
        Duration::from_secs(120),
    )
    .map_err(CoreError::Message)?;
    let mut notes =
        parse(&raw).ok_or_else(|| CoreError::Message("AI 返回的纪要不是有效 JSON".into()))?;
    notes.template_id = Some(template_id.to_string());
    notes.updated_at = Some(Utc::now());
    notes.covered = lines.len() as i32;
    notes.r#final = true;
    Ok(notes)
}

/// 宽松解析：从第一对花括号开始，允许结尾多余逗号。
pub fn parse(raw: &str) -> Option<MeetingNotes> {
    let start = raw.find('{')?;
    let end = raw.rfind('}')?;
    if end <= start {
        return None;
    }
    let body = &raw[start..=end];
    if let Ok(notes) = serde_json::from_str::<MeetingNotes>(body) {
        return Some(notes);
    }
    // 模型偶尔在数组/对象最后一项后多写逗号。
    let trailing = Regex::new(r",(\s*[}\]])").ok()?;
    let cleaned = trailing.replace_all(body, "$1");
    serde_json::from_str::<MeetingNotes>(&cleaned).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_fall_back_to_general() {
        assert_eq!(template_by_id("weekly").id, "weekly");
        assert_eq!(template_by_id("unknown").id, "general");
    }

    #[test]
    fn parses_fenced_json_with_trailing_comma() {
        let raw = r#"
好的，这是纪要：
```json
{
  "title": "发布计划",
  "summary": "确认灰度时间。",
  "topics": [{"start": 12, "title": "灰度", "summary": "周三前完成", "points": ["周四全量"],},],
  "conclusions": [],
  "todos": [{"text": "补回滚方案", "owner": "发言人 1", "t": 18.5}],
  "terms": [],
}
```
"#;
        let notes = parse(raw).expect("应当解析成功");
        assert_eq!(notes.title.as_deref(), Some("发布计划"));
        assert_eq!(notes.topics.len(), 1);
        assert_eq!(notes.todos[0].owner.as_deref(), Some("发言人 1"));
    }

    #[test]
    fn transcript_text_formats_times_and_speakers() {
        let lines = vec![
            TranscriptLine {
                t: 65.0,
                speaker: "them".into(),
                src: "hello".into(),
                ..TranscriptLine::default()
            },
            TranscriptLine {
                t: 70.0,
                speaker: "me".into(),
                src: "收到".into(),
                ..TranscriptLine::default()
            },
        ];
        let text = transcript_text(&lines, 10_000);
        assert!(text.contains("[01:05] 对方: hello"));
        assert!(text.contains("[01:10] 我: 收到"));
    }
}
