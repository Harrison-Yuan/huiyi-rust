//! 待办中心：把所有会议纪要里的待办汇总起来，勾选完成写回 `session.json`。
//!
//! 参考实现：`huiyi/src/HuiYi.Core/TodoCenter.cs`。

use crate::error::Result;
use crate::session::{Session, SessionStore};
use chrono::{DateTime, Utc};

/// 一条待办，带它来自哪场会议。
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TodoEntry {
    pub session_id: String,
    pub session_title: String,
    pub started_at: DateTime<Utc>,
    /// 在会议纪要 `todos` 里的下标，勾选时用。
    pub index: usize,
    pub text: String,
    pub owner: Option<String>,
    pub due: Option<String>,
    pub t: Option<f64>,
    pub done: bool,
}

/// 汇总所有会议的待办：未完成在前，其次按会议时间倒序。
pub fn collect(store: &SessionStore) -> Vec<TodoEntry> {
    let mut entries = Vec::new();
    for session in store.all() {
        collect_session(session, &mut entries);
    }
    entries.sort_by(|a, b| {
        a.done
            .cmp(&b.done)
            .then(b.started_at.cmp(&a.started_at))
            .then(a.index.cmp(&b.index))
    });
    entries
}

fn collect_session(session: &Session, out: &mut Vec<TodoEntry>) {
    let Some(notes) = &session.notes else {
        return;
    };
    for (index, item) in notes.todos.iter().enumerate() {
        out.push(TodoEntry {
            session_id: session.id.clone(),
            session_title: session.display_title(),
            started_at: session.started_at,
            index,
            text: item.text.clone(),
            owner: item.owner.clone(),
            due: item.due.clone(),
            t: item.t,
            done: item.done == Some(true),
        });
    }
}

pub fn set_done(
    store: &mut SessionStore,
    session_id: &str,
    index: usize,
    done: bool,
) -> Result<bool> {
    store.set_todo_done(session_id, index, done)
}

/// 导出为日历（`.ics`，VTODO 列表）；没有明确日期的待办不带 DUE。
pub fn ics(entries: &[TodoEntry]) -> String {
    let mut out = String::new();
    out.push_str("BEGIN:VCALENDAR\r\n");
    out.push_str("VERSION:2.0\r\n");
    out.push_str("PRODID:-//HuiYi//Todo//CN\r\n");
    out.push_str("CALSCALE:GREGORIAN\r\n");
    for entry in entries.iter().filter(|entry| !entry.done) {
        out.push_str("BEGIN:VTODO\r\n");
        out.push_str(&format!("UID:{}-{}@huiyi\r\n", entry.session_id, entry.index));
        out.push_str(&format!("SUMMARY:{}\r\n", escape(&entry.text)));
        if let Some(date) = entry.due.as_deref().and_then(ics_date) {
            out.push_str(&format!("DUE;VALUE=DATE:{date}\r\n"));
        }
        let mut description: Vec<String> = Vec::new();
        if let Some(owner) = entry.owner.as_deref().filter(|text| !text.is_empty()) {
            description.push(format!("负责人：{owner}"));
        }
        if !entry.due.as_deref().unwrap_or("").is_empty() {
            description.push(format!("截止：{}", entry.due.as_deref().unwrap_or("")));
        }
        description.push(format!("来自：{}", entry.session_title));
        out.push_str(&format!("DESCRIPTION:{}\r\n", escape(&description.join("；"))));
        out.push_str("STATUS:NEEDS-ACTION\r\n");
        out.push_str("END:VTODO\r\n");
    }
    out.push_str("END:VCALENDAR\r\n");
    out
}

/// 把 `2026-12-10`、`2026/12/10` 这样的日期换成 ICS 的 `20261210`。
pub fn ics_date(due: &str) -> Option<String> {
    let cleaned = due.trim().replace('/', "-");
    let parts: Vec<&str> = cleaned.split('-').collect();
    if parts.len() != 3 || parts[0].len() != 4 {
        return None;
    }
    let year: u32 = parts[0].parse().ok()?;
    let month: u32 = parts[1].parse().ok()?;
    let day: u32 = parts[2].parse().ok()?;
    if !(1970..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some(format!("{year:04}{month:02}{day:02}"))
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace("\r\n", "\\n")
        .replace('\n', "\\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{MeetingNotes, NoteItem, Session};
    use chrono::TimeZone;
    use tempfile::tempdir;

    fn session(id: &str, todos: Vec<NoteItem>) -> Session {
        let mut session = Session::new(
            id,
            "会议",
            Utc.with_ymd_and_hms(2026, 12, 8, 6, 0, 0).unwrap(),
        );
        session.notes = Some(MeetingNotes {
            todos,
            ..MeetingNotes::default()
        });
        session
    }

    #[test]
    fn collects_todos_from_every_session_open_first() {
        let dir = tempdir().unwrap();
        let mut store = SessionStore::open(dir.path()).unwrap();
        let mut done = NoteItem {
            text: "已完成的".into(),
            ..NoteItem::default()
        };
        done.done = Some(true);
        store
            .save(&session(
                "20261208-100000-aaaa",
                vec![
                    NoteItem {
                        text: "补齐回滚方案".into(),
                        owner: Some("我".into()),
                        due: Some("2026-12-10".into()),
                        ..NoteItem::default()
                    },
                    done,
                ],
            ))
            .unwrap();
        store.save(&session("20261208-110000-bbbb", Vec::new())).unwrap();
        store.reload().unwrap();

        let entries = collect(&store);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].text, "补齐回滚方案");
        assert!(!entries[0].done);
        assert_eq!(entries[1].index, 1);
        assert!(entries[1].done);
    }

    #[test]
    fn toggling_done_is_saved() {
        let dir = tempdir().unwrap();
        let mut store = SessionStore::open(dir.path()).unwrap();
        store
            .save(&session(
                "20261208-100000-aaaa",
                vec![NoteItem {
                    text: "跟进合同".into(),
                    ..NoteItem::default()
                }],
            ))
            .unwrap();
        store.reload().unwrap();
        assert!(set_done(&mut store, "20261208-100000-aaaa", 0, true).unwrap());
        assert!(collect(&store)[0].done);
        assert!(!set_done(&mut store, "20261208-100000-aaaa", 7, true).unwrap());
        assert!(!set_done(&mut store, "missing", 0, true).unwrap());
        let reopened = SessionStore::open(dir.path()).unwrap();
        assert!(collect(&reopened)[0].done);
    }

    #[test]
    fn ics_skips_done_and_writes_due_dates() {
        let mut entry = TodoEntry {
            session_id: "20261208-100000-aaaa".into(),
            session_title: "发布计划".into(),
            started_at: Utc::now(),
            index: 0,
            text: "补回滚方案；补充测试,顺便".into(),
            owner: Some("我".into()),
            due: Some("2026/12/10".into()),
            t: Some(18.0),
            done: false,
        };
        let calendar = ics(&[entry.clone()]);
        assert!(calendar.starts_with("BEGIN:VCALENDAR\r\n"));
        assert!(calendar.contains("SUMMARY:补回滚方案；补充测试\\,顺便"));
        assert!(calendar.contains("DUE;VALUE=DATE:20261210"));
        assert!(calendar.contains("STATUS:NEEDS-ACTION"));

        entry.done = true;
        assert!(!ics(&[entry]).contains("BEGIN:VTODO"));
    }

    #[test]
    fn ics_dates_accept_common_formats() {
        assert_eq!(ics_date("2026-12-10"), Some("20261210".into()));
        assert_eq!(ics_date("2026/1/2"), Some("20260102".into()));
        assert_eq!(ics_date("周三"), None);
        assert_eq!(ics_date("2026-13-01"), None);
        assert_eq!(ics_date(""), None);
    }
}
