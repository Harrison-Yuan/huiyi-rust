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

fn user_prompt(template: &NoteTemplate, language: &str, lines: &[TranscriptLine]) -> String {
    let mut out = String::new();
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
    out.push_str("\n逐字稿：\n");
    out.push_str(&transcript_text(lines, 24_000));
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

/// 用指定模板生成纪要。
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
    let raw = ai::chat(
        &config.provider,
        config.key.as_deref(),
        SYSTEM_PROMPT,
        &user_prompt(template, language, lines),
        Duration::from_secs(120),
    )
    .map_err(CoreError::Message)?;
    let notes =
        parse(&raw).ok_or_else(|| CoreError::Message("AI 返回的纪要不是有效 JSON".into()))?;
    let mut notes = normalize(notes, template);
    notes.template_id = Some(template.id.clone());
    notes.updated_at = Some(Utc::now());
    notes.covered = lines.len() as i32;
    notes.r#final = true;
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
        let prompt = user_prompt(&weekly, "简体中文", &[]);
        assert!(prompt.contains("progress（本周进展"));
        assert!(prompt.contains("每条带负责人"));
        assert!(prompt.contains("todos（待办事项；todo，每条带负责人，每条带截止时间）"));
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
