//! 同步用的数据结构：远端清单、端到端加密头、本地同步状态与结果统计。
//!
//! 字段名与参考实现的 JSON 保持一致（camelCase、UTC 整秒 `Z`），
//! 这样 Windows / Android 端写出的远端数据 macOS 也能直接读。

use crate::session::iso8601;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// 远端 `meta/e2ee.json`：口令派生用的盐与校验串。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct E2eeHeader {
    pub version: i32,
    pub salt: String,
    pub check: String,
}

impl Default for E2eeHeader {
    fn default() -> Self {
        Self {
            version: 1,
            salt: String::new(),
            check: String::new(),
        }
    }
}

/// 远端 `manifest.dat` 解压后的内容。
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct SyncManifest {
    pub version: i32,
    #[serde(with = "iso8601")]
    pub updated_at: DateTime<Utc>,
    pub encrypted: bool,
    pub sessions: BTreeMap<String, SessionEntry>,
    pub glossary: Option<BlobRef>,
    pub templates: Option<BlobRef>,
    pub organization: Option<BlobRef>,
    pub voices: Option<BlobRef>,
}

impl Default for SyncManifest {
    fn default() -> Self {
        Self {
            version: 1,
            updated_at: Utc::now(),
            encrypted: false,
            sessions: BTreeMap::new(),
            glossary: None,
            templates: None,
            organization: None,
            voices: None,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct SessionEntry {
    pub id: String,
    pub path: String,
    #[serde(with = "iso8601")]
    pub updated_at: DateTime<Utc>,
    pub sha256: String,
    pub deleted: bool,
}

impl Default for SessionEntry {
    fn default() -> Self {
        Self {
            id: String::new(),
            path: String::new(),
            updated_at: Utc::now(),
            sha256: String::new(),
            deleted: false,
        }
    }
}

/// 删除时间表（id → 删除时刻），值也按 `…Z` 序列化。
mod iso8601_map {
    use chrono::{DateTime, Utc};
    use serde::ser::SerializeMap;
    use serde::{Deserialize, Deserializer, Serializer};
    use std::collections::BTreeMap;

    pub fn serialize<S>(
        value: &BTreeMap<String, DateTime<Utc>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut map = serializer.serialize_map(Some(value.len()))?;
        for (key, time) in value {
            map.serialize_entry(key, &time.format("%Y-%m-%dT%H:%M:%SZ").to_string())?;
        }
        map.end()
    }

    pub fn deserialize<'de, D>(
        deserializer: D,
    ) -> Result<BTreeMap<String, DateTime<Utc>>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = BTreeMap::<String, String>::deserialize(deserializer)?;
        let mut out = BTreeMap::new();
        for (key, text) in raw {
            let time = super::iso8601::parse(&text).map_err(serde::de::Error::custom)?;
            out.insert(key, time);
        }
        Ok(out)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct BlobRef {
    pub path: String,
    #[serde(with = "iso8601")]
    pub updated_at: DateTime<Utc>,
    pub sha256: String,
}

impl Default for BlobRef {
    fn default() -> Self {
        Self {
            path: String::new(),
            updated_at: Utc::now(),
            sha256: String::new(),
        }
    }
}

/// 本地 `sync-state.json`：记录上次同步后远端与本地各自的样子，
/// 用来判断「本地改过 / 远端改过 / 本地删过」，而不去改 session.json。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct LocalSyncState {
    pub remote_fingerprint: String,
    pub last_manifest_etag: Option<String>,
    #[serde(default, with = "iso8601::option")]
    pub last_sync_at: Option<DateTime<Utc>>,
    pub known_sessions: BTreeMap<String, LocalSyncItem>,
    #[serde(with = "iso8601_map")]
    pub deleted_sessions: BTreeMap<String, DateTime<Utc>>,

    pub known_glossary_hash: Option<String>,
    pub known_glossary_ids: BTreeSet<String>,
    #[serde(with = "iso8601_map")]
    pub deleted_glossary_ids: BTreeMap<String, DateTime<Utc>>,

    pub known_templates_hash: Option<String>,
    pub known_template_ids: BTreeSet<String>,
    #[serde(with = "iso8601_map")]
    pub deleted_template_ids: BTreeMap<String, DateTime<Utc>>,

    pub known_org_hash: Option<String>,
    pub known_group_ids: BTreeSet<String>,
    #[serde(with = "iso8601_map")]
    pub deleted_group_ids: BTreeMap<String, DateTime<Utc>>,

    pub known_voices_hash: Option<String>,
    pub known_voice_ids: BTreeSet<String>,
    #[serde(with = "iso8601_map")]
    pub deleted_voice_ids: BTreeMap<String, DateTime<Utc>>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct LocalSyncItem {
    pub sha256: String,
    #[serde(with = "iso8601")]
    pub updated_at: DateTime<Utc>,
}

impl Default for LocalSyncItem {
    fn default() -> Self {
        Self {
            sha256: String::new(),
            updated_at: Utc::now(),
        }
    }
}

/// 远端 `meta/glossary.dat`：词库与删除墓碑。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct GlossaryPayload {
    pub terms: Vec<crate::glossary::Term>,
    #[serde(with = "iso8601_map")]
    pub deleted_ids: BTreeMap<String, DateTime<Utc>>,
}

/// 远端 `meta/templates.dat`：用户自建模板与删除墓碑。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct TemplatesPayload {
    pub templates: Vec<crate::templates::NoteTemplate>,
    #[serde(with = "iso8601_map")]
    pub deleted_ids: BTreeMap<String, DateTime<Utc>>,
}

/// 一个会议在组织里的位置。
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct OrgEntry {
    pub group_id: Option<String>,
    pub archived: bool,
}

/// 远端 `meta/organization.dat`：分组、每个会议的分组/归档与分组删除墓碑。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct OrganizationPayload {
    pub groups: Vec<crate::session::SessionGroup>,
    pub sessions: BTreeMap<String, OrgEntry>,
    #[serde(with = "iso8601_map")]
    pub deleted_group_ids: BTreeMap<String, DateTime<Utc>>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncState {
    Idle,
    Syncing,
    Succeeded,
    Failed,
}

/// 一次同步做了什么。
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncSummary {
    pub uploaded_sessions: i32,
    pub downloaded_sessions: i32,
    pub deleted_sessions: i32,
    pub updated_metadata: bool,
    pub skipped_not_modified: bool,
}

impl SyncSummary {
    pub fn any_changes(&self) -> bool {
        self.uploaded_sessions > 0
            || self.downloaded_sessions > 0
            || self.deleted_sessions > 0
            || self.updated_metadata
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_round_trips_with_iso8601_seconds() {
        let mut manifest = SyncManifest::default();
        manifest.encrypted = true;
        manifest.sessions.insert(
            "20261210-1".into(),
            SessionEntry {
                id: "20261210-1".into(),
                path: "sessions/20261210-1.dat".into(),
                updated_at: DateTime::parse_from_rfc3339("2026-12-10T03:04:05Z")
                    .unwrap()
                    .with_timezone(&Utc),
                sha256: "abc".into(),
                deleted: false,
            },
        );
        let json = serde_json::to_string(&manifest).unwrap();
        assert!(json.contains("\"updatedAt\":\""));
        assert!(json.contains("Z\""), "时间应以 Z 结尾：{json}");
        assert!(json.contains("\"encrypted\":true"));

        let loaded: SyncManifest = serde_json::from_str(&json).unwrap();
        assert!(loaded.encrypted);
        assert_eq!(loaded.sessions["20261210-1"].sha256, "abc");
    }

    #[test]
    fn manifest_tolerates_missing_fields() {
        let loaded: SyncManifest = serde_json::from_str("{}").unwrap();
        assert_eq!(loaded.version, 1);
        assert!(!loaded.encrypted);
        assert!(loaded.sessions.is_empty());
    }

    #[test]
    fn local_state_round_trips() {
        let mut state = LocalSyncState {
            remote_fingerprint: "numstore|https://dav|...".into(),
            ..LocalSyncState::default()
        };
        state.known_glossary_ids.insert("会译".into());
        state
            .deleted_sessions
            .insert("gone".into(), Utc::now());
        let json = serde_json::to_string(&state).unwrap();
        let loaded: LocalSyncState = serde_json::from_str(&json).unwrap();
        assert_eq!(loaded.remote_fingerprint, state.remote_fingerprint);
        assert!(loaded.known_glossary_ids.contains("会译"));
        assert_eq!(loaded.deleted_sessions.len(), 1);
    }

    #[test]
    fn summary_reports_changes() {
        let mut summary = SyncSummary::default();
        assert!(!summary.any_changes());
        summary.skipped_not_modified = true;
        assert!(!summary.any_changes());
        summary.downloaded_sessions = 2;
        assert!(summary.any_changes());
    }
}
