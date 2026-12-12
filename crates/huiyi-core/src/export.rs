//! 会议导出：Markdown、纯文本、SRT / WebVTT 字幕。
//!
//! 时间都是“会议开始 + 秒数”的真实钟点（字幕除外，字幕用相对时间）。
//! 参考实现：`huiyi/src/HuiYi.Core/Sessions.cs` 的 `TranscriptExport`。

use crate::error::Result;
use crate::session::{MeetingNotes, NoteItem, Session, TranscriptLine};
use crate::speakers;
use chrono::{DateTime, Local, Utc};
use std::fs;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    Markdown,
    Text,
    /// 只读分享页：单文件 HTML，收件人不用装会译。
    Html,
    /// 双语字幕（原文 + 译文）
    Srt,
    /// 只导出原文
    SrtSource,
    /// 双语 WebVTT
    Vtt,
}

impl ExportFormat {
    pub fn parse(id: &str) -> Option<Self> {
        match id.trim().to_ascii_lowercase().as_str() {
            "md" | "markdown" => Some(Self::Markdown),
            "txt" | "text" => Some(Self::Text),
            "html" | "share" => Some(Self::Html),
            "srt" | "srt-bilingual" => Some(Self::Srt),
            "srt-source" | "srt-src" => Some(Self::SrtSource),
            "vtt" | "vtt-bilingual" => Some(Self::Vtt),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Markdown => "md",
            Self::Text => "txt",
            Self::Html => "html",
            Self::Srt => "srt",
            Self::SrtSource => "srt-source",
            Self::Vtt => "vtt",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Markdown => "md",
            Self::Text => "txt",
            Self::Html => "html",
            Self::Srt | Self::SrtSource => "srt",
            Self::Vtt => "vtt",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Markdown => "Markdown",
            Self::Text => "纯文本",
            Self::Html => "分享页",
            Self::Srt => "双语字幕",
            Self::SrtSource => "原文字幕",
            Self::Vtt => "双语 WebVTT",
        }
    }
}

/// 相对时间：`mm:ss`，超过一小时用 `h:mm:ss`。
pub fn clock(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    if total >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            total / 3600,
            total % 3600 / 60,
            total % 60
        )
    } else {
        format!("{:02}:{:02}", total / 60, total % 60)
    }
}

fn local_start(started_at: DateTime<Utc>) -> DateTime<Local> {
    started_at.with_timezone(&Local)
}

fn when(started_at: DateTime<Utc>) -> String {
    let local = local_start(started_at);
    format!(
        "{}年{}月{}日 {}",
        chrono::Datelike::year(&local),
        chrono::Datelike::month(&local),
        chrono::Datelike::day(&local),
        local.format("%H:%M")
    )
}

/// 会议里的第 `seconds` 秒对应几点几分。
fn at(started_at: DateTime<Utc>, seconds: f64) -> String {
    let local = local_start(started_at)
        + chrono::Duration::milliseconds((seconds.max(0.0) * 1000.0) as i64);
    local.format("%H:%M").to_string()
}

pub fn markdown(session: &Session) -> String {
    let mut out = String::new();
    out.push_str(&format!("# {}\n\n", session.display_title()));
    out.push_str(&format!(
        "{} · 时长 {}\n\n",
        when(session.started_at),
        clock(session.duration_seconds())
    ));
    if let Some(notes) = session.notes.as_ref().filter(|notes| !is_empty(notes)) {
        render_notes(&mut out, session, notes);
    }
    if let Some(user_notes) = session
        .user_notes
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
    {
        out.push_str("## 我的笔记\n\n");
        out.push_str(user_notes);
        out.push_str("\n\n");
    }
    out.push_str("## 逐字稿\n\n");
    let labels = speakers::labels(session, Default::default());
    for line in &session.lines {
        let star = if line.starred == Some(true) {
            "★ "
        } else {
            ""
        };
        out.push_str(&format!(
            "{star}**{} {}** {}  \n",
            at(session.started_at, line.t),
            labels.of(line),
            line.src
        ));
        if let Some(dst) = line.dst.as_deref().filter(|dst| !dst.is_empty()) {
            out.push_str(&format!("> {dst}\n"));
        }
        out.push('\n');
    }
    out
}

fn is_empty(notes: &MeetingNotes) -> bool {
    notes.summary.is_empty()
        && notes.topics.is_empty()
        && notes.conclusions.is_empty()
        && notes.todos.is_empty()
        && notes.terms.is_empty()
        && notes
            .sections
            .as_ref()
            .map(|sections| sections.is_empty())
            .unwrap_or(true)
}

fn render_notes(out: &mut String, session: &Session, notes: &MeetingNotes) {
    out.push_str("## 纪要\n\n");
    if !notes.summary.is_empty() {
        out.push_str(&format!("> {}\n\n", notes.summary));
    }
    if !notes.topics.is_empty() {
        out.push_str("### 议题\n\n");
        for topic in &notes.topics {
            let title = if topic.title.is_empty() {
                "议题".to_string()
            } else {
                topic.title.clone()
            };
            out.push_str(&format!(
                "**{} {}**\n",
                at(session.started_at, topic.start),
                title
            ));
            if !topic.summary.is_empty() {
                out.push_str(&format!("{}\n", topic.summary));
            }
            for (index, point) in topic.points.iter().enumerate() {
                let time = topic
                    .point_times
                    .as_ref()
                    .and_then(|times| times.get(index).copied().flatten());
                match time {
                    Some(time) => out.push_str(&format!(
                        "- {}（{}）\n",
                        point,
                        at(session.started_at, time)
                    )),
                    None => out.push_str(&format!("- {point}\n")),
                }
            }
            out.push('\n');
        }
    }
    if !notes.conclusions.is_empty() {
        out.push_str("### 已经定下的\n\n");
        render_items(out, session, &notes.conclusions);
    }
    if !notes.todos.is_empty() {
        out.push_str("### 待办事项\n\n");
        out.push_str("| 事项 | 负责人 | 截止时间 |\n|---|---|---|\n");
        for item in &notes.todos {
            out.push_str(&format!(
                "| {} | {} | {} |\n",
                item.text,
                item.owner
                    .as_deref()
                    .filter(|text| !text.is_empty())
                    .unwrap_or("—"),
                item.due
                    .as_deref()
                    .filter(|text| !text.is_empty())
                    .unwrap_or("—")
            ));
        }
        out.push('\n');
    }
    if let Some(sections) = notes.sections.as_ref() {
        for section in sections {
            if section.items.is_empty() {
                continue;
            }
            out.push_str(&format!("### {}\n\n", section.title));
            render_items(out, session, &section.items);
        }
    }
    if !notes.terms.is_empty() {
        out.push_str("### 人名与术语\n\n");
        for term in &notes.terms {
            out.push_str(&format!("- **{}** {}", term.name, term.note));
            if !term.heard.is_empty() {
                out.push_str(&format!("（识别成 {}）", term.heard.join("、")));
            }
            out.push('\n');
        }
        out.push('\n');
    }
}

fn render_items(out: &mut String, session: &Session, items: &[NoteItem]) {
    for item in items {
        let mut extra: Vec<&str> = Vec::new();
        if let Some(owner) = item.owner.as_deref().filter(|text| !text.is_empty()) {
            extra.push(owner);
        }
        if let Some(due) = item.due.as_deref().filter(|text| !text.is_empty()) {
            extra.push(due);
        }
        out.push_str(&format!("- {}", item.text));
        if !extra.is_empty() {
            out.push_str(&format!("（{}）", extra.join("，")));
        }
        if let Some(t) = item.t {
            out.push_str(&format!(" [{}]", at(session.started_at, t)));
        }
        out.push('\n');
    }
    out.push('\n');
}

/// 纯文本：适合贴到聊天窗口或记事本。
pub fn text(session: &Session) -> String {
    let mut out = String::new();
    out.push_str(&format!("{}\n", session.display_title()));
    out.push_str(&format!(
        "{} · 时长 {}\n\n",
        when(session.started_at),
        clock(session.duration_seconds())
    ));
    if let Some(notes) = session.notes.as_ref().filter(|notes| !is_empty(notes)) {
        if !notes.summary.is_empty() {
            out.push_str(&format!("{}\n\n", notes.summary));
        }
        if !notes.conclusions.is_empty() {
            out.push_str("已经定下的：\n");
            for item in &notes.conclusions {
                out.push_str(&format!("· {}\n", item.text));
            }
            out.push('\n');
        }
        if !notes.todos.is_empty() {
            out.push_str("待办事项：\n");
            for item in &notes.todos {
                out.push_str(&format!("· {}", item.text));
                if let Some(owner) = item.owner.as_deref().filter(|text| !text.is_empty()) {
                    out.push_str(&format!("（{owner}）"));
                }
                if let Some(due) = item.due.as_deref().filter(|text| !text.is_empty()) {
                    out.push_str(&format!(" 截止 {due}"));
                }
                out.push('\n');
            }
            out.push('\n');
        }
    }
    let labels = speakers::labels(session, Default::default());
    for line in &session.lines {
        out.push_str(&format!(
            "{} {}: {}\n",
            clock(line.t),
            labels.of(line),
            line.src
        ));
        if let Some(dst) = line.dst.as_deref().filter(|dst| !dst.is_empty()) {
            out.push_str(&format!("         {dst}\n"));
        }
    }
    out
}

/// 只读分享页：单文件 HTML，收件人不用装会译，双击就能在浏览器里看。
pub fn html(session: &Session) -> String {
    let title = escape(&session.display_title());
    let labels = speakers::labels(session, Default::default());
    let mut out = String::new();
    out.push_str("<!doctype html>\n<html lang=\"zh-CN\">\n<head>\n<meta charset=\"utf-8\">\n");
    out.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    out.push_str(&format!("<title>{title}</title>\n<style>\n{}\n</style>\n</head>\n<body>\n", HTML_STYLE));
    out.push_str("<main>\n<header>\n");
    out.push_str(&format!("<h1>{title}</h1>\n"));
    out.push_str(&format!(
        "<p class=\"meta\">{} · 时长 {}</p>\n</header>\n",
        escape(&when(session.started_at)),
        clock(session.duration_seconds())
    ));

    if let Some(notes) = session.notes.as_ref().filter(|notes| !is_empty(notes)) {
        if !notes.summary.is_empty() {
            out.push_str(&format!(
                "<p class=\"lead\">{}</p>\n",
                escape(&notes.summary)
            ));
        }
        if !notes.topics.is_empty() {
            out.push_str("<section>\n<h2>议题</h2>\n");
            for topic in &notes.topics {
                let heading = if topic.title.is_empty() {
                    "议题"
                } else {
                    topic.title.as_str()
                };
                out.push_str(&format!(
                    "<h3>{} · {}</h3>\n",
                    at(session.started_at, topic.start),
                    escape(heading)
                ));
                if !topic.summary.is_empty() {
                    out.push_str(&format!("<p>{}</p>\n", escape(&topic.summary)));
                }
                if !topic.points.is_empty() {
                    out.push_str("<ul>\n");
                    for point in &topic.points {
                        out.push_str(&format!("<li>{}</li>\n", escape(point)));
                    }
                    out.push_str("</ul>\n");
                }
            }
            out.push_str("</section>\n");
        }
        if !notes.conclusions.is_empty() {
            out.push_str("<section>\n<h2>已经定下的</h2>\n");
            render_html_items(&mut out, &notes.conclusions);
            out.push_str("</section>\n");
        }
        if !notes.todos.is_empty() {
            out.push_str("<section>\n<h2>待办事项</h2>\n<ul class=\"todos\">\n");
            for item in &notes.todos {
                out.push_str(&format!("<li>{}{}</li>\n", escape(&item.text), html_extra(item)));
            }
            out.push_str("</ul>\n</section>\n");
        }
        if let Some(sections) = notes.sections.as_ref() {
            for section in sections {
                if section.items.is_empty() {
                    continue;
                }
                out.push_str(&format!("<section>\n<h2>{}</h2>\n", escape(&section.title)));
                render_html_items(&mut out, &section.items);
                out.push_str("</section>\n");
            }
        }
    }

    if let Some(user_notes) = session
        .user_notes
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
    {
        out.push_str(&format!(
            "<section>\n<h2>我的笔记</h2>\n<p class=\"notes\">{}</p>\n</section>\n",
            escape(user_notes)
        ));
    }

    out.push_str("<section>\n<h2>逐字稿</h2>\n<ol class=\"transcript\">\n");
    for line in &session.lines {
        out.push_str(&format!(
            "<li><span class=\"time\">{}</span><span class=\"who\">{}</span>",
            clock(line.t),
            escape(&labels.of(line))
        ));
        if line.starred == Some(true) {
            out.push_str("<span class=\"star\">★</span>");
        }
        out.push_str(&format!("<p>{}</p>", escape(&line.src)));
        if let Some(dst) = line.dst.as_deref().filter(|dst| !dst.is_empty()) {
            out.push_str(&format!("<p class=\"dst\">{}</p>", escape(dst)));
        }
        out.push_str("</li>\n");
    }
    out.push_str("</ol>\n</section>\n");
    out.push_str("<footer>由会译 Meetra 生成</footer>\n</main>\n</body>\n</html>\n");
    out
}

fn render_html_items(out: &mut String, items: &[NoteItem]) {
    out.push_str("<ul>\n");
    for item in items {
        out.push_str(&format!("<li>{}{}</li>\n", escape(&item.text), html_extra(item)));
    }
    out.push_str("</ul>\n");
}

/// 负责人与截止时间跟在事项后面，空的不显示。
fn html_extra(item: &NoteItem) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(owner) = item.owner.as_deref().filter(|text| !text.is_empty()) {
        parts.push(escape(owner));
    }
    if let Some(due) = item.due.as_deref().filter(|text| !text.is_empty()) {
        parts.push(format!("截止 {}", escape(due)));
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!("<span class=\"extra\">{}</span>", parts.join(" · "))
    }
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

const HTML_STYLE: &str = "\
:root { color-scheme: light; }
* { box-sizing: border-box; }
body { margin: 0; padding: 48px 20px; background: #f4f3ee; color: #14161c;
  font: 16px/1.7 -apple-system, BlinkMacSystemFont, \"PingFang SC\", \"Microsoft YaHei\", sans-serif; }
main { max-width: 760px; margin: 0 auto; }
header h1 { margin: 0 0 6px; font-size: 30px; line-height: 1.25; letter-spacing: -0.02em; }
.meta, footer { color: #9ba1ac; font-size: 13px; }
.lead { font-size: 18px; line-height: 1.6; color: #3a3f4a; border-left: 3px solid #3d4ae8; padding-left: 16px; }
section { margin-top: 32px; }
h2 { font-size: 18px; margin: 0 0 12px; }
h3 { font-size: 15px; margin: 20px 0 6px; }
ul { padding-left: 20px; margin: 8px 0; }
li { margin: 4px 0; }
.extra { margin-left: 8px; color: #666c78; font-size: 13px; }
.notes { white-space: pre-wrap; }
.transcript { list-style: none; padding: 0; }
.transcript li { padding: 10px 0; border-top: 1px solid #e7e5df; }
.transcript p { margin: 2px 0 0; }
.time { color: #9ba1ac; font-size: 12px; margin-right: 8px; }
.who { font-size: 12px; font-weight: 600; color: #666c78; }
.star { margin-left: 6px; color: #c87a25; }
.dst { color: #3d4ae8; }
footer { margin-top: 40px; border-top: 1px solid #e7e5df; padding-top: 16px; }
@media print { body { background: #fff; padding: 0; } }
";

/// SRT / VTT 字幕；时间轴单调不重叠。
pub fn subtitles(session: &Session, format: ExportFormat, include_speaker: bool) -> String {
    let vtt = format == ExportFormat::Vtt;
    let source_only = format == ExportFormat::SrtSource;
    let mut out = String::new();
    if vtt {
        out.push_str("WEBVTT\n\n");
    }
    let lines: Vec<&TranscriptLine> = session
        .lines
        .iter()
        .filter(|line| {
            !line.src.trim().is_empty()
                || line
                    .dst
                    .as_deref()
                    .map(|dst| !dst.trim().is_empty())
                    .unwrap_or(false)
        })
        .collect();
    let mut index = 0usize;
    let mut last_end = 0.0f64;
    let labels = speakers::labels(session, Default::default());
    for (position, line) in lines.iter().enumerate() {
        let src = clean_cue(&line.src);
        let dst = clean_cue(line.dst.as_deref().unwrap_or(""));
        let mut payload: Vec<String> = Vec::new();
        if source_only {
            if !src.is_empty() {
                payload.push(src.clone());
            } else if !dst.is_empty() {
                payload.push(dst.clone());
            }
        } else {
            if !src.is_empty() {
                payload.push(src.clone());
            }
            if !dst.is_empty() && dst != src {
                payload.push(dst.clone());
            }
        }
        if payload.is_empty() {
            continue;
        }
        if include_speaker {
            payload[0] = format!("{}: {}", labels.of(line), payload[0]);
        }
        let mut start = line.t.max(0.0);
        if start < last_end {
            start = last_end;
        }
        let mut end = match line.end {
            Some(end) if end > start + 0.2 => end,
            _ => {
                let estimate = (payload[0].chars().count() as f64 * 0.14).clamp(1.5, 5.0);
                start + estimate
            }
        };
        if let Some(next) = lines.get(position + 1) {
            let next_start = next.t.max(0.0);
            if next_start > start + 0.3 && end > next_start {
                end = next_start;
            }
        }
        if end <= start + 0.2 {
            end = start + 0.5;
        }
        last_end = end;

        index += 1;
        if !vtt {
            out.push_str(&format!("{index}\n"));
        }
        out.push_str(&format!(
            "{} --> {}\n",
            subtitle_time(start, vtt),
            subtitle_time(end, vtt)
        ));
        for row in payload {
            out.push_str(&row);
            out.push('\n');
        }
        out.push('\n');
    }
    out
}

fn clean_cue(text: &str) -> String {
    text.replace("\r\n", " ")
        .replace(['\r', '\n'], " ")
        .replace("-->", "->")
        .trim()
        .to_string()
}

fn subtitle_time(seconds: f64, vtt: bool) -> String {
    let total = (seconds.max(0.0) * 1000.0).round() as u64;
    let millis = total % 1000;
    let total_seconds = total / 1000;
    let separator = if vtt { '.' } else { ',' };
    format!(
        "{:02}:{:02}:{:02}{separator}{:03}",
        total_seconds / 3600,
        total_seconds / 60 % 60,
        total_seconds % 60,
        millis
    )
}

/// 按格式生成文本。
pub fn render(session: &Session, format: ExportFormat) -> String {
    match format {
        ExportFormat::Markdown => markdown(session),
        ExportFormat::Text => text(session),
        ExportFormat::Html => html(session),
        ExportFormat::Srt | ExportFormat::SrtSource | ExportFormat::Vtt => {
            subtitles(session, format, false)
        }
    }
}

/// 写到指定路径（覆盖）；父目录不存在时创建。
pub fn write(session: &Session, format: ExportFormat, path: &Path) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(path, render(session, format))?;
    Ok(())
}

/// 导出文件名里不能出现路径分隔符。
pub fn safe_file_name(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "会议".into()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{NoteItem, NoteTerm, NoteTopic};
    use chrono::TimeZone;

    fn sample() -> Session {
        let started = Utc.with_ymd_and_hms(2026, 12, 8, 6, 30, 0).unwrap();
        let mut session = Session::new("20261208-143000-abcd", "发布会讨论", started);
        session.ended_at = Some(started + chrono::Duration::minutes(30));
        session.lines = vec![
            TranscriptLine {
                id: "l1".into(),
                t: 3.0,
                speaker: "them".into(),
                src: "Let's align on the launch date.".into(),
                dst: Some("我们先对齐发布日期。".into()),
                src_lang: "en".into(),
                dst_lang: "zh-CN".into(),
                end: Some(7.0),
                ..TranscriptLine::default()
            },
            TranscriptLine {
                id: "l2".into(),
                t: 6.5,
                speaker: "me".into(),
                src: "下周三之前完成灰度。".into(),
                src_lang: "zh-CN".into(),
                dst_lang: "en".into(),
                ..TranscriptLine::default()
            },
        ];
        session
    }

    #[test]
    fn markdown_has_notes_and_transcript() {
        let mut session = sample();
        let mut notes = MeetingNotes {
            summary: "聊了发布计划".into(),
            ..MeetingNotes::default()
        };
        notes.topics = vec![NoteTopic {
            start: 3.0,
            title: "发布日期".into(),
            summary: "先灰度再全量".into(),
            points: vec!["周三灰度".into()],
            ..NoteTopic::default()
        }];
        notes.conclusions = vec![NoteItem {
            text: "周四全量".into(),
            ..NoteItem::default()
        }];
        notes.todos = vec![NoteItem {
            text: "完成灰度".into(),
            owner: Some("我".into()),
            due: Some("周三".into()),
            ..NoteItem::default()
        }];
        notes.terms = vec![NoteTerm {
            name: "灰度".into(),
            note: "canary".into(),
            heard: vec!["灰度".into()],
        }];
        session.notes = Some(notes);

        let out = markdown(&session);
        assert!(out.starts_with("# 发布会讨论"));
        assert!(out.contains("## 纪要"));
        assert!(out.contains("聊了发布计划"));
        assert!(out.contains("| 完成灰度 | 我 | 周三 |"));
        assert!(out.contains("## 逐字稿"));
        assert!(out.contains("14:30 对方"));
        assert!(out.contains("> 我们先对齐发布日期。"));
    }

    #[test]
    fn html_share_page_escapes_and_keeps_translation() {
        let mut session = sample();
        session.title = "Q3 <发布> & 复盘".into();
        session.lines[0].src = "<script>alert(1)</script>".into();
        session.lines[0].dst = Some("把原文当代码？".into());
        let out = html(&session);
        assert!(out.starts_with("<!doctype html>"));
        assert!(out.contains("<title>Q3 &lt;发布&gt; &amp; 复盘</title>"), "{out}");
        assert!(!out.contains("<script>alert(1)</script>"));
        assert!(out.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(out.contains("<p class=\"dst\">把原文当代码？</p>"));
        assert!(out.contains("<footer>由会译 Meetra 生成</footer>"));
    }

    #[test]
    fn srt_is_numbered_and_monotonic() {
        let out = subtitles(&sample(), ExportFormat::Srt, false);
        // 第一句结束时间被下一句开头（6.5 秒）截断，字幕不重叠。
        assert!(
            out.starts_with("1\n00:00:03,000 --> 00:00:06,500\n"),
            "{out}"
        );
        assert!(out.contains("Let's align on the launch date.\n我们先对齐发布日期。\n"));
        assert!(out.contains("2\n00:00:06,500 --> 00:00:08,000\n"), "{out}");
    }

    #[test]
    fn vtt_has_header_and_dots() {
        let out = subtitles(&sample(), ExportFormat::Vtt, true);
        assert!(out.starts_with("WEBVTT\n\n"));
        assert!(out.contains("00:00:03.000 --> 00:00:06.500"));
        assert!(out.contains("对方: Let's align"));
    }

    #[test]
    fn source_only_skips_translation() {
        let out = subtitles(&sample(), ExportFormat::SrtSource, false);
        assert!(!out.contains("我们先对齐发布日期。"));
        assert!(out.contains("Let's align on the launch date."));
    }

    #[test]
    fn clock_and_arrows_are_safe() {
        assert_eq!(clock(0.0), "00:00");
        assert_eq!(clock(75.9), "01:15");
        assert_eq!(clock(3671.0), "1:01:11");
        let mut session = sample();
        session.lines[0].src = "a --> b".into();
        let out = subtitles(&session, ExportFormat::Srt, false);
        assert!(out.contains("a -> b"));
        assert!(!out.contains("a --> b"));
    }

    #[test]
    fn file_names_drop_path_separators() {
        assert_eq!(safe_file_name("会议/12月:8日"), "会议 12月 8日");
        assert_eq!(safe_file_name("..."), "会议");
    }

    #[test]
    fn formats_parse_their_ids() {
        assert_eq!(ExportFormat::parse("md"), Some(ExportFormat::Markdown));
        assert_eq!(ExportFormat::parse("SRT"), Some(ExportFormat::Srt));
        assert_eq!(
            ExportFormat::parse("srt-source"),
            Some(ExportFormat::SrtSource)
        );
        assert_eq!(ExportFormat::parse("vtt"), Some(ExportFormat::Vtt));
        assert_eq!(ExportFormat::parse("share"), Some(ExportFormat::Html));
        assert_eq!(ExportFormat::parse("docx"), None);
        assert_eq!(ExportFormat::Vtt.extension(), "vtt");
    }
}
