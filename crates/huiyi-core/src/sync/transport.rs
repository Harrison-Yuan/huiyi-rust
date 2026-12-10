//! 同步传输层：抽象出 `Transport`，先实现 WebDAV（坚果云 / NAS / Nextcloud / Alist），
//! S3 兼容存储后续补上。
//!
//! 处理各家 WebDAV 的小毛病：未加引号的 ETag、幂等 MKCOL（201/405 都算成功）、
//! 逐级创建父目录避免 409。

use super::settings::SyncBackendKind;
use serde::Serialize;
use std::collections::HashSet;
use std::sync::Mutex;
use std::time::Duration;

const TIMEOUT_SECONDS: u64 = 25;

/// 同步失败的分类；界面按它给不同提示，避免把「密码错」说成「网络错」。
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SyncFailure {
    None,
    NotConfigured,
    AuthFailed,
    BucketNotFound,
    NetworkError,
    RateLimited,
    ServerError,
    ConflictRetryExhausted,
    PassphraseRequired,
    WrongPassphrase,
    CorruptData,
}

#[derive(Clone, Debug)]
pub struct TransportError {
    pub failure: SyncFailure,
    pub message: String,
    pub status: Option<u16>,
}

impl TransportError {
    pub fn new(failure: SyncFailure, message: impl Into<String>) -> Self {
        Self {
            failure,
            message: message.into(),
            status: None,
        }
    }

    fn with_status(failure: SyncFailure, message: impl Into<String>, status: u16) -> Self {
        Self {
            failure,
            message: message.into(),
            status: Some(status),
        }
    }
}

impl std::fmt::Display for TransportError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}", self.message)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlobStatus {
    Ok,
    NotModified,
    NotFound,
}

#[derive(Clone, Debug)]
pub struct Blob {
    pub status: BlobStatus,
    pub data: Option<Vec<u8>>,
    pub etag: Option<String>,
}

impl Blob {
    pub fn not_found() -> Self {
        Self {
            status: BlobStatus::NotFound,
            data: None,
            etag: None,
        }
    }

    pub fn not_modified(etag: Option<String>) -> Self {
        Self {
            status: BlobStatus::NotModified,
            data: None,
            etag,
        }
    }

    pub fn ok(data: Vec<u8>, etag: Option<String>) -> Self {
        Self {
            status: BlobStatus::Ok,
            data: Some(data),
            etag,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PutStatus {
    Ok,
    PreconditionFailed,
}

#[derive(Clone, Debug)]
pub struct PutResult {
    pub status: PutStatus,
    pub etag: Option<String>,
}

/// 一个远端存储。相对路径都以同步目录为根，例如 `manifest.dat`、`meta/glossary.dat`。
pub trait Transport {
    fn test_connection(&self) -> Result<(), TransportError>;
    fn get(&self, path: &str, if_none_match: Option<&str>) -> Result<Blob, TransportError>;
    fn put(
        &self,
        path: &str,
        data: &[u8],
        content_type: &str,
        if_match: Option<&str>,
    ) -> Result<PutResult, TransportError>;
    fn delete(&self, path: &str) -> Result<(), TransportError>;
    fn ensure_directory(&self, dir: &str) -> Result<(), TransportError>;
}

/// WebDAV 传输；Basic 认证，同步目录之外的路径一律不碰。
pub struct WebDavTransport {
    http: reqwest::blocking::Client,
    base: reqwest::Url,
    root_folder: String,
    authorization: String,
    known_dirs: Mutex<HashSet<String>>,
}

impl WebDavTransport {
    pub fn new(
        server_url: &str,
        remote_folder: &str,
        username: &str,
        password: &str,
    ) -> Result<Self, TransportError> {
        let base = normalize_base(server_url)?;
        let root_folder = normalize_folder(remote_folder);
        let http = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(TIMEOUT_SECONDS))
            .user_agent("HuiYi-Sync/1.0")
            .build()
            .map_err(|error| TransportError::new(SyncFailure::NetworkError, error.to_string()))?;
        let authorization = format!(
            "Basic {}",
            crate::codec::base64_encode(format!("{username}:{password}").as_bytes())
        );
        Ok(Self {
            http,
            base,
            root_folder,
            authorization,
            known_dirs: Mutex::new(HashSet::new()),
        })
    }

    /// 按后端类型构造传输；WebDAV 之外的先报未实现。
    pub fn for_backend(
        kind: SyncBackendKind,
        server_url: &str,
        remote_folder: &str,
        username: &str,
        secret: &str,
    ) -> Result<Self, TransportError> {
        match kind {
            SyncBackendKind::WebDav => {
                Self::new(server_url, remote_folder, username, secret)
            }
            SyncBackendKind::S3 => Err(TransportError::new(
                SyncFailure::NotConfigured,
                "S3 同步还没有接入",
            )),
        }
    }

    fn url_for(&self, relative: &str, is_directory: bool) -> Result<reqwest::Url, TransportError> {
        let relative = relative.trim().replace('\\', "/");
        let relative = relative.trim_matches('/');
        let combined = if relative.is_empty() {
            self.root_folder.clone()
        } else {
            format!("{}/{}", self.root_folder, relative)
        };
        let mut encoded = combined
            .split('/')
            .filter(|segment| !segment.is_empty())
            .map(percent_encode)
            .collect::<Vec<_>>()
            .join("/");
        if is_directory && !encoded.ends_with('/') {
            encoded.push('/');
        }
        self.base.join(&encoded).map_err(|error| {
            TransportError::new(SyncFailure::NotConfigured, format!("地址不合法：{error}"))
        })
    }

    fn send(
        &self,
        request: reqwest::blocking::RequestBuilder,
        allowed: &[u16],
    ) -> Result<reqwest::blocking::Response, TransportError> {
        let response = request
            .header(reqwest::header::AUTHORIZATION, &self.authorization)
            .send()
            .map_err(|error| {
                TransportError::new(SyncFailure::NetworkError, format!("网络错误：{error}"))
            })?;
        let status = response.status().as_u16();
        if status < 400 || allowed.contains(&status) {
            return Ok(response);
        }
        Err(match status {
            401 | 403 => TransportError::with_status(
                SyncFailure::AuthFailed,
                format!("WebDAV 认证失败（{status}）"),
                status,
            ),
            429 | 503 => TransportError::with_status(
                SyncFailure::RateLimited,
                format!("WebDAV 限流（{status}）"),
                status,
            ),
            _ => TransportError::with_status(
                SyncFailure::ServerError,
                format!("WebDAV 错误（{status}）"),
                status,
            ),
        })
    }

    fn ensure_single_dir(&self, relative: &str) -> Result<(), TransportError> {
        if let Ok(known) = self.known_dirs.lock() {
            if known.contains(relative) {
                return Ok(());
            }
        }
        let url = self.url_for(relative, true)?;
        let request = self
            .http
            .request(reqwest::Method::from_bytes(b"MKCOL").expect("MKCOL 合法"), url);
        let _ = self.send(request, &[200, 201, 204, 301, 302, 405])?;
        if let Ok(mut known) = self.known_dirs.lock() {
            known.insert(relative.to_string());
        }
        Ok(())
    }
}

impl Transport for WebDavTransport {
    fn test_connection(&self) -> Result<(), TransportError> {
        let request = self
            .http
            .request(
                reqwest::Method::from_bytes(b"PROPFIND").expect("PROPFIND 合法"),
                self.base.clone(),
            )
            .header("Depth", "0");
        // 少数服务器不支持 PROPFIND（405），照样允许；认证失败与限流会在这里报出来。
        let _ = self.send(request, &[405])?;
        self.ensure_directory("")
    }

    fn get(&self, path: &str, if_none_match: Option<&str>) -> Result<Blob, TransportError> {
        let url = self.url_for(path, false)?;
        let mut request = self.http.get(url);
        if let Some(etag) = if_none_match.filter(|value| !value.is_empty()) {
            request = request.header("If-None-Match", etag);
        }
        let response = self.send(request, &[200, 304, 404])?;
        let status = response.status().as_u16();
        let etag = raw_etag(&response);
        if status == 404 {
            return Ok(Blob::not_found());
        }
        if status == 304 {
            return Ok(Blob::not_modified(etag.or_else(|| if_none_match.map(str::to_string))));
        }
        let data = response
            .bytes()
            .map_err(|error| {
                TransportError::new(SyncFailure::NetworkError, format!("读取失败：{error}"))
            })?
            .to_vec();
        Ok(Blob::ok(data, etag))
    }

    fn put(
        &self,
        path: &str,
        data: &[u8],
        content_type: &str,
        if_match: Option<&str>,
    ) -> Result<PutResult, TransportError> {
        if let Some((parent, _)) = path.rsplit_once('/') {
            self.ensure_directory(parent)?;
        } else {
            self.ensure_directory("")?;
        }
        let url = self.url_for(path, false)?;
        let mut request = self
            .http
            .put(url)
            .header(reqwest::header::CONTENT_TYPE, content_type)
            .body(data.to_vec());
        if let Some(etag) = if_match.filter(|value| !value.is_empty()) {
            request = request.header("If-Match", etag);
        }
        let response = self.send(request, &[200, 201, 204, 412])?;
        if response.status().as_u16() == 412 {
            return Ok(PutResult {
                status: PutStatus::PreconditionFailed,
                etag: None,
            });
        }
        Ok(PutResult {
            status: PutStatus::Ok,
            etag: raw_etag(&response),
        })
    }

    fn delete(&self, path: &str) -> Result<(), TransportError> {
        let url = self.url_for(path, false)?;
        let request = self.http.delete(url);
        let _ = self.send(request, &[200, 204, 404])?;
        Ok(())
    }

    fn ensure_directory(&self, dir: &str) -> Result<(), TransportError> {
        self.ensure_single_dir("")?;
        let clean = dir.trim().replace('\\', "/");
        let mut current = String::new();
        for segment in clean.split('/').filter(|segment| !segment.is_empty()) {
            if !current.is_empty() {
                current.push('/');
            }
            current.push_str(segment);
            self.ensure_single_dir(&current)?;
        }
        Ok(())
    }
}

fn normalize_base(server_url: &str) -> Result<reqwest::Url, TransportError> {
    let raw = server_url.trim();
    if raw.is_empty() {
        return Err(TransportError::new(
            SyncFailure::NotConfigured,
            "还没有填 WebDAV 地址",
        ));
    }
    let with_slash = if raw.ends_with('/') {
        raw.to_string()
    } else {
        format!("{raw}/")
    };
    match reqwest::Url::parse(&with_slash) {
        Ok(url) if matches!(url.scheme(), "http" | "https") => Ok(url),
        _ => Err(TransportError::new(
            SyncFailure::NotConfigured,
            "WebDAV 地址不合法",
        )),
    }
}

fn normalize_folder(folder: &str) -> String {
    let segments: Vec<String> = folder
        .trim()
        .replace('\\', "/")
        .split('/')
        .filter(|part| !part.is_empty() && *part != "." && *part != "..")
        .map(str::to_string)
        .collect();
    if segments.is_empty() {
        "HuiYiSync".into()
    } else {
        segments.join("/")
    }
}

/// 路径段百分号编码：保留 RFC 3986 的非保留字符。
fn percent_encode(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        let unreserved = byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'.' | b'_' | b'~');
        if unreserved {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// 坚果云等返回未加引号的 ETag，这里直接取原始字符串。
fn raw_etag(response: &reqwest::blocking::Response) -> Option<String> {
    response
        .headers()
        .get("etag")
        .and_then(|value| value.to_str().ok())
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn transport() -> WebDavTransport {
        WebDavTransport::new(
            "https://dav.jianguoyun.com/dav",
            " HuiYi//sync/../ ",
            "me@example.com",
            "pass",
        )
        .unwrap()
    }

    #[test]
    fn builds_urls_under_the_sync_folder() {
        let transport = transport();
        assert_eq!(transport.root_folder, "HuiYi/sync");
        assert_eq!(
            transport.url_for("manifest.dat", false).unwrap().as_str(),
            "https://dav.jianguoyun.com/dav/HuiYi/sync/manifest.dat"
        );
        assert_eq!(
            transport.url_for("meta/glossary.dat", false).unwrap().as_str(),
            "https://dav.jianguoyun.com/dav/HuiYi/sync/meta/glossary.dat"
        );
        assert_eq!(
            transport.url_for("", true).unwrap().as_str(),
            "https://dav.jianguoyun.com/dav/HuiYi/sync/"
        );
    }

    #[test]
    fn encodes_unsafe_path_segments() {
        let transport = transport();
        let url = transport
            .url_for("sessions/2026 12 10/session-1.dat", false)
            .unwrap();
        assert_eq!(
            url.as_str(),
            "https://dav.jianguoyun.com/dav/HuiYi/sync/sessions/2026%2012%2010/session-1.dat"
        );
    }

    #[test]
    fn rejects_invalid_base_urls() {
        assert!(WebDavTransport::new("", "sync", "u", "p").is_err());
        assert!(WebDavTransport::new("ftp://example.com/dav", "sync", "u", "p").is_err());
        assert!(WebDavTransport::new("not a url", "sync", "u", "p").is_err());
    }

    #[test]
    fn empty_folder_falls_back_to_default() {
        assert_eq!(normalize_folder("   "), "HuiYiSync");
        assert_eq!(normalize_folder("/a//b/"), "a/b");
    }
}
