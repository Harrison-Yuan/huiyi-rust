//! AI 会议纪要：按模板写摘要、议题、分区、结论、待办与术语。
//!
//! 提示词约定参考 `huiyi/src/HuiYi.Core/Notes.cs`；模型偶尔会多写解释或 JSON 结尾带逗号，
//! 这里做宽松解析，解析失败就保留原文。

use crate::ai;
use crate::error::{CoreError, Result};
use crate::session::{MeetingNotes, NoteSection, TranscriptLine};
use crate::settings::AiProvider;
use crate::templates::{NoteTemplate, TemplateStore};
use chrono::Utc;
use regex::Regex;
use std::time::Duration;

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
{\"title\":\"会议名称\",\"summary\":\"两三句话的摘要\",\"topics\":[{\"start\":秒数,\"title\":\"议题\",\"summary\":\"这一议题的结论\",\"points\":[\"要点\"]}],\"sections\":[{\"key\":\"模板里的 key\",\"items\":[{\"text\":\"一条内容\",\"owner\":\"负责人\",\"due\":\"截止时间\",\"t\":秒数}]}],\"conclusions\":[{\"text\":\"结论\",\"t\":秒数}],\"todos\":[{\"text\":\"待办\",\"owner\":\"负责人\",\"due\":\"截止时间\",\"t\":秒数}],\"terms\":[{\"name\":\"专有名词\",\"note\":\"说明\",\"heard\":[\"可能被听成的写法\"]}]}\n\
规则：\n\
- 模板列出的每个 key 都要出现在 sections 里；没有内容就写空数组。\n\
- conclusions、todos 直接写在顶层，不要放进 sections。\n\
- 没有启用议题或术语时不要输出对应字段。\n\
- 秒数是这一条在会议里出现的时间；不确定可以省略。\n\
- 没有的信息留空，不要编造。";

/// 一次请求最多带多少逐字稿字符；更长的会议分块生成再合并。
const TRANSCRIPT_LIMIT: usize = 24_000;
/// 单次请求的时限。纪要回复可能很长，留足时间。
const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);

/// 把逐字稿压成提示词；正常情况下 split_lines 已保证不超限，这里只做兜底截断。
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

/// 按提示词预算把逐字稿切成若干块，块边界落在整句上。
fn split_lines(lines: &[TranscriptLine], limit: usize) -> Vec<&[TranscriptLine]> {
    let mut chunks = Vec::new();
    let mut start = 0;
    let mut used = 0;
    for (index, line) in lines.iter().enumerate() {
        // 每行还要带时间、说话人和分隔符，按 32 字符估算。
        let size = line.src.len() + 32;
        if index > start && used + size > limit {
            chunks.push(&lines[start..index]);
            start = index;
            used = 0;
        }
        used += size;
    }
    if start < lines.len() {
        chunks.push(&lines[start..]);
    }
    chunks
}

fn notes_are_empty(notes: &MeetingNotes) -> bool {
    notes.summary.trim().is_empty()
        && notes.topics.is_empty()
        && notes.conclusions.is_empty()
        && notes.todos.is_empty()
        && notes.terms.is_empty()
        && notes
            .sections
            .as_ref()
            .map_or(true, |sections| sections.is_empty())
}

fn user_prompt(
    template: &NoteTemplate,
    language: &str,
    base: Option<&MeetingNotes>,
    lines: &[TranscriptLine],
    ended: bool,
) -> String {
    let mut out = String::new();
    out.push_str(if ended {
        "会议已结束，请根据逐字稿整理完整纪要。\n"
    } else {
        "会议还在进行，请在新逐字稿的基础上更新已有纪要。\n"
    });
    out.push_str(&format!("模板：{}\n", template.name));
    if !template.description.is_empty() {
        out.push_str(&format!("用途：{}\n", template.description));
    }
    out.push_str(&format!("写纪要的关注点：{}\n", template.focus));
    out.push_str(&format!("纪要语言：{language}\n"));
    out.push_str("分区：\n");
    for section in &template.sections {
        let mut notes = vec![section.style.clone()];
        if section.owner {
            notes.push("每条带负责人".into());
        }
        if section.due {
            notes.push("每条带截止时间".into());
        }
        out.push_str(&format!(
            "- {}（{}；{}）：{}\n",
            section.key,
            section.title,
            notes.join("，"),
            section.instruction
        ));
    }
    if !template.topics {
        out.push_str("- 不要输出 topics。\n");
    }
    if !template.terms {
        out.push_str("- 不要输出 terms。\n");
    }
    if let Some(base) = base {
        out.push_str("\n当前纪要（JSON）：\n");
        out.push_str(&serde_json::to_string(base).unwrap_or_default());
        out.push_str("\n请在此基础上补充、修正，输出更新后的完整 JSON。\n");
    }
    out.push_str(if ended {
        "\n逐字稿：\n"
    } else {
        "\n新的逐字稿：\n"
    });
    out.push_str(&transcript_text(lines, TRANSCRIPT_LIMIT));
    out
}

/// 用 AI 生成纪要；调用方在后台线程里执行，避免阻塞界面。
pub fn generate(
    config: &NotesConfig,
    lines: &[TranscriptLine],
    template_id: &str,
    language: &str,
) -> Result<MeetingNotes> {
    let store = TemplateStore::open(crate::paths::paths().roaming.join("templates.json"));
    let template = store.find(template_id);
    generate_with(config, lines, &template, language)
}

/// 用指定模板生成纪要。超长会议按提示词预算分块，后一块在前一块的纪要上继续合并。
pub fn generate_with(
    config: &NotesConfig,
    lines: &[TranscriptLine],
    template: &NoteTemplate,
    language: &str,
) -> Result<MeetingNotes> {
    if !config.usable() {
        return Err(CoreError::Message("AI 服务未配置，无法生成纪要".into()));
    }
    if lines.is_empty() {
        return Err(CoreError::Message("还没有逐字稿".into()));
    }
    let chunks = split_lines(lines, TRANSCRIPT_LIMIT);
    let mut base: Option<MeetingNotes> = None;
    for chunk in &chunks {
        let raw = ai::chat(
            &config.provider,
            config.key.as_deref(),
            SYSTEM_PROMPT,
            &user_prompt(template, language, base.as_ref(), chunk, true),
            REQUEST_TIMEOUT,
            ai::Priority::Notes,
        )
        .map_err(CoreError::Message)?;
        let notes =
            parse(&raw).ok_or_else(|| CoreError::Message("AI 返回的纪要不是有效 JSON".into()))?;
        base = Some(normalize(notes, template));
    }
    let mut notes = base.expect("lines is not empty");
    notes.template_id = Some(template.id.clone());
    notes.updated_at = Some(Utc::now());
    notes.covered = lines.len() as i32;
    notes.r#final = true;
    Ok(notes)
}

/// 会中增量更新：把 `lines[from..]` 并入已有纪要，返回更新后的完整纪要。
///
/// 调用方在后台线程里执行；失败时保留上一版纪要，不覆盖。
pub fn update_live(
    config: &NotesConfig,
    lines: &[TranscriptLine],
    from: usize,
    previous: Option<&MeetingNotes>,
    template_id: &str,
    language: &str,
) -> Result<MeetingNotes> {
    if !config.usable() {
        return Err(CoreError::Message("AI 服务未配置，无法更新纪要".into()));
    }
    if lines.len() <= from {
        return Err(CoreError::Message("还没有新的逐字稿".into()));
    }
    let store = TemplateStore::open(crate::paths::paths().roaming.join("templates.json"));
    let template = store.find(template_id);
    let mut base = previous.cloned().filter(|notes| !notes_are_empty(notes));
    // 换了模板就重头来：旧纪要的分区和当前模板对不上。
    if base
        .as_ref()
        .and_then(|notes| notes.template_id.as_deref())
        .is_some_and(|id| id != template.id)
    {
        base = None;
    }
    let segments = split_lines(&lines[from..], TRANSCRIPT_LIMIT);
    for segment in &segments {
        let raw = ai::chat(
            &config.provider,
            config.key.as_deref(),
            SYSTEM_PROMPT,
            &user_prompt(&template, language, base.as_ref(), segment, false),
            REQUEST_TIMEOUT,
            ai::Priority::Notes,
        )
        .map_err(CoreError::Message)?;
        let notes =
            parse(&raw).ok_or_else(|| CoreError::Message("AI 返回的纪要不是有效 JSON".into()))?;
        base = Some(normalize(notes, &template));
    }
    let mut notes = base.expect("lines[from..] is not empty");
    notes.template_id = Some(template.id.clone());
    notes.updated_at = Some(Utc::now());
    notes.covered = lines.len() as i32;
    notes.r#final = false;
    Ok(notes)
}

/// 按模板收拾 AI 的输出：分区顺序、标题、样式以模板为准，多余分区丢掉。
pub fn normalize(mut notes: MeetingNotes, template: &NoteTemplate) -> MeetingNotes {
    if !template.topics {
        notes.topics.clear();
    }
    if !template.terms {
        notes.terms.clear();
    }
    let parsed = notes.sections.take().unwrap_or_default();
    let mut sections: Vec<NoteSection> = Vec::new();
    for definition in &template.sections {
        if definition.key == "conclusions" || definition.key == "todos" {
            continue;
        }
        let items = parsed
            .iter()
            .find(|section| section.key == definition.key)
            .map(|section| section.items.clone())
            .unwrap_or_default();
        if items.is_empty() {
            continue;
        }
        sections.push(NoteSection {
            key: definition.key.clone(),
            title: definition.title.clone(),
            style: if definition.style.is_empty() {
                "dot".into()
            } else {
                definition.style.clone()
            },
            items,
        });
    }
    notes.sections = if sections.is_empty() {
        None
    } else {
        Some(sections)
    };
    for item in notes.conclusions.iter_mut().chain(notes.todos.iter_mut()) {
        if item.support == 0 {
            item.support = 1;
        }
    }
    notes
        .conclusions
        .retain(|item| !item.text.trim().is_empty());
    notes.todos.retain(|item| !item.text.trim().is_empty());
    notes.terms.retain(|term| !term.name.trim().is_empty());
    notes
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
    use crate::templates::builtin;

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

    #[test]
    fn prompt_lists_every_section_of_the_template() {
        let weekly = builtin()
            .into_iter()
            .find(|template| template.id == "weekly")
            .unwrap();
        let prompt = user_prompt(&weekly, "简体中文", None, &[], true);
        assert!(prompt.contains("progress（本周进展"));
        assert!(prompt.contains("每条带负责人"));
        assert!(prompt.contains("todos（待办事项；todo，每条带负责人，每条带截止时间）"));
    }

    #[test]
    fn split_lines_keeps_chunks_under_the_budget() {
        use crate::session::TranscriptLine;
        let lines: Vec<TranscriptLine> = (0..5)
            .map(|index| TranscriptLine {
                t: index as f64,
                src: "x".repeat(40),
                ..TranscriptLine::default()
            })
            .collect();
        // 每行 40 + 32 = 72 字符，预算 160 时每块两行。
        let chunks = split_lines(&lines, 160);
        assert_eq!(chunks.len(), 3);
        assert_eq!(chunks[0].len(), 2);
        assert_eq!(chunks[2].len(), 1);
        assert_eq!(chunks.iter().map(|chunk| chunk.len()).sum::<usize>(), 5);
    }

    #[test]
    fn live_prompt_carries_the_previous_notes_and_new_lines() {
        use crate::session::TranscriptLine;
        let weekly = builtin()
            .into_iter()
            .find(|template| template.id == "weekly")
            .unwrap();
        let base = parse(r#"{"summary":"已有摘要","topics":[],"conclusions":[],"todos":[],"terms":[],"covered":3,"final":false}"#)
            .unwrap();
        let lines = vec![TranscriptLine {
            t: 60.0,
            src: "新增内容".into(),
            ..TranscriptLine::default()
        }];
        let prompt = user_prompt(&weekly, "简体中文", Some(&base), &lines, false);
        assert!(prompt.contains("会议还在进行"));
        assert!(prompt.contains("当前纪要（JSON）"));
        assert!(prompt.contains("已有摘要"));
        assert!(prompt.contains("新的逐字稿"));
        assert!(prompt.contains("新增内容"));
    }

    #[test]
    fn normalization_orders_sections_and_drops_unknown_ones() {
        let weekly = builtin()
            .into_iter()
            .find(|template| template.id == "weekly")
            .unwrap();
        let notes = parse(
            r#"{"summary":"s","sections":[
                {"key":"unknown","items":[{"text":"丢掉","owner":"","due":"","support":0}]},
                {"key":"risks","items":[{"text":"人手不足","owner":"我","due":"","support":2}]},
                {"key":"progress","items":[{"text":"完成灰度","owner":"","due":"","support":0}]}
            ],"todos":[{"text":"","owner":"","due":"","support":0}]}"#,
        )
        .unwrap();
        let notes = normalize(notes, &weekly);
        let sections = notes.sections.unwrap();
        assert_eq!(sections.len(), 2);
        assert_eq!(sections[0].key, "progress");
        assert_eq!(sections[0].title, "本周进展");
        assert_eq!(sections[1].key, "risks");
        assert_eq!(sections[1].style, "warn");
        assert_eq!(sections[1].items[0].support, 2);
        assert!(notes.todos.is_empty(), "空待办应当被丢掉");
    }

    #[test]
    fn missing_ai_config_fails_before_any_request() {
        let config = NotesConfig {
            provider: AiProvider::default(),
            key: None,
        };
        let template = builtin().remove(0);
        let error = generate_with(&config, &[TranscriptLine::default()], &template, "简体中文")
            .unwrap_err()
            .to_string();
        assert!(error.contains("未配置"), "{error}");
    }
}
