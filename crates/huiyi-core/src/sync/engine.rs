//! 清单对账：把本机已结束的会议与远端增量双向同步。
//!
//! 流程与参考实现一致：读远端 `manifest.dat`（可带 If-None-Match）→ 逐条对账 →
//! 乐观锁（If-Match）写回清单 → 把这次同步后的样子记到本地 `sync-state.json`。
//! 只用清单里的 sha256 与墓碑判断「本地改过 / 远端改过 / 本地删过」，不改 `session.json`。
//!
//! 本轮范围：会话。词库、模板、分组、声纹库等元数据 blob 与 S3 传输后续接入。

use super::crypto::{self, CryptoError};
use super::metadata::{self, MetadataSync};
use super::models::{E2eeHeader, LocalSyncItem, LocalSyncState, SessionEntry, SyncManifest, SyncSummary};
use super::settings::{SyncSettings, SyncValidationError};
use super::transport::{BlobStatus, PutStatus, SyncFailure, Transport, TransportError};
use crate::codec;
use crate::session::Session;
use chrono::{DateTime, Duration, Utc};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub const MANIFEST_PATH: &str = "manifest.dat";
pub const E2EE_PATH: &str = "meta/e2ee.json";
const MAX_CONFLICT_RETRIES: u32 = 3;
const TOMBSTONE_DAYS: i64 = 90;
/// 两端时间有轻微误差时，2 秒内的先后不当作冲突。
const CLOCK_TOLERANCE_SECONDS: i64 = 2;

/// 同步失败：分类给界面，消息给人看。
#[derive(Debug)]
pub struct SyncError {
    pub failure: SyncFailure,
    pub message: String,
}

impl SyncError {
    pub fn new(failure: SyncFailure, message: impl Into<String>) -> Self {
        Self {
            failure,
            message: message.into(),
        }
    }

    fn corrupt(message: impl Into<String>) -> Self {
        Self::new(SyncFailure::CorruptData, message)
    }
}

impl From<TransportError> for SyncError {
    fn from(error: TransportError) -> Self {
        Self::new(error.failure, error.message)
    }
}

impl From<CryptoError> for SyncError {
    fn from(error: CryptoError) -> Self {
        let failure = match error {
            CryptoError::PassphraseRequired => SyncFailure::PassphraseRequired,
            CryptoError::WrongPassphrase => SyncFailure::WrongPassphrase,
            CryptoError::CorruptData(_) => SyncFailure::CorruptData,
        };
        Self::new(failure, error.to_string())
    }
}

impl std::fmt::Display for SyncError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}", self.message)
    }
}

/// 本地会议读写。实现方通常是 `SessionStore`；测试里换成内存实现。
pub trait SessionSync {
    /// 可同步的会议：已结束、有逐字稿，且不含正在录音的那一场。
    fn sessions(&self) -> Vec<Session>;
    /// 落盘远端拉下来的会议；返回本地是否真的变化。
    fn upsert(&self, session: &Session) -> Result<bool, String>;
    /// 应用远端删除；返回是否真的删掉了本地会议。
    fn remove(&self, id: &str) -> Result<bool, String>;
    /// 正在录音的会议 id，对账时跳过。
    fn live_id(&self) -> Option<String> {
        None
    }
}

/// 本地一个会议的快照：序列化后的字节、哈希、更新时间与开始时间（决定远端路径）。
#[derive(Clone, Debug)]
struct LocalDoc {
    started_at: DateTime<Utc>,
    bytes: Vec<u8>,
    sha256: String,
    updated_at: DateTime<Utc>,
}

/// 同步一次：返回这次上传/下载/删除了多少，以及元数据是否有更新。
pub fn sync(
    settings: &SyncSettings,
    password: &str,
    passphrase: Option<&str>,
    transport: &dyn Transport,
    store: &dyn SessionSync,
    meta: &dyn MetadataSync,
    state_path: &Path,
) -> Result<SyncSummary, SyncError> {
    if let Err(error) = settings.validate(Some(password), passphrase) {
        return Err(SyncError::new(SyncFailure::NotConfigured, error.to_string()));
    }
    let fingerprint = fingerprint(settings);
    let mut state = load_state(state_path);
    if state.remote_fingerprint != fingerprint {
        // 换了远端或加密方式：只重来，不删任何本地数据。
        state = LocalSyncState {
            remote_fingerprint: fingerprint.clone(),
            ..LocalSyncState::default()
        };
    }
    let key = resolve_encryption_key(settings, passphrase, transport)?;

    for attempt in 0..MAX_CONFLICT_RETRIES {
        let now = Utc::now();
        let (mut docs, mut deleted) = capture(store, &state, now);
        let glossary_local = metadata::capture_glossary(meta, &state, now)?;
        let glossary_hash = metadata::payload_hash(&glossary_local)?;
        let templates_local = metadata::capture_templates(meta, &state, now)?;
        let templates_hash = metadata::payload_hash(&templates_local)?;
        let organization_local = metadata::capture_organization(meta, &state, now)?;
        let organization_hash = metadata::payload_hash(&organization_local)?;

        let has_local_diff = has_local_changes(&docs, &state)
            || state.known_glossary_hash.as_deref() != Some(glossary_hash.as_str())
            || state.known_templates_hash.as_deref() != Some(templates_hash.as_str())
            || state.known_org_hash.as_deref() != Some(organization_hash.as_str());

        let etag_to_check = if attempt == 0 {
            state.last_manifest_etag.clone()
        } else {
            None
        };
        let mut blob = transport.get(MANIFEST_PATH, etag_to_check.as_deref())?;
        if blob.status == BlobStatus::NotModified && !has_local_diff {
            state.last_sync_at = Some(now);
            save_state(state_path, &state)?;
            return Ok(SyncSummary {
                skipped_not_modified: true,
                ..SyncSummary::default()
            });
        }
        if blob.status == BlobStatus::NotModified {
            // 本地有改动而远端未变：拿完整清单来合并。
            blob = transport.get(MANIFEST_PATH, None)?;
        }

        let mut force_reencrypt = false;
        let remote_manifest = match blob.status {
            BlobStatus::Ok if blob.data.as_ref().map(|data| !data.is_empty()).unwrap_or(false) => {
                let plain = crypto::decode(blob.data.as_deref().unwrap_or_default(), key.as_ref())?;
                let manifest: SyncManifest = serde_json::from_slice(&plain)
                    .map_err(|error| SyncError::corrupt(format!("清单无法解析：{error}")))?;
                force_reencrypt = key.is_some() && !manifest.encrypted;
                manifest
            }
            _ => SyncManifest {
                encrypted: key.is_some(),
                updated_at: now,
                ..SyncManifest::default()
            },
        };
        let remote_etag = blob.etag.clone();

        let mut next = SyncManifest {
            version: 1,
            updated_at: now,
            encrypted: key.is_some(),
            ..remote_manifest.clone()
        };
        let mut manifest_changed = force_reencrypt || blob.status == BlobStatus::NotFound;
        let mut summary = SyncSummary::default();
        let mut known: BTreeMap<String, LocalSyncItem> = state.known_sessions.clone();
        let live = store.live_id();

        let ids: BTreeSet<String> = docs
            .keys()
            .chain(deleted.keys())
            .chain(remote_manifest.sessions.keys())
            .cloned()
            .collect();

        for id in ids {
            if live.as_deref() == Some(id.as_str()) {
                continue;
            }
            let local = docs.get(&id).cloned();
            let tombstone = deleted.get(&id).copied();
            let remote = remote_manifest.sessions.get(&id).cloned();
            let known_item = state.known_sessions.get(&id);

            let local_modified = local.as_ref().map_or(false, |doc| {
                known_item.map_or(true, |known| known.sha256 != doc.sha256)
            });
            let remote_exists = remote.as_ref().map_or(false, |entry| !entry.deleted);
            let remote_deleted = remote.as_ref().map_or(false, |entry| entry.deleted);
            let remote_modified = remote.as_ref().map_or(false, |entry| {
                !entry.deleted && known_item.map_or(true, |known| known.sha256 != entry.sha256)
            });

            // 1. 本地删过：远端也删；远端更新则把远端版本拉回来。
            if local.is_none() {
                if let Some(tomb) = tombstone {
                    if remote_exists {
                        let entry = remote.expect("remote_exists 时一定有值");
                        if entry.updated_at <= tomb + Duration::seconds(CLOCK_TOLERANCE_SECONDS) {
                            transport.delete(&entry.path)?;
                            next.sessions.insert(
                                id.clone(),
                                SessionEntry {
                                    id: id.clone(),
                                    path: entry.path.clone(),
                                    updated_at: tomb,
                                    sha256: String::new(),
                                    deleted: true,
                                },
                            );
                            manifest_changed = true;
                            summary.deleted_sessions += 1;
                        } else if let Some(doc) =
                            download(transport, key.as_ref(), &entry.path, entry.updated_at, store)?
                        {
                            deleted.remove(&id);
                            known.insert(id.clone(), known_item_of(&doc));
                            docs.insert(id.clone(), doc);
                            summary.downloaded_sessions += 1;
                        }
                    } else if remote.is_none() {
                        next.sessions.insert(
                            id.clone(),
                            SessionEntry {
                                id: id.clone(),
                                path: String::new(),
                                updated_at: tomb,
                                sha256: String::new(),
                                deleted: true,
                            },
                        );
                        manifest_changed = true;
                    }
                    continue;
                }
            }

            // 2. 远端删过。
            if remote_deleted {
                if let Some(doc) = local {
                    let entry = remote.expect("remote_deleted 时一定有值");
                    if local_modified
                        && doc.updated_at > entry.updated_at + Duration::seconds(CLOCK_TOLERANCE_SECONDS)
                    {
                        let path = upload(
                            transport,
                            key.as_ref(),
                            &remote_path(&id, doc.started_at),
                            &doc.bytes,
                        )?;
                        next.sessions.insert(
                            id.clone(),
                            SessionEntry {
                                id: id.clone(),
                                path,
                                updated_at: doc.updated_at,
                                sha256: doc.sha256.clone(),
                                deleted: false,
                            },
                        );
                        manifest_changed = true;
                        summary.uploaded_sessions += 1;
                        known.insert(id.clone(), known_item_of(&doc));
                    } else if store.remove(&id).map_err(SyncError::corrupt)? {
                        docs.remove(&id);
                        deleted.insert(id.clone(), entry.updated_at);
                        known.remove(&id);
                        summary.deleted_sessions += 1;
                    }
                }
                continue;
            }

            // 3. 本地有、远端没有：新会议上传。
            if let Some(doc) = local.clone() {
                if !remote_exists {
                    let path = upload(
                        transport,
                        key.as_ref(),
                        &remote_path(&id, doc.started_at),
                        &doc.bytes,
                    )?;
                    next.sessions.insert(
                        id.clone(),
                        SessionEntry {
                            id: id.clone(),
                            path,
                            updated_at: doc.updated_at,
                            sha256: doc.sha256.clone(),
                            deleted: false,
                        },
                    );
                    manifest_changed = true;
                    summary.uploaded_sessions += 1;
                    known.insert(id.clone(), known_item_of(&doc));
                    continue;
                }

                let entry = remote.expect("remote_exists 时一定有值");
                if entry.sha256 == doc.sha256 {
                    if force_reencrypt {
                        let path = if entry.path.is_empty() {
                            remote_path(&id, doc.started_at)
                        } else {
                            entry.path.clone()
                        };
                        upload(transport, key.as_ref(), &path, &doc.bytes)?;
                        next.sessions.insert(
                            id.clone(),
                            SessionEntry {
                                id: id.clone(),
                                path,
                                updated_at: now,
                                sha256: doc.sha256.clone(),
                                deleted: false,
                            },
                        );
                        manifest_changed = true;
                    }
                    known.insert(id.clone(), known_item_of(&doc));
                    continue;
                }

                if local_modified && !remote_modified {
                    let path = if entry.path.is_empty() {
                        remote_path(&id, doc.started_at)
                    } else {
                        entry.path.clone()
                    };
                    upload(transport, key.as_ref(), &path, &doc.bytes)?;
                    next.sessions.insert(
                        id.clone(),
                        SessionEntry {
                            id: id.clone(),
                            path,
                            updated_at: doc.updated_at,
                            sha256: doc.sha256.clone(),
                            deleted: false,
                        },
                    );
                    manifest_changed = true;
                    summary.uploaded_sessions += 1;
                    known.insert(id.clone(), known_item_of(&doc));
                } else if !local_modified && remote_modified {
                    if let Some(pulled) =
                        download(transport, key.as_ref(), &entry.path, entry.updated_at, store)?
                    {
                        known.insert(id.clone(), known_item_of(&pulled));
                        docs.insert(id.clone(), pulled);
                        summary.downloaded_sessions += 1;
                    }
                } else if doc.updated_at >= entry.updated_at {
                    // 两边都改过：以较新的一份为准（同一秒内本地优先）。
                    let path = if entry.path.is_empty() {
                        remote_path(&id, doc.started_at)
                    } else {
                        entry.path.clone()
                    };
                    upload(transport, key.as_ref(), &path, &doc.bytes)?;
                    next.sessions.insert(
                        id.clone(),
                        SessionEntry {
                            id: id.clone(),
                            path,
                            updated_at: doc.updated_at,
                            sha256: doc.sha256.clone(),
                            deleted: false,
                        },
                    );
                    manifest_changed = true;
                    summary.uploaded_sessions += 1;
                    known.insert(id.clone(), known_item_of(&doc));
                } else if let Some(pulled) =
                    download(transport, key.as_ref(), &entry.path, entry.updated_at, store)?
                {
                    known.insert(id.clone(), known_item_of(&pulled));
                    docs.insert(id.clone(), pulled);
                    summary.downloaded_sessions += 1;
                }
            } else if remote_exists {
                // 4. 远端有、本地没有：新会议下载。
                let entry = remote.expect("remote_exists 时一定有值");
                if let Some(pulled) =
                    download(transport, key.as_ref(), &entry.path, entry.updated_at, store)?
                {
                    known.insert(id.clone(), known_item_of(&pulled));
                    docs.insert(id.clone(), pulled);
                    summary.downloaded_sessions += 1;
                }
            }
        }

        // 清理过期墓碑（90 天）。
        let cutoff = now - Duration::days(TOMBSTONE_DAYS);
        let before = next.sessions.len();
        next.sessions
            .retain(|_, entry| !entry.deleted || entry.updated_at >= cutoff);
        if next.sessions.len() != before {
            manifest_changed = true;
        }

        // 词库、模板、分组：合并后写回本地与远端。
        let glossary = metadata::sync_glossary(
            transport,
            key.as_ref(),
            &glossary_local,
            &glossary_hash,
            remote_manifest.glossary.as_ref(),
            state.known_glossary_hash.as_deref(),
            force_reencrypt,
            now,
        )?;
        if glossary.needs_apply {
            meta.apply_glossary(glossary.merged.terms.clone())
                .map_err(SyncError::corrupt)?;
        }
        if glossary.changed {
            manifest_changed = true;
            summary.updated_metadata = true;
        }
        if glossary.reference.is_some() {
            next.glossary = glossary.reference.clone();
        }

        let templates = metadata::sync_templates(
            transport,
            key.as_ref(),
            &templates_local,
            &templates_hash,
            remote_manifest.templates.as_ref(),
            state.known_templates_hash.as_deref(),
            force_reencrypt,
            now,
        )?;
        if templates.needs_apply {
            meta.apply_templates(templates.merged.templates.clone())
                .map_err(SyncError::corrupt)?;
        }
        if templates.changed {
            manifest_changed = true;
            summary.updated_metadata = true;
        }
        if templates.reference.is_some() {
            next.templates = templates.reference.clone();
        }

        let organization = metadata::sync_organization(
            transport,
            key.as_ref(),
            &organization_local,
            &organization_hash,
            remote_manifest.organization.as_ref(),
            state.known_org_hash.as_deref(),
            force_reencrypt,
            now,
        )?;
        if organization.needs_apply {
            let sessions = organization
                .merged
                .sessions
                .iter()
                .map(|(id, entry)| {
                    (
                        id.clone(),
                        crate::session::OrgSnapshot {
                            group_id: entry.group_id.clone(),
                            archived: entry.archived,
                        },
                    )
                })
                .collect();
            meta.apply_organization(organization.merged.groups.clone(), sessions)
                .map_err(SyncError::corrupt)?;
        }
        if organization.changed {
            manifest_changed = true;
            summary.updated_metadata = true;
        }
        if organization.reference.is_some() {
            next.organization = organization.reference.clone();
        }

        // 写回清单（乐观锁）；被别的设备抢先写了就再来一轮。
        let mut final_etag = remote_etag;
        if manifest_changed {
            let plain = serde_json::to_vec(&next)
                .map_err(|error| SyncError::corrupt(format!("清单无法序列化：{error}")))?;
            let encoded = crypto::encode(&plain, key.as_ref())
                .map_err(|error| SyncError::corrupt(format!("清单压缩失败：{error}")))?;
            let put = transport.put(
                MANIFEST_PATH,
                &encoded,
                "application/octet-stream",
                final_etag.as_deref(),
            )?;
            if put.status == PutStatus::PreconditionFailed {
                huiyi_debug(&format!(
                    "sync: 清单被其他设备抢先写入，重试（{}/{}）",
                    attempt + 1,
                    MAX_CONFLICT_RETRIES
                ));
                continue;
            }
            final_etag = put.etag;
            if final_etag.is_none() {
                final_etag = transport.get(MANIFEST_PATH, None)?.etag;
            }
        }

        state.remote_fingerprint = fingerprint;
        state.last_manifest_etag = final_etag;
        state.last_sync_at = Some(now);
        state.known_sessions = docs
            .iter()
            .map(|(id, doc)| (id.clone(), known_item_of(doc)))
            .collect();
        state.deleted_sessions = prune_tombstones(deleted, now);

        state.known_glossary_hash = Some(glossary.merged_hash);
        state.known_glossary_ids = metadata::glossary_ids(&glossary.merged);
        state.deleted_glossary_ids = prune_tombstones(glossary.merged.deleted_ids, now);

        state.known_templates_hash = Some(templates.merged_hash);
        state.known_template_ids = metadata::template_ids(&templates.merged);
        state.deleted_template_ids = prune_tombstones(templates.merged.deleted_ids, now);

        state.known_org_hash = Some(organization.merged_hash);
        state.known_group_ids = metadata::organization_ids(&organization.merged);
        state.deleted_group_ids = prune_tombstones(organization.merged.deleted_group_ids, now);

        save_state(state_path, &state)?;
        return Ok(summary);
    }

    Err(SyncError::new(
        SyncFailure::ConflictRetryExhausted,
        "清单反复被其他设备改写，稍后再试",
    ))
}

/// 同步用的一次性凭据；口令不落盘，只在这里用。
pub struct SyncCredentials<'a> {
    pub password: &'a str,
    pub passphrase: Option<&'a str>,
}

fn huiyi_debug(message: &str) {
    crate::log::debug(message.to_string());
}

fn fingerprint(settings: &SyncSettings) -> String {
    format!(
        "{}|{}|{}|{}|{}|{}|{}",
        settings.preset,
        settings.normalized_server_url(),
        settings.bucket.trim(),
        settings.effective_region(),
        settings.normalized_folder(),
        settings.username.trim(),
        settings.encrypt_enabled
    )
}

fn known_item_of(doc: &LocalDoc) -> LocalSyncItem {
    LocalSyncItem {
        sha256: doc.sha256.clone(),
        updated_at: doc.updated_at,
    }
}

/// 收集本机可同步的会议，并根据上次记录补出删除墓碑。
fn capture(
    store: &dyn SessionSync,
    state: &LocalSyncState,
    now: DateTime<Utc>,
) -> (BTreeMap<String, LocalDoc>, BTreeMap<String, DateTime<Utc>>) {
    let live = store.live_id();
    let mut docs: BTreeMap<String, LocalDoc> = BTreeMap::new();
    for session in store.sessions() {
        if session.id.is_empty() || session.ended_at.is_none() || session.lines.is_empty() {
            continue;
        }
        if live.as_deref() == Some(session.id.as_str()) {
            continue;
        }
        let Ok(bytes) = serde_json::to_vec(&session) else {
            continue;
        };
        let sha256 = crypto::sha256_hex(&bytes);
        let updated_at = state
            .known_sessions
            .get(&session.id)
            .filter(|known| known.sha256 == sha256)
            .map(|known| known.updated_at)
            .unwrap_or(now);
        docs.insert(
            session.id.clone(),
            LocalDoc {
                started_at: session.started_at,
                bytes,
                sha256,
                updated_at,
            },
        );
    }

    let mut deleted = state.deleted_sessions.clone();
    for known_id in state.known_sessions.keys() {
        if live.as_deref() == Some(known_id.as_str()) {
            continue;
        }
        if !docs.contains_key(known_id) && !deleted.contains_key(known_id) {
            deleted.insert(known_id.clone(), now);
        }
    }
    for id in docs.keys() {
        deleted.remove(id);
    }
    (docs, deleted)
}

fn has_local_changes(docs: &BTreeMap<String, LocalDoc>, state: &LocalSyncState) -> bool {
    if docs.len() != state.known_sessions.len() {
        return true;
    }
    docs.iter().any(|(id, doc)| {
        state
            .known_sessions
            .get(id)
            .map_or(true, |known| known.sha256 != doc.sha256)
    })
}

/// 远端路径按月份分桶，和参考实现一致。
fn remote_path(id: &str, started_at: DateTime<Utc>) -> String {
    format!(
        "sessions/{}/{id}.dat",
        started_at.format("%Y-%m")
    )
}

fn upload(
    transport: &dyn Transport,
    key: Option<&[u8; crypto::KEY_SIZE]>,
    path: &str,
    plain: &[u8],
) -> Result<String, SyncError> {
    let encoded = crypto::encode(plain, key)
        .map_err(|error| SyncError::corrupt(format!("压缩失败：{error}")))?;
    transport.put(path, &encoded, "application/octet-stream", None)?;
    Ok(path.to_string())
}

fn download(
    transport: &dyn Transport,
    key: Option<&[u8; crypto::KEY_SIZE]>,
    path: &str,
    updated_at: DateTime<Utc>,
    store: &dyn SessionSync,
) -> Result<Option<LocalDoc>, SyncError> {
    if path.trim().is_empty() {
        return Ok(None);
    }
    let blob = transport.get(path, None)?;
    if blob.status != BlobStatus::Ok {
        return Ok(None);
    }
    let Some(data) = blob.data.filter(|data| !data.is_empty()) else {
        return Ok(None);
    };
    let plain = crypto::decode(&data, key)?;
    let session: Session = serde_json::from_slice(&plain)
        .map_err(|error| SyncError::corrupt(format!("会议记录无法解析：{error}")))?;
    if session.ended_at.is_none() || session.lines.is_empty() {
        return Ok(None);
    }
    if !store.upsert(&session).map_err(SyncError::corrupt)? {
        return Ok(None);
    }
    let bytes = serde_json::to_vec(&session)
        .map_err(|error| SyncError::corrupt(format!("会议记录无法序列化：{error}")))?;
    let sha256 = crypto::sha256_hex(&bytes);
    Ok(Some(LocalDoc {
        started_at: session.started_at,
        bytes,
        sha256,
        updated_at,
    }))
}

fn prune_tombstones(
    tombstones: BTreeMap<String, DateTime<Utc>>,
    now: DateTime<Utc>,
) -> BTreeMap<String, DateTime<Utc>> {
    let cutoff = now - Duration::days(TOMBSTONE_DAYS);
    tombstones
        .into_iter()
        .filter(|(_, at)| *at >= cutoff)
        .collect()
}

/// 按远端 `meta/e2ee.json` 决定用不用密钥；开启加密但远端还没建头时顺手建好。
fn resolve_encryption_key(
    settings: &SyncSettings,
    passphrase: Option<&str>,
    transport: &dyn Transport,
) -> Result<Option<[u8; crypto::KEY_SIZE]>, SyncError> {
    let passphrase = passphrase.map(str::trim).filter(|value| !value.is_empty());
    let blob = transport.get(E2EE_PATH, None)?;
    if blob.status == BlobStatus::Ok {
        if let Some(data) = blob.data.filter(|data| !data.is_empty()) {
            let header: E2eeHeader = serde_json::from_slice(&data)
                .map_err(|error| SyncError::corrupt(format!("加密头无法解析：{error}")))?;
            if !header.salt.is_empty() && !header.check.is_empty() {
                if !settings.encrypt_enabled {
                    return Err(SyncError::new(
                        SyncFailure::PassphraseRequired,
                        "远端同步目录已加密，请打开端到端加密并填写口令",
                    ));
                }
                let Some(passphrase) = passphrase else {
                    return Err(SyncError::new(
                        SyncFailure::PassphraseRequired,
                        "远端同步目录已加密，请填写同步口令",
                    ));
                };
                let salt = codec::base64_decode(&header.salt)
                    .map_err(|_| SyncError::corrupt("加密头的盐不合法"))?;
                let key = crypto::derive_key(passphrase, &salt)
                    .map_err(|message| SyncError::new(SyncFailure::NotConfigured, message))?;
                if !crypto::verify_key_check(&header.check, &key) {
                    return Err(SyncError::new(
                        SyncFailure::WrongPassphrase,
                        "同步口令不正确",
                    ));
                }
                return Ok(Some(key));
            }
        }
    }

    if !settings.encrypt_enabled {
        return Ok(None);
    }
    let Some(passphrase) = passphrase else {
        return Err(SyncError::new(
            SyncFailure::PassphraseRequired,
            "开启了端到端加密，但还没有填同步口令",
        ));
    };
    let salt = crypto::generate_salt();
    let key = crypto::derive_key(passphrase, &salt)
        .map_err(|message| SyncError::new(SyncFailure::NotConfigured, message))?;
    let header = E2eeHeader {
        version: 1,
        salt: codec::base64_encode(&salt),
        check: crypto::create_key_check(&key),
    };
    let bytes = serde_json::to_vec(&header)
        .map_err(|error| SyncError::corrupt(format!("加密头无法序列化：{error}")))?;
    transport.put(E2EE_PATH, &bytes, "application/json", None)?;
    Ok(Some(key))
}

fn load_state(path: &Path) -> LocalSyncState {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|error| {
            huiyi_debug(&format!("sync: 本地同步状态无法解析，从头开始（{error}）"));
            LocalSyncState::default()
        }),
        Err(_) => LocalSyncState::default(),
    }
}

fn save_state(path: &Path, state: &LocalSyncState) -> Result<(), SyncError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| SyncError::corrupt(format!("无法创建同步状态目录：{error}")))?;
    }
    let json = serde_json::to_string(state)
        .map_err(|error| SyncError::corrupt(format!("同步状态无法序列化：{error}")))?;
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, json)
        .map_err(|error| SyncError::corrupt(format!("同步状态写入失败：{error}")))?;
    std::fs::rename(&temp, path)
        .map_err(|error| SyncError::corrupt(format!("同步状态写入失败：{error}")))?;
    Ok(())
}

/// 校验设置但还没连远端时用；界面「检查连接」会先调它。
pub fn validate_settings(
    settings: &SyncSettings,
    password: Option<&str>,
    passphrase: Option<&str>,
) -> Result<(), SyncValidationError> {
    settings.validate(password, passphrase)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{OrgSnapshot, Session, SessionGroup, TranscriptLine};
    use crate::templates::NoteTemplate;
    use std::sync::Mutex;

    /// 内存版远端：路径 → 字节，带递增 ETag。
    #[derive(Default)]
    struct MemTransport {
        files: Mutex<BTreeMap<String, Vec<u8>>>,
        etags: Mutex<BTreeMap<String, u64>>,
        counter: Mutex<u64>,
    }

    impl MemTransport {
        fn paths(&self) -> Vec<String> {
            self.files.lock().unwrap().keys().cloned().collect()
        }

        fn contains(&self, path: &str) -> bool {
            self.files.lock().unwrap().contains_key(path)
        }
    }

    impl Transport for MemTransport {
        fn test_connection(&self) -> Result<(), TransportError> {
            Ok(())
        }

        fn get(&self, path: &str, if_none_match: Option<&str>) -> Result<super::super::transport::Blob, TransportError> {
            let files = self.files.lock().unwrap();
            let Some(data) = files.get(path) else {
                return Ok(super::super::transport::Blob::not_found());
            };
            let etag = self
                .etags
                .lock()
                .unwrap()
                .get(path)
                .map(|value| format!("\"e{value}\""));
            if let (Some(if_none), Some(etag)) = (if_none_match, etag.as_deref()) {
                if if_none == etag {
                    return Ok(super::super::transport::Blob::not_modified(Some(
                        etag.to_string(),
                    )));
                }
            }
            Ok(super::super::transport::Blob::ok(data.clone(), etag))
        }

        fn put(
            &self,
            path: &str,
            data: &[u8],
            _content_type: &str,
            if_match: Option<&str>,
        ) -> Result<super::super::transport::PutResult, TransportError> {
            let mut etags = self.etags.lock().unwrap();
            let current = etags.get(path).copied();
            if let (Some(if_match), Some(current)) = (if_match, current) {
                if if_match != format!("\"e{current}\"") {
                    return Ok(super::super::transport::PutResult {
                        status: PutStatus::PreconditionFailed,
                        etag: None,
                    });
                }
            }
            let mut counter = self.counter.lock().unwrap();
            *counter += 1;
            let next = *counter;
            etags.insert(path.to_string(), next);
            self.files
                .lock()
                .unwrap()
                .insert(path.to_string(), data.to_vec());
            Ok(super::super::transport::PutResult {
                status: PutStatus::Ok,
                etag: Some(format!("\"e{next}\"")),
            })
        }

        fn delete(&self, path: &str) -> Result<(), TransportError> {
            self.files.lock().unwrap().remove(path);
            self.etags.lock().unwrap().remove(path);
            Ok(())
        }

        fn ensure_directory(&self, _dir: &str) -> Result<(), TransportError> {
            Ok(())
        }
    }

    /// 内存版本地会议库。
    #[derive(Default)]
    struct MemStore {
        sessions: Mutex<BTreeMap<String, Session>>,
    }

    impl MemStore {
        fn add(&self, session: Session) {
            self.sessions
                .lock()
                .unwrap()
                .insert(session.id.clone(), session);
        }

        fn remove_local(&self, id: &str) {
            self.sessions.lock().unwrap().remove(id);
        }

        fn get(&self, id: &str) -> Option<Session> {
            self.sessions.lock().unwrap().get(id).cloned()
        }

        fn len(&self) -> usize {
            self.sessions.lock().unwrap().len()
        }
    }

    impl SessionSync for MemStore {
        fn sessions(&self) -> Vec<Session> {
            self.sessions.lock().unwrap().values().cloned().collect()
        }

        fn upsert(&self, session: &Session) -> Result<bool, String> {
            let mut sessions = self.sessions.lock().unwrap();
            let changed = sessions
                .get(&session.id)
                .map(|existing| {
                    serde_json::to_vec(existing).ok() != serde_json::to_vec(session).ok()
                })
                .unwrap_or(true);
            sessions.insert(session.id.clone(), session.clone());
            Ok(changed)
        }

        fn remove(&self, id: &str) -> Result<bool, String> {
            Ok(self.sessions.lock().unwrap().remove(id).is_some())
        }
    }

    fn session(id: &str, title: &str) -> Session {
        let started = DateTime::parse_from_rfc3339("2026-12-10T02:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let mut session = Session::new(id, title, started);
        session.ended_at = Some(started + Duration::minutes(30));
        session.lines = vec![TranscriptLine {
            id: format!("{id}-1"),
            t: 3.0,
            src: "先对齐一下发布日期。".into(),
            src_lang: "zh".into(),
            dst_lang: "en".into(),
            ..TranscriptLine::default()
        }];
        session
    }

    fn settings() -> SyncSettings {
        SyncSettings {
            enabled: true,
            preset: "custom".into(),
            server_url: "https://dav.example.com/dav".into(),
            username: "me".into(),
            remote_folder: "HuiYiSync".into(),
            ..SyncSettings::default()
        }
    }

    fn state_path(dir: &tempfile::TempDir) -> std::path::PathBuf {
        dir.path().join("sync-state.json")
    }

    /// 内存版元数据：词库、模板与分组。
    #[derive(Default)]
    struct MemMeta {
        glossary: Mutex<Vec<crate::glossary::Term>>,
        templates: Mutex<Vec<NoteTemplate>>,
        groups: Mutex<Vec<SessionGroup>>,
    }

    impl MetadataSync for MemMeta {
        fn glossary_terms(&self) -> Vec<crate::glossary::Term> {
            self.glossary.lock().unwrap().clone()
        }

        fn apply_glossary(&self, terms: Vec<crate::glossary::Term>) -> Result<(), String> {
            *self.glossary.lock().unwrap() = terms;
            Ok(())
        }

        fn custom_templates(&self) -> Vec<NoteTemplate> {
            self.templates.lock().unwrap().clone()
        }

        fn apply_templates(&self, templates: Vec<NoteTemplate>) -> Result<(), String> {
            *self.templates.lock().unwrap() = templates;
            Ok(())
        }

        fn organization(&self) -> (Vec<SessionGroup>, BTreeMap<String, OrgSnapshot>) {
            (self.groups.lock().unwrap().clone(), BTreeMap::new())
        }

        fn apply_organization(
            &self,
            groups: Vec<SessionGroup>,
            _sessions: BTreeMap<String, OrgSnapshot>,
        ) -> Result<(), String> {
            *self.groups.lock().unwrap() = groups;
            Ok(())
        }
    }

    /// 会话测试只关心会议本身，元数据用空的即可。
    fn sync(
        settings: &SyncSettings,
        password: &str,
        passphrase: Option<&str>,
        transport: &MemTransport,
        store: &MemStore,
        state: &std::path::Path,
    ) -> Result<SyncSummary, SyncError> {
        super::sync(
            settings,
            password,
            passphrase,
            transport,
            store,
            &MemMeta::default(),
            state,
        )
    }

    #[test]
    fn first_sync_uploads_then_skips_when_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let transport = MemTransport::default();
        let store = MemStore::default();
        store.add(session("s1", "第一次会议"));

        let summary = sync(
            &settings(),
            "pass",
            None,
            &transport,
            &store,
            &state_path(&dir),
        )
        .unwrap();
        assert_eq!(summary.uploaded_sessions, 1);
        assert_eq!(summary.downloaded_sessions, 0);
        assert!(transport.contains("manifest.dat"));
        assert!(transport.contains("sessions/2026-12/s1.dat"));
        assert!(state_path(&dir).exists());

        let again = sync(
            &settings(),
            "pass",
            None,
            &transport,
            &store,
            &state_path(&dir),
        )
        .unwrap();
        assert!(again.skipped_not_modified);
        assert_eq!(again.uploaded_sessions, 0);
    }

    #[test]
    fn second_device_downloads_sessions() {
        let dir_one = tempfile::tempdir().unwrap();
        let dir_two = tempfile::tempdir().unwrap();
        let transport = MemTransport::default();
        let store_one = MemStore::default();
        store_one.add(session("s1", "第一次会议"));
        sync(&settings(), "pass", None, &transport, &store_one, &state_path(&dir_one)).unwrap();

        let store_two = MemStore::default();
        let summary = sync(
            &settings(),
            "pass",
            None,
            &transport,
            &store_two,
            &state_path(&dir_two),
        )
        .unwrap();
        assert_eq!(summary.downloaded_sessions, 1);
        assert_eq!(store_two.len(), 1);
        assert_eq!(store_two.get("s1").unwrap().title, "第一次会议");
    }

    #[test]
    fn local_delete_propagates_to_remote_and_other_devices() {
        let dir_one = tempfile::tempdir().unwrap();
        let dir_two = tempfile::tempdir().unwrap();
        let transport = MemTransport::default();
        let store_one = MemStore::default();
        store_one.add(session("s1", "要删掉的会议"));
        sync(&settings(), "pass", None, &transport, &store_one, &state_path(&dir_one)).unwrap();

        let store_two = MemStore::default();
        sync(&settings(), "pass", None, &transport, &store_two, &state_path(&dir_two)).unwrap();
        assert_eq!(store_two.len(), 1);

        store_one.remove_local("s1");
        let summary = sync(
            &settings(),
            "pass",
            None,
            &transport,
            &store_one,
            &state_path(&dir_one),
        )
        .unwrap();
        assert_eq!(summary.deleted_sessions, 1);

        let pull = sync(
            &settings(),
            "pass",
            None,
            &transport,
            &store_two,
            &state_path(&dir_two),
        )
        .unwrap();
        assert_eq!(pull.deleted_sessions, 1);
        assert_eq!(store_two.len(), 0);
    }

    #[test]
    fn remote_delete_removes_local_copy() {
        let dir_one = tempfile::tempdir().unwrap();
        let dir_two = tempfile::tempdir().unwrap();
        let transport = MemTransport::default();
        let store_one = MemStore::default();
        store_one.add(session("s1", "远端会删掉的会议"));
        store_one.add(session("s2", "留下的会议"));
        sync(&settings(), "pass", None, &transport, &store_one, &state_path(&dir_one)).unwrap();

        let store_two = MemStore::default();
        sync(&settings(), "pass", None, &transport, &store_two, &state_path(&dir_two)).unwrap();
        assert_eq!(store_two.len(), 2);

        // 远端删掉 s1（另一台设备删除后同步），第二台机器再同步时跟着删。
        store_one.remove_local("s1");
        sync(&settings(), "pass", None, &transport, &store_one, &state_path(&dir_one)).unwrap();
        let summary = sync(
            &settings(),
            "pass",
            None,
            &transport,
            &store_two,
            &state_path(&dir_two),
        )
        .unwrap();
        assert_eq!(summary.deleted_sessions, 1);
        assert_eq!(store_two.len(), 1);
        assert!(store_two.get("s2").is_some());
    }

    #[test]
    fn encrypted_sync_round_trips_and_rejects_wrong_passphrase() {
        let dir_one = tempfile::tempdir().unwrap();
        let dir_two = tempfile::tempdir().unwrap();
        let transport = MemTransport::default();
        let store_one = MemStore::default();
        store_one.add(session("s1", "加密会议"));

        let encrypted = SyncSettings {
            encrypt_enabled: true,
            ..settings()
        };
        sync(
            &encrypted,
            "pass",
            Some("同步口令"),
            &transport,
            &store_one,
            &state_path(&dir_one),
        )
        .unwrap();
        assert!(transport.contains(E2EE_PATH));
        assert!(transport.contains("manifest.dat"));

        let store_two = MemStore::default();
        let wrong = sync(
            &encrypted,
            "pass",
            Some("错误口令"),
            &transport,
            &store_two,
            &state_path(&dir_two),
        )
        .unwrap_err();
        assert_eq!(wrong.failure, SyncFailure::WrongPassphrase);
        assert_eq!(store_two.len(), 0);

        let missing = sync(
            &encrypted,
            "pass",
            None,
            &transport,
            &store_two,
            &state_path(&dir_two),
        )
        .unwrap_err();
        // 设置校验会先拦住：开了加密却没填口令。
        assert_eq!(missing.failure, SyncFailure::NotConfigured);

        let summary = sync(
            &encrypted,
            "pass",
            Some("同步口令"),
            &transport,
            &store_two,
            &state_path(&dir_two),
        )
        .unwrap();
        assert_eq!(summary.downloaded_sessions, 1);
        assert_eq!(store_two.get("s1").unwrap().title, "加密会议");
    }

    #[test]
    fn encrypted_remote_denies_plain_clients() {
        let dir_one = tempfile::tempdir().unwrap();
        let dir_two = tempfile::tempdir().unwrap();
        let transport = MemTransport::default();
        let store_one = MemStore::default();
        store_one.add(session("s1", "加密会议"));
        let encrypted = SyncSettings {
            encrypt_enabled: true,
            ..settings()
        };
        sync(
            &encrypted,
            "pass",
            Some("同步口令"),
            &transport,
            &store_one,
            &state_path(&dir_one),
        )
        .unwrap();

        let store_two = MemStore::default();
        let error = sync(
            &settings(),
            "pass",
            None,
            &transport,
            &store_two,
            &state_path(&dir_two),
        )
        .unwrap_err();
        assert_eq!(error.failure, SyncFailure::PassphraseRequired);
    }

    #[test]
    fn incomplete_settings_are_rejected_before_network() {
        let dir = tempfile::tempdir().unwrap();
        let transport = MemTransport::default();
        let store = MemStore::default();
        let settings = SyncSettings {
            username: String::new(),
            ..settings()
        };
        let error = sync(&settings, "", None, &transport, &store, &state_path(&dir)).unwrap_err();
        assert_eq!(error.failure, SyncFailure::NotConfigured);
        assert!(transport.paths().is_empty());
    }

    #[test]
    fn metadata_blobs_reach_the_other_device() {
        let dir_one = tempfile::tempdir().unwrap();
        let dir_two = tempfile::tempdir().unwrap();
        let transport = MemTransport::default();

        let store_one = MemStore::default();
        store_one.add(session("s1", "带词库的会议"));
        let meta_one = MemMeta::default();
        meta_one
            .glossary
            .lock()
            .unwrap()
            .push(crate::glossary::Term {
                term: "会译".into(),
                aliases: vec!["汇译".into()],
                misheard: Vec::new(),
            });
        meta_one.templates.lock().unwrap().push(NoteTemplate {
            id: "my-1".into(),
            name: "周会".into(),
            built_in: false,
            ..NoteTemplate::default()
        });
        meta_one.groups.lock().unwrap().push(SessionGroup {
            id: "g1".into(),
            name: "项目 A".into(),
        });

        let first = super::sync(
            &settings(),
            "pass",
            None,
            &transport,
            &store_one,
            &meta_one,
            &state_path(&dir_one),
        )
        .unwrap();
        assert!(first.updated_metadata);
        assert!(transport.contains("meta/glossary.dat"));
        assert!(transport.contains("meta/templates.dat"));
        assert!(transport.contains("meta/organization.dat"));

        // 第二台设备：会议与元数据都该拉下来。
        let store_two = MemStore::default();
        let meta_two = MemMeta::default();
        let second = super::sync(
            &settings(),
            "pass",
            None,
            &transport,
            &store_two,
            &meta_two,
            &state_path(&dir_two),
        )
        .unwrap();
        assert_eq!(second.downloaded_sessions, 1);
        assert!(second.updated_metadata);
        assert_eq!(meta_two.glossary.lock().unwrap()[0].term, "会译");
        assert_eq!(meta_two.templates.lock().unwrap()[0].name, "周会");
        assert_eq!(meta_two.groups.lock().unwrap()[0].name, "项目 A");

        // 再同步一次应无变化。
        let third = super::sync(
            &settings(),
            "pass",
            None,
            &transport,
            &store_two,
            &meta_two,
            &state_path(&dir_two),
        )
        .unwrap();
        assert!(third.skipped_not_modified || !third.updated_metadata);
    }
}
