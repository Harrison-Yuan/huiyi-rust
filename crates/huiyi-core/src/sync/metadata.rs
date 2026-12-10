//! 元数据 blob 同步：词库（`meta/glossary.dat`）、用户模板（`meta/templates.dat`）
//! 与会话组织（`meta/organization.dat`）。
//!
//! 三者的套路一样：本地改动用哈希判断 → 拉远端 payload → 合并（含删除墓碑）→
//! 结果不同就写回本地与远端 → 把合并后的哈希记进本地同步状态。
//! 合并规则与参考实现一致：删除表取较晚者、同 id 以改动方为准、分组按名字去重。

use super::crypto::{self, KEY_SIZE};
use super::engine::SyncError;
use super::models::{
    BlobRef, GlossaryPayload, LocalSyncState, OrgEntry, OrganizationPayload, TemplatesPayload,
};
use super::transport::{BlobStatus, SyncFailure, Transport};
use crate::glossary::Term;
use crate::session::{OrgSnapshot, SessionGroup};
use crate::templates::NoteTemplate;
use chrono::{DateTime, Utc};
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

pub const GLOSSARY_PATH: &str = "meta/glossary.dat";
pub const TEMPLATES_PATH: &str = "meta/templates.dat";
pub const ORGANIZATION_PATH: &str = "meta/organization.dat";

/// 本地元数据读写；Tauri 侧用几个 `Mutex` 包住词库、模板与会议库实现。
pub trait MetadataSync {
    fn glossary_terms(&self) -> Vec<Term>;
    fn apply_glossary(&self, terms: Vec<Term>) -> Result<(), String>;
    fn custom_templates(&self) -> Vec<NoteTemplate>;
    fn apply_templates(&self, templates: Vec<NoteTemplate>) -> Result<(), String>;
    fn organization(&self) -> (Vec<SessionGroup>, BTreeMap<String, OrgSnapshot>);
    fn apply_organization(
        &self,
        groups: Vec<SessionGroup>,
        sessions: BTreeMap<String, OrgSnapshot>,
    ) -> Result<(), String>;
}

/// 一类元数据同步后的结果。
pub struct BlobOutcome<P> {
    /// 合并后的完整 payload（需要时写回本地）。
    pub merged: P,
    pub merged_hash: String,
    pub reference: Option<BlobRef>,
    /// 需要把合并结果写回本地。
    pub needs_apply: bool,
    /// 清单需要更新（上传过或远端改过）。
    pub changed: bool,
}

/// 补齐删除墓碑：上次认识、这次不见了的 id 记为「刚删除」。
pub(crate) fn tombstones(
    known: &BTreeSet<String>,
    current: &BTreeSet<String>,
    existing: &BTreeMap<String, DateTime<Utc>>,
    now: DateTime<Utc>,
) -> BTreeMap<String, DateTime<Utc>> {
    let mut deleted = existing.clone();
    for id in known {
        if !current.contains(id) && !deleted.contains_key(id) {
            deleted.insert(id.clone(), now);
        }
    }
    for id in current {
        deleted.remove(id);
    }
    deleted
}

pub(crate) fn payload_hash<T: Serialize>(value: &T) -> Result<String, SyncError> {
    let bytes = serde_json::to_vec(value)
        .map_err(|error| SyncError::new(SyncFailure::CorruptData, format!("无法序列化：{error}")))?;
    Ok(crypto::sha256_hex(&bytes))
}

/// 收集本地词库并补齐删除表。
pub fn capture_glossary(
    meta: &dyn MetadataSync,
    state: &LocalSyncState,
    now: DateTime<Utc>,
) -> Result<GlossaryPayload, SyncError> {
    let terms = meta.glossary_terms();
    let ids = glossary_ids(&GlossaryPayload {
        terms: terms.clone(),
        deleted_ids: BTreeMap::new(),
    });
    let deleted_ids = tombstones(
        &state.known_glossary_ids,
        &ids,
        &state.deleted_glossary_ids,
        now,
    );
    Ok(GlossaryPayload { terms, deleted_ids })
}

/// 收集用户模板（内置模板不参与同步）。
pub fn capture_templates(
    meta: &dyn MetadataSync,
    state: &LocalSyncState,
    now: DateTime<Utc>,
) -> Result<TemplatesPayload, SyncError> {
    let templates: Vec<NoteTemplate> = meta
        .custom_templates()
        .into_iter()
        .filter(|template| !template.built_in)
        .collect();
    let ids = template_ids(&TemplatesPayload {
        templates: templates.clone(),
        deleted_ids: BTreeMap::new(),
    });
    let deleted_ids = tombstones(
        &state.known_template_ids,
        &ids,
        &state.deleted_template_ids,
        now,
    );
    Ok(TemplatesPayload {
        templates,
        deleted_ids,
    })
}

/// 收集本机分组与「会议 → 分组/归档」。
pub fn capture_organization(
    meta: &dyn MetadataSync,
    state: &LocalSyncState,
    now: DateTime<Utc>,
) -> Result<OrganizationPayload, SyncError> {
    let (groups, sessions) = meta.organization();
    let ids: BTreeSet<String> = groups.iter().map(|group| group.id.clone()).collect();
    let deleted_group_ids = tombstones(
        &state.known_group_ids,
        &ids,
        &state.deleted_group_ids,
        now,
    );
    Ok(OrganizationPayload {
        groups,
        sessions: sessions
            .into_iter()
            .map(|(id, entry)| {
                (
                    id,
                    OrgEntry {
                        group_id: entry.group_id,
                        archived: entry.archived,
                    },
                )
            })
            .collect(),
        deleted_group_ids,
    })
}

pub fn glossary_ids(payload: &GlossaryPayload) -> BTreeSet<String> {
    payload
        .terms
        .iter()
        .map(|term| term.term.trim().to_string())
        .filter(|term| !term.is_empty())
        .collect()
}

pub fn template_ids(payload: &TemplatesPayload) -> BTreeSet<String> {
    payload
        .templates
        .iter()
        .filter(|template| !template.built_in)
        .map(|template| template.id.clone())
        .collect()
}

pub fn organization_ids(payload: &OrganizationPayload) -> BTreeSet<String> {
    payload.groups.iter().map(|group| group.id.clone()).collect()
}

pub fn sync_glossary(
    transport: &dyn Transport,
    key: Option<&[u8; KEY_SIZE]>,
    local: &GlossaryPayload,
    local_hash: &str,
    remote_ref: Option<&BlobRef>,
    known_hash: Option<&str>,
    force_reencrypt: bool,
    now: DateTime<Utc>,
) -> Result<BlobOutcome<GlossaryPayload>, SyncError> {
    sync_blob(
        transport,
        key,
        GLOSSARY_PATH,
        local,
        local_hash,
        remote_ref,
        known_hash,
        force_reencrypt,
        now,
        merge_glossary,
    )
}

pub fn sync_templates(
    transport: &dyn Transport,
    key: Option<&[u8; KEY_SIZE]>,
    local: &TemplatesPayload,
    local_hash: &str,
    remote_ref: Option<&BlobRef>,
    known_hash: Option<&str>,
    force_reencrypt: bool,
    now: DateTime<Utc>,
) -> Result<BlobOutcome<TemplatesPayload>, SyncError> {
    sync_blob(
        transport,
        key,
        TEMPLATES_PATH,
        local,
        local_hash,
        remote_ref,
        known_hash,
        force_reencrypt,
        now,
        merge_templates,
    )
}

pub fn sync_organization(
    transport: &dyn Transport,
    key: Option<&[u8; KEY_SIZE]>,
    local: &OrganizationPayload,
    local_hash: &str,
    remote_ref: Option<&BlobRef>,
    known_hash: Option<&str>,
    force_reencrypt: bool,
    now: DateTime<Utc>,
) -> Result<BlobOutcome<OrganizationPayload>, SyncError> {
    sync_blob(
        transport,
        key,
        ORGANIZATION_PATH,
        local,
        local_hash,
        remote_ref,
        known_hash,
        force_reencrypt,
        now,
        merge_organization,
    )
}

#[allow(clippy::too_many_arguments)]
fn sync_blob<P, F>(
    transport: &dyn Transport,
    key: Option<&[u8; KEY_SIZE]>,
    path: &str,
    local: &P,
    local_hash: &str,
    remote_ref: Option<&BlobRef>,
    known_hash: Option<&str>,
    force_reencrypt: bool,
    now: DateTime<Utc>,
    merge: F,
) -> Result<BlobOutcome<P>, SyncError>
where
    P: Serialize + DeserializeOwned + Clone,
    F: Fn(&P, Option<&P>, bool, bool) -> P,
{
    let remote_exists = remote_ref
        .map(|reference| !reference.path.trim().is_empty())
        .unwrap_or(false);
    let remote_modified =
        remote_exists && known_hash != remote_ref.map(|reference| reference.sha256.as_str());
    let local_modified = known_hash != Some(local_hash);
    let untouched = !local_modified && !remote_modified && remote_exists && !force_reencrypt;

    let mut remote_payload: Option<P> = None;
    if remote_exists && !untouched {
        let reference = remote_ref.expect("remote_exists 时一定有值");
        let blob = transport.get(&reference.path, None)?;
        if blob.status == BlobStatus::Ok {
            if let Some(data) = blob.data.filter(|data| !data.is_empty()) {
                let plain = crypto::decode(&data, key)?;
                remote_payload = Some(serde_json::from_slice(&plain).map_err(|error| {
                    SyncError::new(
                        SyncFailure::CorruptData,
                        format!("{path} 无法解析：{error}"),
                    )
                })?);
            }
        }
    }

    let merged = if untouched {
        local.clone()
    } else {
        merge(local, remote_payload.as_ref(), local_modified, remote_modified)
    };
    let merged_bytes = serde_json::to_vec(&merged)
        .map_err(|error| SyncError::new(SyncFailure::CorruptData, error.to_string()))?;
    let merged_hash = crypto::sha256_hex(&merged_bytes);

    let needs_upload = force_reencrypt
        || !remote_exists
        || remote_ref
            .map(|reference| reference.sha256 != merged_hash)
            .unwrap_or(true);
    let mut reference = remote_ref.cloned();
    if !untouched && needs_upload {
        let encoded = crypto::encode(&merged_bytes, key)
            .map_err(|error| SyncError::new(SyncFailure::CorruptData, error))?;
        transport.put(path, &encoded, "application/octet-stream", None)?;
        reference = Some(BlobRef {
            path: path.to_string(),
            updated_at: now,
            sha256: merged_hash.clone(),
        });
    }

    Ok(BlobOutcome {
        merged,
        merged_hash: merged_hash.clone(),
        reference,
        needs_apply: !untouched && remote_payload.is_some() && merged_hash != local_hash,
        changed: !untouched && (needs_upload || remote_modified),
    })
}

/// 词库合并：删除表取较晚者；同名词条以改动方为准并合并别名/误听写法。
pub fn merge_glossary(
    local: &GlossaryPayload,
    remote: Option<&GlossaryPayload>,
    local_modified: bool,
    remote_modified: bool,
) -> GlossaryPayload {
    let Some(remote) = remote else {
        return local.clone();
    };
    let deleted_ids = merge_deleted(&local.deleted_ids, &remote.deleted_ids);

    let local_map: BTreeMap<&str, &Term> = local
        .terms
        .iter()
        .map(|term| (term.term.as_str(), term))
        .collect();
    let remote_map: BTreeMap<&str, &Term> = remote
        .terms
        .iter()
        .map(|term| (term.term.as_str(), term))
        .collect();
    let ids: BTreeSet<&str> = local_map.keys().chain(remote_map.keys()).copied().collect();

    let local_wins = local_modified && !remote_modified;
    let mut terms = Vec::new();
    for id in ids {
        if deleted_ids.contains_key(id) {
            continue;
        }
        match (local_map.get(id), remote_map.get(id)) {
            (Some(local), None) => terms.push((*local).clone()),
            (None, Some(remote)) => terms.push((*remote).clone()),
            (Some(local), Some(remote)) => {
                let (winner, other) = if local_wins {
                    (*local, *remote)
                } else {
                    (*remote, *local)
                };
                let mut term = winner.clone();
                term.aliases = union(&term.aliases, &other.aliases);
                term.misheard = union(&term.misheard, &other.misheard);
                terms.push(term);
            }
            (None, None) => {}
        }
    }
    GlossaryPayload {
        terms,
        deleted_ids,
    }
}

/// 模板合并：只同步自建模板；同 id 以改动方为准。
pub fn merge_templates(
    local: &TemplatesPayload,
    remote: Option<&TemplatesPayload>,
    local_modified: bool,
    remote_modified: bool,
) -> TemplatesPayload {
    let Some(remote) = remote else {
        return local.clone();
    };
    let deleted_ids = merge_deleted(&local.deleted_ids, &remote.deleted_ids);
    let local_map: BTreeMap<&str, &NoteTemplate> = local
        .templates
        .iter()
        .filter(|template| !template.built_in)
        .map(|template| (template.id.as_str(), template))
        .collect();
    let remote_map: BTreeMap<&str, &NoteTemplate> = remote
        .templates
        .iter()
        .filter(|template| !template.built_in)
        .map(|template| (template.id.as_str(), template))
        .collect();
    let ids: BTreeSet<&str> = local_map.keys().chain(remote_map.keys()).copied().collect();
    let local_wins = local_modified && !remote_modified;

    let mut templates = Vec::new();
    for id in ids {
        if deleted_ids.contains_key(id) {
            continue;
        }
        match (local_map.get(id), remote_map.get(id)) {
            (Some(local), None) => templates.push((*local).clone()),
            (None, Some(remote)) => templates.push((*remote).clone()),
            (Some(local), Some(remote)) => templates.push(if local_wins {
                (*local).clone()
            } else {
                (*remote).clone()
            }),
            (None, None) => {}
        }
    }
    TemplatesPayload {
        templates,
        deleted_ids,
    }
}

/// 组织合并：分组按名字去重，会议条目指向保留下来的分组。
pub fn merge_organization(
    local: &OrganizationPayload,
    remote: Option<&OrganizationPayload>,
    local_modified: bool,
    remote_modified: bool,
) -> OrganizationPayload {
    let Some(remote) = remote else {
        return local.clone();
    };
    let deleted_group_ids = merge_deleted(&local.deleted_group_ids, &remote.deleted_group_ids);

    let local_wins = local_modified && !remote_modified;
    let ordered: Vec<&SessionGroup> = if local_wins {
        local.groups.iter().chain(remote.groups.iter()).collect()
    } else {
        remote.groups.iter().chain(local.groups.iter()).collect()
    };

    let mut groups: Vec<SessionGroup> = Vec::new();
    let mut canonical: BTreeMap<String, String> = BTreeMap::new();
    let mut by_name: BTreeMap<String, String> = BTreeMap::new();
    for group in ordered {
        if deleted_group_ids.contains_key(&group.id) || canonical.contains_key(&group.id) {
            continue;
        }
        let key = group.name.trim().to_lowercase();
        if let Some(existing) = by_name.get(&key) {
            canonical.insert(group.id.clone(), existing.clone());
            continue;
        }
        canonical.insert(group.id.clone(), group.id.clone());
        by_name.insert(key, group.id.clone());
        groups.push(group.clone());
    }
    groups.sort_by(|left, right| left.id.cmp(&right.id));
    let valid: BTreeSet<&str> = groups.iter().map(|group| group.id.as_str()).collect();

    let mut sessions = BTreeMap::new();
    let (first, second) = if local_wins {
        (&remote.sessions, &local.sessions)
    } else {
        (&local.sessions, &remote.sessions)
    };
    for source in [first, second] {
        for (id, entry) in source {
            let mapped = entry
                .group_id
                .as_ref()
                .and_then(|group_id| canonical.get(group_id))
                .filter(|group_id| valid.contains(group_id.as_str()))
                .cloned();
            if mapped.is_none() && !entry.archived {
                sessions.remove(id);
                continue;
            }
            sessions.insert(
                id.clone(),
                OrgEntry {
                    group_id: mapped,
                    archived: entry.archived,
                },
            );
        }
    }

    OrganizationPayload {
        groups,
        sessions,
        deleted_group_ids,
    }
}

fn merge_deleted(
    local: &BTreeMap<String, DateTime<Utc>>,
    remote: &BTreeMap<String, DateTime<Utc>>,
) -> BTreeMap<String, DateTime<Utc>> {
    let mut merged = local.clone();
    for (id, at) in remote {
        match merged.get(id) {
            Some(existing) if existing >= at => {}
            _ => {
                merged.insert(id.clone(), *at);
            }
        }
    }
    merged
}

fn union(left: &[String], right: &[String]) -> Vec<String> {
    let mut merged: Vec<String> = left.to_vec();
    for item in right {
        if !merged.iter().any(|existing| existing == item) {
            merged.push(item.clone());
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn term(text: &str, aliases: &[&str]) -> Term {
        Term {
            term: text.into(),
            aliases: aliases.iter().map(|alias| alias.to_string()).collect(),
            misheard: Vec::new(),
        }
    }

    fn at(seconds: i64) -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000 + seconds, 0).unwrap()
    }

    #[test]
    fn tombstones_mark_disappeared_ids_and_clear_returning_ones() {
        let known: BTreeSet<String> = ["a", "b"].iter().map(|id| id.to_string()).collect();
        let current: BTreeSet<String> = ["b", "c"].iter().map(|id| id.to_string()).collect();
        let deleted = tombstones(&known, &current, &BTreeMap::new(), at(0));
        assert!(deleted.contains_key("a"));
        assert!(!deleted.contains_key("b"));
        assert!(!deleted.contains_key("c"));
    }

    #[test]
    fn glossary_merge_respects_deletions_and_unions_aliases() {
        let local = GlossaryPayload {
            terms: vec![term("会译", &["慧译"])],
            deleted_ids: BTreeMap::new(),
        };
        let remote = GlossaryPayload {
            terms: vec![term("会译", &["汇译"]), term("旧词", &[])],
            deleted_ids: [("旧词".to_string(), at(0))].into_iter().collect(),
        };
        let merged = merge_glossary(&local, Some(&remote), true, false);
        assert_eq!(merged.terms.len(), 1);
        assert_eq!(merged.terms[0].term, "会译");
        assert_eq!(merged.terms[0].aliases, vec!["慧译", "汇译"]);
        assert!(merged.deleted_ids.contains_key("旧词"));
    }

    #[test]
    fn template_merge_skips_builtin_and_deleted() {
        let mine = NoteTemplate {
            id: "my-1".into(),
            name: "周会".into(),
            ..NoteTemplate::default()
        };
        let builtin = NoteTemplate {
            id: "general".into(),
            name: "通用".into(),
            built_in: true,
            ..NoteTemplate::default()
        };
        let local = TemplatesPayload {
            templates: vec![mine.clone(), builtin],
            deleted_ids: BTreeMap::new(),
        };
        let remote = TemplatesPayload {
            templates: vec![
                NoteTemplate {
                    id: "my-2".into(),
                    name: "复盘".into(),
                    ..NoteTemplate::default()
                },
                NoteTemplate {
                    id: "my-1".into(),
                    name: "周会（远端）".into(),
                    ..NoteTemplate::default()
                },
            ],
            deleted_ids: BTreeMap::new(),
        };
        let merged = merge_templates(&local, Some(&remote), true, false);
        assert_eq!(merged.templates.len(), 2);
        let ids = template_ids(&merged);
        assert!(ids.contains("my-1") && ids.contains("my-2"));
        // 本地改动优先。
        let first = merged
            .templates
            .iter()
            .find(|template| template.id == "my-1")
            .unwrap();
        assert_eq!(first.name, "周会");
    }

    #[test]
    fn organization_merge_dedupes_groups_by_name() {
        let local = OrganizationPayload {
            groups: vec![SessionGroup {
                id: "g1".into(),
                name: "项目 A".into(),
            }],
            sessions: [(
                "s1".to_string(),
                OrgEntry {
                    group_id: Some("g1".into()),
                    archived: false,
                },
            )]
            .into_iter()
            .collect(),
            deleted_group_ids: BTreeMap::new(),
        };
        let remote = OrganizationPayload {
            groups: vec![SessionGroup {
                id: "g2".into(),
                name: "项目 a".into(),
            }],
            sessions: [(
                "s2".to_string(),
                OrgEntry {
                    group_id: Some("g2".into()),
                    archived: true,
                },
            )]
            .into_iter()
            .collect(),
            deleted_group_ids: BTreeMap::new(),
        };
        let merged = merge_organization(&local, Some(&remote), false, true);
        // 同名分组只留一个（远端优先），s2 的分组映射到保留的那个。
        assert_eq!(merged.groups.len(), 1);
        assert_eq!(merged.groups[0].id, "g2");
        assert_eq!(merged.sessions["s1"].group_id.as_deref(), Some("g2"));
        assert_eq!(merged.sessions["s2"].group_id.as_deref(), Some("g2"));
        assert!(merged.sessions["s2"].archived);
    }
}
