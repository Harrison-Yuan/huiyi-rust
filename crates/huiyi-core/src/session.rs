use crate::error::Result;
use crate::log;
use crate::settings::{MeetingMode, SpeakerDisplayMode};
use chrono::{DateTime, Datelike, Local, Timelike, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

/// 与 Swift 的 `.iso8601` 一致：UTC、整秒、以 `Z` 结尾。
pub(crate) mod iso8601 {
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
                Some(value) => {
                    serializer.serialize_some(&value.format("%Y-%m-%dT%H:%M:%SZ").to_string())
                }
                None => serializer.serialize_none(),
            }
        }

        pub fn deserialize<'de, D>(deserializer: D) -> Result<Option<DateTime<Utc>>, D::Error>
        where
            D: Deserializer<'de>,
        {
            let text = Option::<String>::deserialize(deserializer)?;
            match text {
                Some(text) => super::parse(&text)
                    .map(Some)
                    .map_err(serde::de::Error::custom),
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

/// 12 位十六进制行 id，与 C# 版 `Guid.NewGuid().ToString("N")[..12]` 对齐。
pub fn new_line_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..12].to_string()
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
    #[serde(
        default,
        with = "iso8601::option",
        skip_serializing_if = "Option::is_none"
    )]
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
    /// 线下多人会议记 `Room`；线上会议省略，旧记录按线上理解。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<MeetingMode>,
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
            mode: None,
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

    pub fn starred_count(&self) -> usize {
        self.lines
            .iter()
            .filter(|line| line.starred == Some(true))
            .count()
    }

    /// 搜索：标题、逐字稿（原文与译文）、纪要、我的笔记里出现都算命中。
    pub fn matches(&self, query: &str) -> bool {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return true;
        }
        let hit = |text: &str| text.to_lowercase().contains(&needle);
        if hit(&self.title) || hit(&self.display_title()) {
            return true;
        }
        if self
            .lines
            .iter()
            .any(|line| hit(&line.src) || line.dst.as_deref().map(hit).unwrap_or(false))
        {
            return true;
        }
        if self.user_notes.as_deref().map(hit).unwrap_or(false) {
            return true;
        }
        let Some(notes) = &self.notes else {
            return false;
        };
        if hit(&notes.summary)
            || notes.title.as_deref().map(hit).unwrap_or(false)
            || notes.topics.iter().any(|topic| {
                hit(&topic.title)
                    || hit(&topic.summary)
                    || topic.points.iter().any(|point| hit(point))
            })
            || notes
                .conclusions
                .iter()
                .chain(notes.todos.iter())
                .any(|item| hit(&item.text))
            || notes
                .terms
                .iter()
                .any(|term| hit(&term.name) || hit(&term.note))
        {
            return true;
        }
        notes
            .sections
            .as_ref()
            .map(|sections| {
                sections.iter().any(|section| {
                    hit(&section.title) || section.items.iter().any(|item| hit(&item.text))
                })
            })
            .unwrap_or(false)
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
    #[serde(
        default,
        with = "iso8601::option",
        skip_serializing_if = "Option::is_none"
    )]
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
    /// 标星句数。
    pub starred_count: usize,
    /// 所在分组；未分组为 None。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_id: Option<String>,
    /// 已归档的会议默认不在主列表显示，可以恢复。
    pub archived: bool,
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
            starred_count: session.starred_count(),
            group_id: None,
            archived: false,
        }
    }
}

/// 一个分组；分组名在同一台机器上唯一。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SessionGroup {
    pub id: String,
    pub name: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
struct OrganizationEntry {
    group_id: Option<String>,
    archived: bool,
}

/// 同步用的一份会议组织快照。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OrgSnapshot {
    pub group_id: Option<String>,
    pub archived: bool,
}

/// 记录组织：分组与归档，存在会议库根目录的 `organization.json`。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
struct Organization {
    groups: Vec<SessionGroup>,
    sessions: HashMap<String, OrganizationEntry>,
}

/// 一个会议一个文件夹，下面放 session.json；读取失败只记日志，不影响其他会议。
pub struct SessionStore {
    root: PathBuf,
    sessions: Vec<Session>,
    organization: Organization,
}

impl SessionStore {
    pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into();
        fs::create_dir_all(&root)?;
        let mut store = Self {
            root,
            sessions: Vec::new(),
            organization: Organization::default(),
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
        self.sessions
            .iter()
            .map(|session| {
                let mut summary = SessionSummary::from(session);
                summary.archived = self.is_archived(&session.id);
                summary.group_id = self.group_of(&session.id);
                summary
            })
            .collect()
    }

    /// 搜索会议；空查询返回全部。
    pub fn search(&self, query: &str) -> Vec<SessionSummary> {
        self.sessions
            .iter()
            .filter(|session| session.matches(query))
            .map(|session| {
                let mut summary = SessionSummary::from(session);
                summary.archived = self.is_archived(&session.id);
                summary.group_id = self.group_of(&session.id);
                summary
            })
            .collect()
    }

    // ---- 分组与归档 ----

    pub fn groups(&self) -> &[SessionGroup] {
        &self.organization.groups
    }

    pub fn group_of(&self, session_id: &str) -> Option<String> {
        self.organization
            .sessions
            .get(session_id)
            .and_then(|entry| entry.group_id.clone())
    }

    pub fn is_archived(&self, session_id: &str) -> bool {
        self.organization
            .sessions
            .get(session_id)
            .map(|entry| entry.archived)
            .unwrap_or(false)
    }

    /// 同步用：导出分组与「会议 → (分组, 归档)」。
    pub fn export_organization(
        &self,
    ) -> (
        Vec<SessionGroup>,
        std::collections::BTreeMap<String, OrgSnapshot>,
    ) {
        let sessions = self
            .organization
            .sessions
            .iter()
            .map(|(id, entry)| {
                (
                    id.clone(),
                    OrgSnapshot {
                        group_id: entry.group_id.clone(),
                        archived: entry.archived,
                    },
                )
            })
            .collect();
        (self.organization.groups.clone(), sessions)
    }

    /// 同步用：用合并后的组织结果整体替换并落盘。
    pub fn apply_organization(
        &mut self,
        groups: Vec<SessionGroup>,
        sessions: std::collections::BTreeMap<String, OrgSnapshot>,
    ) -> Result<()> {
        self.organization = Organization {
            groups,
            sessions: sessions
                .into_iter()
                .map(|(id, entry)| {
                    (
                        id,
                        OrganizationEntry {
                            group_id: entry.group_id,
                            archived: entry.archived,
                        },
                    )
                })
                .collect(),
        };
        self.save_organization()
    }

    pub fn create_group(&mut self, name: &str) -> Result<SessionGroup> {
        let name = name.trim();
        if name.is_empty() {
            return Err(crate::error::CoreError::Message("分组名不能为空".into()));
        }
        if self
            .organization
            .groups
            .iter()
            .any(|group| group.name.eq_ignore_ascii_case(name))
        {
            return Err(crate::error::CoreError::Message(format!(
                "分组「{name}」已存在"
            )));
        }
        let group = SessionGroup {
            id: uuid::Uuid::new_v4().simple().to_string()[..10].to_string(),
            name: name.to_string(),
        };
        self.organization.groups.push(group.clone());
        self.save_organization()?;
        Ok(group)
    }

    pub fn rename_group(&mut self, id: &str, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() {
            return Err(crate::error::CoreError::Message("分组名不能为空".into()));
        }
        if self
            .organization
            .groups
            .iter()
            .any(|group| group.id != id && group.name.eq_ignore_ascii_case(name))
        {
            return Err(crate::error::CoreError::Message(format!(
                "分组「{name}」已存在"
            )));
        }
        let Some(group) = self
            .organization
            .groups
            .iter_mut()
            .find(|group| group.id == id)
        else {
            return Err(crate::error::CoreError::Message("找不到这个分组".into()));
        };
        group.name = name.to_string();
        self.save_organization()
    }

    pub fn delete_group(&mut self, id: &str) -> Result<()> {
        if self
            .organization
            .sessions
            .values()
            .any(|entry| entry.group_id.as_deref() == Some(id))
        {
            return Err(crate::error::CoreError::Message(
                "分组里还有会议，先把它们移出去".into(),
            ));
        }
        let before = self.organization.groups.len();
        self.organization.groups.retain(|group| group.id != id);
        if self.organization.groups.len() == before {
            return Err(crate::error::CoreError::Message("找不到这个分组".into()));
        }
        self.save_organization()
    }

    /// 移动到分组；`group_id` 为 None 表示移出分组。
    pub fn move_to_group(&mut self, session_id: &str, group_id: Option<&str>) -> Result<()> {
        if self.get(session_id).is_none() {
            return Err(crate::error::CoreError::Message("找不到这场会议".into()));
        }
        if let Some(id) = group_id {
            if !self.organization.groups.iter().any(|group| group.id == id) {
                return Err(crate::error::CoreError::Message("找不到这个分组".into()));
            }
        }
        self.update_entry(session_id, |entry| {
            entry.group_id = group_id.map(str::to_string);
        });
        self.save_organization()
    }

    pub fn set_archived(&mut self, session_id: &str, archived: bool) -> Result<()> {
        if self.get(session_id).is_none() {
            return Err(crate::error::CoreError::Message("找不到这场会议".into()));
        }
        self.update_entry(session_id, |entry| entry.archived = archived);
        self.save_organization()
    }

    fn update_entry(&mut self, session_id: &str, change: impl FnOnce(&mut OrganizationEntry)) {
        let entry = self
            .organization
            .sessions
            .entry(session_id.to_string())
            .or_default();
        change(entry);
        if entry.group_id.is_none() && !entry.archived {
            self.organization.sessions.remove(session_id);
        }
    }

    fn organization_file(&self) -> PathBuf {
        self.root.join("organization.json")
    }

    fn read_organization(root: &Path) -> Organization {
        let file = root.join("organization.json");
        match fs::read_to_string(&file) {
            Ok(text) => match serde_json::from_str::<Organization>(&text) {
                Ok(organization) => organization,
                Err(error) => {
                    log::debug(format!("store: organization.json 无法解析 ({error})"));
                    Organization::default()
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Organization::default(),
            Err(error) => {
                log::debug(format!(
                    "store: organization.json 读取失败 ({})",
                    error.kind()
                ));
                Organization::default()
            }
        }
    }

    fn save_organization(&mut self) -> Result<()> {
        // 会议文件夹没了的条目直接丢掉，避免 organization.json 越积越多。
        let root = self.root.clone();
        self.organization
            .sessions
            .retain(|id, _| root.join(safe_id(id)).is_dir());
        let json = serde_json::to_string_pretty(&self.organization)?;
        let temp = self.organization_file().with_extension("json.tmp");
        fs::write(&temp, json)?;
        fs::rename(temp, self.organization_file())?;
        Ok(())
    }

    // ---- 单场会议的编辑 ----

    /// 切换某一行的星标；返回切换后的状态，找不到会议或句子返回 None。
    pub fn toggle_line_star(&mut self, session_id: &str, line_id: &str) -> Result<Option<bool>> {
        let (snapshot, next) = {
            let Some(session) = self.sessions.iter_mut().find(|item| item.id == session_id) else {
                return Ok(None);
            };
            let Some(line) = session.lines.iter_mut().find(|line| line.id == line_id) else {
                return Ok(None);
            };
            let next = line.starred != Some(true);
            line.starred = if next { Some(true) } else { None };
            (session.clone(), next)
        };
        self.save(&snapshot)?;
        Ok(Some(next))
    }

    /// 给某个声音改名；`voice` 是逐字稿里的 `voice` 编号。
    pub fn rename_speaker(&mut self, session_id: &str, voice: i32, name: &str) -> Result<()> {
        let name = name.trim();
        let snapshot = {
            let Some(session) = self.sessions.iter_mut().find(|item| item.id == session_id) else {
                return Err(crate::error::CoreError::Message("找不到这场会议".into()));
            };
            let names = session.voice_names.get_or_insert_with(HashMap::new);
            if name.is_empty() {
                names.remove(&voice.to_string());
            } else {
                names.insert(voice.to_string(), name.to_string());
            }
            session.clone()
        };
        self.save(&snapshot)?;
        Ok(())
    }

    pub fn set_template(&mut self, session_id: &str, template_id: &str) -> Result<()> {
        let snapshot = {
            let Some(session) = self.sessions.iter_mut().find(|item| item.id == session_id) else {
                return Err(crate::error::CoreError::Message("找不到这场会议".into()));
            };
            session.template_id = Some(template_id.to_string());
            session.clone()
        };
        self.save(&snapshot)?;
        Ok(())
    }

    /// 勾选/取消一条待办；找不到会议或待办时返回 false。
    pub fn set_todo_done(&mut self, session_id: &str, index: usize, done: bool) -> Result<bool> {
        let snapshot = {
            let Some(session) = self.sessions.iter_mut().find(|item| item.id == session_id) else {
                return Ok(false);
            };
            let Some(notes) = session.notes.as_mut() else {
                return Ok(false);
            };
            let Some(item) = notes.todos.get_mut(index) else {
                return Ok(false);
            };
            item.done = if done { Some(true) } else { None };
            session.clone()
        };
        self.save(&snapshot)?;
        Ok(true)
    }

    /// 永久删除一场会议（文件夹、记录与组织信息）。
    pub fn delete_session(&mut self, session_id: &str) -> Result<bool> {
        let Some(index) = self.sessions.iter().position(|item| item.id == session_id) else {
            return Ok(false);
        };
        let folder = self.folder(session_id);
        if folder.is_dir() {
            fs::remove_dir_all(&folder)?;
        }
        self.sessions.remove(index);
        self.organization.sessions.remove(session_id);
        self.save_organization()?;
        Ok(true)
    }

    pub fn reload(&mut self) -> Result<()> {
        self.sessions.clear();
        self.organization = Self::read_organization(&self.root);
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
                .and_then(|text| {
                    serde_json::from_str::<Session>(&text).map_err(|error| error.to_string())
                }) {
                Ok(mut session) => {
                    if session.ended_at.is_none() {
                        session.ended_at = Some(match session.lines.last() {
                            Some(line) => {
                                session.started_at
                                    + chrono::Duration::milliseconds((line.t * 1000.0) as i64)
                                    + chrono::Duration::seconds(5)
                            }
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
        self.sessions
            .sort_by(|a, b| b.started_at.cmp(&a.started_at));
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
        let newer = Session::new(
            "20261208-150000-bbbb",
            "新会议",
            started() + chrono::Duration::hours(1),
        );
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

    #[test]
    fn groups_archive_and_search_survive_a_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open(dir.path()).unwrap();
        let mut session = Session::new("20261208-100000-aaaa", "产品评审", started());
        session.lines = vec![
            TranscriptLine {
                id: "l1".into(),
                t: 1.0,
                src: "聊聊灰度发布".into(),
                ..TranscriptLine::default()
            },
            TranscriptLine {
                id: "l2".into(),
                t: 2.0,
                src: "下周三完成 canary".into(),
                ..TranscriptLine::default()
            },
        ];
        store.save(&session).unwrap();
        store.reload().unwrap();

        let group = store.create_group("  项目 A  ").unwrap();
        assert_eq!(group.name, "项目 A");
        assert!(store.create_group("项目 a").is_err(), "分组名要去重");

        store.move_to_group(&session.id, Some(&group.id)).unwrap();
        store.set_archived(&session.id, true).unwrap();
        let summary = &store.summaries()[0];
        assert_eq!(summary.group_id.as_deref(), Some(group.id.as_str()));
        assert!(summary.archived);

        // 分组里还有会议时不能删。
        assert!(store.delete_group(&group.id).is_err());
        store.set_archived(&session.id, false).unwrap();
        store.move_to_group(&session.id, None).unwrap();
        assert!(store.delete_group(&group.id).is_ok());

        // 搜索标题、原文、译文。
        assert_eq!(store.search("产品").len(), 1);
        assert_eq!(store.search("canary").len(), 1);
        assert_eq!(store.search("不存在的内容").len(), 0);
        assert_eq!(store.search("  ").len(), 1);

        // 重新打开后组织信息仍在。
        let reopened = SessionStore::open(dir.path()).unwrap();
        assert_eq!(reopened.groups().len(), 0);
        assert_eq!(reopened.summaries()[0].line_count, 2);
    }

    #[test]
    fn starring_lines_and_renaming_speakers_are_persisted() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open(dir.path()).unwrap();
        let mut session = Session::new("20261208-110000-bbbb", "周会", started());
        session.lines = vec![TranscriptLine {
            id: "line-1".into(),
            t: 1.0,
            voice: Some(2),
            src: "先看进度".into(),
            ..TranscriptLine::default()
        }];
        store.save(&session).unwrap();
        store.reload().unwrap();

        assert_eq!(
            store.toggle_line_star(&session.id, "line-1").unwrap(),
            Some(true)
        );
        assert_eq!(store.summaries()[0].starred_count, 1);
        assert_eq!(
            store.toggle_line_star(&session.id, "line-1").unwrap(),
            Some(false)
        );
        assert_eq!(store.summaries()[0].starred_count, 0);
        assert_eq!(
            store.toggle_line_star(&session.id, "missing").unwrap(),
            None
        );

        store.rename_speaker(&session.id, 2, " 何同学 ").unwrap();
        store.set_template(&session.id, "weekly").unwrap();
        let mut reopened = SessionStore::open(dir.path()).unwrap();
        let stored = reopened.get(&session.id).unwrap();
        assert_eq!(
            stored
                .voice_names
                .as_ref()
                .unwrap()
                .get("2")
                .map(String::as_str),
            Some("何同学")
        );
        assert_eq!(stored.template_id.as_deref(), Some("weekly"));

        assert!(reopened.delete_session(&session.id).unwrap());
        assert!(reopened.get(&session.id).is_none());
        assert!(!reopened.folder(&session.id).exists());
    }

    #[test]
    fn speaker_names_are_used_by_matching_display_mode() {
        use crate::speakers;
        let mut session = Session::new("id", "会议", started());
        session.lines = vec![
            TranscriptLine {
                id: "1".into(),
                t: 0.0,
                speaker: "them".into(),
                voice: Some(0),
                src: "我们先过一下这周的进度".into(),
                ..TranscriptLine::default()
            },
            TranscriptLine {
                id: "2".into(),
                t: 1.0,
                speaker: "them".into(),
                voice: Some(0),
                src: "这一项已经完成".into(),
                ..TranscriptLine::default()
            },
        ];
        session.voice_names = Some(HashMap::from([("0".into(), "小王".into())]));
        let labels = speakers::labels(&session, Default::default());
        assert_eq!(labels.of(&session.lines[0]), "小王");
    }
}
