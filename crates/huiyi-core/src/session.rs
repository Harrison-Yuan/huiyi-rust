use crate::error::Result;
use crate::log;
use crate::settings::SpeakerDisplayMode;
use chrono::{DateTime, Datelike, Local, Timelike, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

/// 与 Swift 的 `.iso8601` 一致：UTC、整秒、以 `Z` 结尾。
mod iso8601 {
    use chrono::{DateTime, Utc};
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S>(value: &DateTime<Utc>, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&value.format("%Y-%m-%dT%H:%M:%SZ").to_string())
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<DateTime<Utc>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let text = String::deserialize(deserializer)?;
        parse(&text).map_err(serde::de::Error::custom)
    }

    pub fn parse(text: &str) -> Result<DateTime<Utc>, String> {
        DateTime::parse_from_rfc3339(text)
            .map(|value| value.with_timezone(&Utc))
            .or_else(|_| {
                DateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%SZ")
                    .map(|value| value.with_timezone(&Utc))
            })
            .map_err(|error| error.to_string())
    }

    pub mod option {
        use chrono::{DateTime, Utc};
        use serde::{Deserialize, Deserializer, Serializer};

        pub fn serialize<S>(value: &Option<DateTime<Utc>>, serializer: S) -> Result<S::Ok, S::Error>
        where
            S: Serializer,
        {
            match value {
                Some(value) => serializer.serialize_some(&value.format("%Y-%m-%dT%H:%M:%SZ").to_string()),
                None => serializer.serialize_none(),
            }
        }

        pub fn deserialize<'de, D>(deserializer: D) -> Result<Option<DateTime<Utc>>, D::Error>
        where
            D: Deserializer<'de>,
        {
            let text = Option::<String>::deserialize(deserializer)?;
            match text {
                Some(text) => super::parse(&text).map(Some).map_err(serde::de::Error::custom),
                None => Ok(None),
            }
        }
    }
}

/// 一行识别结果；字段名沿用 Cicada 的 session.json。
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct TranscriptLine {
    pub id: String,
    /// 距离会议开始的秒数。
    pub t: f64,
    /// "them"（电脑声音）或 "me"（麦克风）。
    pub speaker: String,
    pub src: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dst: Option<String>,
    pub src_lang: String,
    pub dst_lang: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice: Option<i32>,
    /// 这一行结束时的秒数；不在 Cicada 的原始格式里。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fixes: Option<Vec<LineFix>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub starred: Option<bool>,
}

impl Default for TranscriptLine {
    fn default() -> Self {
        Self {
            id: String::new(),
            t: 0.0,
            speaker: "them".into(),
            src: String::new(),
            dst: None,
            src_lang: "auto".into(),
            dst_lang: "zh-CN".into(),
            voice: None,
            end: None,
            fixes: None,
            starred: None,
        }
    }
}

/// 词库在一行里改过的词：听成 `from`，写成 `to`。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LineFix {
    pub from: String,
    pub to: String,
}

/// 会议里插入的一张截图。
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct MeetingSnapshot {
    pub id: String,
    pub t: f64,
    pub file_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    #[serde(with = "iso8601")]
    pub created_at: DateTime<Utc>,
}

impl Default for MeetingSnapshot {
    fn default() -> Self {
        Self {
            id: String::new(),
            t: 0.0,
            file_name: String::new(),
            caption: None,
            created_at: Utc::now(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VoiceGuess {
    pub name: String,
    pub evidence: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct Session {
    pub id: String,
    pub title: String,
    #[serde(with = "iso8601")]
    pub started_at: DateTime<Utc>,
    #[serde(default, with = "iso8601::option", skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<DateTime<Utc>>,
    pub lines: Vec<TranscriptLine>,
    pub has_audio: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<MeetingNotes>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub renamed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub template_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice_names: Option<HashMap<String, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice_guesses: Option<HashMap<String, VoiceGuess>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speaker_display: Option<SpeakerDisplayMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_notes: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice_vectors: Option<HashMap<String, Vec<f32>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snapshots: Option<Vec<MeetingSnapshot>>,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            id: String::new(),
            title: String::new(),
            started_at: Utc::now(),
            ended_at: None,
            lines: Vec::new(),
            has_audio: false,
            notes: None,
            renamed: None,
            template_id: None,
            voice_names: None,
            voice_guesses: None,
            speaker_display: None,
            user_notes: None,
            voice_vectors: None,
            snapshots: None,
        }
    }
}

impl Session {
    pub fn new(id: impl Into<String>, title: impl Into<String>, started_at: DateTime<Utc>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            started_at,
            ..Self::default()
        }
    }

    pub fn duration_seconds(&self) -> f64 {
        let end = self.ended_at.unwrap_or_else(Utc::now);
        let millis = (end - self.started_at).num_milliseconds();
        millis.max(0) as f64 / 1000.0
    }

    /// 用户改过的标题优先；否则用纪要给的会议名；再否则用“会议 11月1日 14:30”。
    pub fn display_title(&self) -> String {
        let named_by_user = self.renamed == Some(true)
            || (self.renamed.is_none() && !self.title.starts_with("会议 "));
        if named_by_user {
            return self.title.clone();
        }
        let Some(name) = self.notes.as_ref().and_then(|notes| notes.title.as_deref()) else {
            return self.title.clone();
        };
        if name.is_empty() {
            return self.title.clone();
        }
        let local = self.started_at.with_timezone(&Local);
        let prefix = if local.year() == Local::now().year() {
            format!("{}月{}日", local.month(), local.day())
        } else {
            format!("{}年{}月{}日", local.year(), local.month(), local.day())
        };
        format!("{prefix} {name}")
    }

    pub fn default_title(date: DateTime<Utc>) -> String {
        let local = date.with_timezone(&Local);
        format!(
            "会议 {}月{}日 {:02}:{:02}",
            local.month(),
            local.day(),
            local.hour(),
            local.minute()
        )
    }

    /// 和 C# 的 `Begin()` 一样带上 4 位随机后缀，避免同一秒多台设备撞 id。
    pub fn new_live_id(now: DateTime<Utc>) -> String {
        let local = now.with_timezone(&Local);
        let suffix = &uuid::Uuid::new_v4().simple().to_string()[..4];
        format!("{}-{suffix}", local.format("%Y%m%d-%H%M%S"))
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct MeetingNotes {
    pub title: Option<String>,
    pub summary: String,
    pub topics: Vec<NoteTopic>,
    pub conclusions: Vec<NoteItem>,
    pub todos: Vec<NoteItem>,
    pub terms: Vec<NoteTerm>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sections: Option<Vec<NoteSection>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub template_id: Option<String>,
    pub covered: i32,
    #[serde(default, with = "iso8601::option", skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<DateTime<Utc>>,
    pub r#final: bool,
}

impl Default for MeetingNotes {
    fn default() -> Self {
        Self {
            title: None,
            summary: String::new(),
            topics: Vec::new(),
            conclusions: Vec::new(),
            todos: Vec::new(),
            terms: Vec::new(),
            sections: None,
            template_id: None,
            covered: 0,
            updated_at: None,
            r#final: false,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct NoteSection {
    pub key: String,
    pub title: String,
    pub style: String,
    pub items: Vec<NoteItem>,
}

impl Default for NoteSection {
    fn default() -> Self {
        Self {
            key: String::new(),
            title: String::new(),
            style: "dot".into(),
            items: Vec::new(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct NoteTopic {
    pub start: f64,
    pub title: String,
    pub summary: String,
    pub points: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fishbone: Option<Fishbone>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub point_times: Option<Vec<Option<f64>>>,
}

impl Default for NoteTopic {
    fn default() -> Self {
        Self {
            start: 0.0,
            title: String::new(),
            summary: String::new(),
            points: Vec::new(),
            fishbone: None,
            point_times: None,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Fishbone {
    pub question: String,
    pub branches: Vec<FishboneBranch>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct FishboneBranch {
    pub label: String,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub t: Option<f64>,
    pub support: i32,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct NoteItem {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due: Option<String>,
    pub support: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub t: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done: Option<bool>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct NoteTerm {
    pub name: String,
    pub note: String,
    pub heard: Vec<String>,
}

/// 列表页用的轻量摘要，不把逐字稿整段发给界面。
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummary {
    pub id: String,
    pub title: String,
    pub display_title: String,
    #[serde(with = "iso8601")]
    pub started_at: DateTime<Utc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<DateTime<Utc>>,
    pub line_count: usize,
    pub has_notes: bool,
    pub has_audio: bool,
    pub duration_seconds: f64,
}

impl From<&Session> for SessionSummary {
    fn from(session: &Session) -> Self {
        Self {
            id: session.id.clone(),
            title: session.title.clone(),
            display_title: session.display_title(),
            started_at: session.started_at,
            ended_at: session.ended_at,
            line_count: session.lines.len(),
            has_notes: session.notes.is_some(),
            has_audio: session.has_audio,
            duration_seconds: session.duration_seconds(),
        }
    }
}

/// 一个会议一个文件夹，下面放 session.json；读取失败只记日志，不影响其他会议。
pub struct SessionStore {
    root: PathBuf,
    sessions: Vec<Session>,
}

impl SessionStore {
    pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into();
        fs::create_dir_all(&root)?;
        let mut store = Self {
            root,
            sessions: Vec::new(),
        };
        store.reload()?;
        Ok(store)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn folder(&self, id: &str) -> PathBuf {
        self.root.join(safe_id(id))
    }

    pub fn all(&self) -> &[Session] {
        &self.sessions
    }

    pub fn get(&self, id: &str) -> Option<&Session> {
        self.sessions.iter().find(|session| session.id == id)
    }

    pub fn summaries(&self) -> Vec<SessionSummary> {
        self.sessions.iter().map(SessionSummary::from).collect()
    }

    pub fn reload(&mut self) -> Result<()> {
        self.sessions.clear();
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(error) => {
                log::debug(format!("store: 读取目录失败 ({})", error.kind()));
                return Ok(());
            }
        };
        for entry in entries.flatten() {
            if !entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
                continue;
            }
            let file = entry.path().join("session.json");
            if !file.is_file() {
                continue;
            }
            match fs::read_to_string(&file)
                .map_err(|error| error.to_string())
                .and_then(|text| serde_json::from_str::<Session>(&text).map_err(|error| error.to_string()))
            {
                Ok(mut session) => {
                    if session.ended_at.is_none() {
                        session.ended_at = Some(match session.lines.last() {
                            Some(line) => session.started_at
                                + chrono::Duration::milliseconds((line.t * 1000.0) as i64)
                                + chrono::Duration::seconds(5),
                            None => session.started_at,
                        });
                    }
                    self.sessions.push(session);
                }
                Err(error) => {
                    log::debug(format!(
                        "store: 跳过 {} ({error})",
                        entry.file_name().to_string_lossy()
                    ));
                }
            }
        }
        self.sessions.sort_by(|a, b| b.started_at.cmp(&a.started_at));
        Ok(())
    }

    pub fn save(&self, session: &Session) -> Result<()> {
        if session.id.is_empty() {
            return Err(crate::error::CoreError::Message("会议 id 为空".into()));
        }
        let folder = self.folder(&session.id);
        fs::create_dir_all(&folder)?;
        let file = folder.join("session.json");
        let temp = folder.join("session.json.tmp");
        let json = serde_json::to_string(session)?;
        fs::write(&temp, json)?;
        fs::rename(temp, file)?;
        Ok(())
    }
}

fn safe_id(id: &str) -> &str {
    if id.is_empty()
        || id == "."
        || id == ".."
        || id.contains('/')
        || id.contains('\\')
        || id.contains('\0')
    {
        "_invalid"
    } else {
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn started() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 8, 6, 30, 0).unwrap()
    }

    #[test]
    fn dates_use_whole_seconds_and_z() {
        let session = Session::new("20261208-143000-abcd", "会议 12月8日 14:30", started());
        let json = serde_json::to_string(&session).unwrap();
        assert!(json.contains("\"startedAt\":\"2026-12-08T06:30:00Z\""));
        assert!(!json.contains("null"));
    }

    #[test]
    fn reads_a_cicada_style_session() {
        let text = r#"{
          "id": "20261208-143000-abcd",
          "title": "会议 12月8日 14:30",
          "startedAt": "2026-12-08T06:30:00Z",
          "endedAt": "2026-12-08T07:00:00Z",
          "lines": [
            {"id":"l1","t":1.5,"speaker":"them","src":"hello","dst":"你好","srcLang":"en","dstLang":"zh-CN","voice":0},
            {"id":"l2","t":4.0,"speaker":"me","src":"收到","srcLang":"zh-CN","dstLang":"en","starred":true}
          ],
          "hasAudio": true,
          "notes": {"summary":"聊了发布计划","topics":[],"conclusions":[],"todos":[],"terms":[],"covered":2,"final":false}
        }"#;
        let session: Session = serde_json::from_str(text).unwrap();
        assert_eq!(session.lines.len(), 2);
        assert_eq!(session.lines[1].dst, None);
        assert_eq!(session.lines[1].starred, Some(true));
        assert_eq!(session.duration_seconds(), 1800.0);
        assert_eq!(session.notes.unwrap().summary, "聊了发布计划");
    }

    #[test]
    fn store_round_trips_and_sorts_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::open(dir.path()).unwrap();
        let older = Session::new("20261208-100000-aaaa", "旧会议", started());
        let newer = Session::new("20261208-150000-bbbb", "新会议", started() + chrono::Duration::hours(1));
        store.save(&older).unwrap();
        store.save(&newer).unwrap();

        let reloaded = SessionStore::open(dir.path()).unwrap();
        assert_eq!(reloaded.all().len(), 2);
        assert_eq!(reloaded.all()[0].id, newer.id);
        assert_eq!(reloaded.summaries()[1].line_count, 0);
    }

    #[test]
    fn missing_optional_fields_are_tolerated() {
        let text = r#"{"id":"x","title":"会议 1月1日 09:00","startedAt":"2026-01-01T01:00:00Z","lines":[],"hasAudio":false}"#;
        let session: Session = serde_json::from_str(text).unwrap();
        assert!(session.ended_at.is_none());
        assert!(session.notes.is_none());
    }
}
