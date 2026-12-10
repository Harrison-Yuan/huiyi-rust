//! S3 兼容对象存储传输：AWS Signature V4（`AWS4-HMAC-SHA256`）。
//!
//! 同一套签名覆盖阿里云 OSS、腾讯云 COS、Cloudflare R2、AWS S3、MinIO。
//! 只签 `host`、`x-amz-content-sha256`、`x-amz-date` 三个头，避免 OSS / COS 拒收陌生的 `x-amz-*`。
//! 对象存储没有目录概念，`ensure_directory` 什么也不做。

use super::transport::{Blob, PutResult, PutStatus, SyncFailure, Transport, TransportError};
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use std::time::Duration;

const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
const SIGNED_HEADERS: &str = "host;x-amz-content-sha256;x-amz-date";
const TIMEOUT_SECONDS: u64 = 25;

type HmacSha256 = Hmac<Sha256>;

pub struct S3Transport {
    http: reqwest::blocking::Client,
    endpoint: reqwest::Url,
    bucket: String,
    region: String,
    prefix: String,
    access_key: String,
    secret_key: String,
    path_style: bool,
}

impl S3Transport {
    pub fn new(
        endpoint_url: &str,
        bucket: &str,
        region: &str,
        prefix: &str,
        access_key: &str,
        secret_key: &str,
        path_style: bool,
    ) -> Result<Self, TransportError> {
        let endpoint = reqwest::Url::parse(endpoint_url.trim().trim_end_matches('/'))
            .ok()
            .filter(|url| matches!(url.scheme(), "http" | "https"))
            .ok_or_else(|| {
                TransportError::new(SyncFailure::NotConfigured, "S3 Endpoint 不合法")
            })?;
        let bucket = bucket.trim().trim_matches('/').to_string();
        if bucket.is_empty() {
            return Err(TransportError::new(
                SyncFailure::NotConfigured,
                "还没有填 Bucket",
            ));
        }
        let host = endpoint.host_str().unwrap_or("").to_ascii_lowercase();
        // 本机 / IP 端点只能用 path-style，否则子域名拼不出来。
        let path_style = path_style || host == "localhost" || host.parse::<std::net::IpAddr>().is_ok();
        let http = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(TIMEOUT_SECONDS))
            .user_agent("HuiYi-Sync/1.0")
            .build()
            .map_err(|error| TransportError::new(SyncFailure::NetworkError, error.to_string()))?;
        Ok(Self {
            http,
            endpoint,
            region: if region.trim().is_empty() {
                "us-east-1".into()
            } else {
                region.trim().to_string()
            },
            prefix: prefix.trim().replace('\\', "/").trim_matches('/').to_string(),
            bucket,
            access_key: access_key.trim().to_string(),
            secret_key: secret_key.trim().to_string(),
            path_style,
        })
    }

    fn key(&self, relative: &str) -> String {
        let clean = relative.trim().replace('\\', "/");
        let clean = clean.trim_matches('/');
        if self.prefix.is_empty() {
            clean.to_string()
        } else if clean.is_empty() {
            self.prefix.clone()
        } else {
            format!("{}/{}", self.prefix, clean)
        }
    }

    /// 请求地址、用于签名的 canonical URI 与 Host 头。
    fn target(&self, object_key: Option<&str>) -> Result<(reqwest::Url, String, String), TransportError> {
        let scheme = self.endpoint.scheme();
        let base_host = self
            .endpoint
            .host_str()
            .ok_or_else(|| TransportError::new(SyncFailure::NotConfigured, "S3 Endpoint 缺少主机名"))?;
        let already_has_bucket = base_host
            .to_ascii_lowercase()
            .starts_with(&format!("{}.", self.bucket.to_ascii_lowercase()));
        let host = if self.path_style || already_has_bucket {
            base_host.to_string()
        } else {
            format!("{}.{}", self.bucket, base_host)
        };
        let host_header = match self.endpoint.port() {
            Some(port) => format!("{host}:{port}"),
            None => host.clone(),
        };

        let key = object_key.unwrap_or("").trim_matches('/');
        let canonical_uri = if self.path_style {
            if key.is_empty() {
                format!("/{}", encode_segment(&self.bucket))
            } else {
                format!("/{}/{}", encode_segment(&self.bucket), encode_path(key))
            }
        } else if key.is_empty() {
            "/".to_string()
        } else {
            format!("/{}", encode_path(key))
        };
        let url = reqwest::Url::parse(&format!("{scheme}://{host_header}{canonical_uri}"))
            .map_err(|error| TransportError::new(SyncFailure::NotConfigured, error.to_string()))?;
        Ok((url, canonical_uri, host_header))
    }

    /// 算签名；返回 `x-amz-date` 与 `Authorization` 头。
    fn sign(
        &self,
        method: &str,
        canonical_uri: &str,
        host_header: &str,
        payload_hash: &str,
        now: DateTime<Utc>,
    ) -> (String, String) {
        let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
        let date_stamp = now.format("%Y%m%d").to_string();
        let canonical_headers = format!(
            "host:{host_header}\nx-amz-content-sha256:{payload_hash}\nx-amz-date:{amz_date}\n"
        );
        let canonical_request = format!(
            "{method}\n{canonical_uri}\n\n{canonical_headers}\n{SIGNED_HEADERS}\n{payload_hash}"
        );
        let scope = format!("{date_stamp}/{}/s3/aws4_request", self.region);
        let string_to_sign = format!(
            "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
            sha256_hex(canonical_request.as_bytes())
        );
        let signing_key = derive_signing_key(&self.secret_key, &date_stamp, &self.region);
        let signature = hex_lower(&hmac_sha256(&signing_key, string_to_sign.as_bytes()));
        let authorization = format!(
            "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={SIGNED_HEADERS}, Signature={signature}",
            self.access_key
        );
        (amz_date, authorization)
    }

    fn signed_request(
        &self,
        method: reqwest::Method,
        object_key: Option<&str>,
        payload: Option<&[u8]>,
        content_type: Option<&str>,
        extra_headers: &[(&str, String)],
    ) -> Result<reqwest::blocking::RequestBuilder, TransportError> {
        let (url, canonical_uri, host_header) = self.target(object_key)?;
        let payload_hash = match payload {
            Some(data) if !data.is_empty() => sha256_hex(data),
            _ => EMPTY_SHA256.to_string(),
        };
        let (amz_date, authorization) = self.sign(
            method.as_str(),
            &canonical_uri,
            &host_header,
            &payload_hash,
            Utc::now(),
        );
        let mut request = self
            .http
            .request(method, url)
            .header(reqwest::header::HOST, host_header)
            .header("x-amz-date", amz_date)
            .header("x-amz-content-sha256", payload_hash)
            .header(reqwest::header::AUTHORIZATION, authorization);
        if let Some(content_type) = content_type.filter(|value| !value.is_empty()) {
            request = request.header(reqwest::header::CONTENT_TYPE, content_type);
        }
        for (name, value) in extra_headers {
            request = request.header(*name, value);
        }
        if let Some(payload) = payload {
            request = request.body(payload.to_vec());
        }
        Ok(request)
    }

    fn send(
        &self,
        request: reqwest::blocking::RequestBuilder,
        allowed: &[u16],
    ) -> Result<reqwest::blocking::Response, TransportError> {
        let response = request.send().map_err(|error| {
            TransportError::new(SyncFailure::NetworkError, format!("网络错误：{error}"))
        })?;
        let status = response.status().as_u16();
        if status < 400 || allowed.contains(&status) {
            return Ok(response);
        }
        Err(match status {
            401 | 403 => TransportError::with_status(
                SyncFailure::AuthFailed,
                format!("S3 认证失败（{status}）"),
                status,
            ),
            404 => TransportError::with_status(
                SyncFailure::BucketNotFound,
                format!("S3 Bucket 不存在（{status}）"),
                status,
            ),
            429 | 503 => TransportError::with_status(
                SyncFailure::RateLimited,
                format!("S3 限流（{status}）"),
                status,
            ),
            _ => TransportError::with_status(
                SyncFailure::ServerError,
                format!("S3 错误（{status}）"),
                status,
            ),
        })
    }
}

impl Transport for S3Transport {
    fn test_connection(&self) -> Result<(), TransportError> {
        // HEAD Bucket：验证地址、Bucket、区域与密钥，且不产生任何写入。
        let request = self.signed_request(reqwest::Method::HEAD, None, None, None, &[])?;
        let _ = self.send(request, &[200, 204])?;
        Ok(())
    }

    fn get(&self, path: &str, if_none_match: Option<&str>) -> Result<Blob, TransportError> {
        let key = self.key(path);
        let extra: Vec<(&str, String)> = if_none_match
            .filter(|value| !value.is_empty())
            .map(|value| vec![("If-None-Match", value.to_string())])
            .unwrap_or_default();
        let request =
            self.signed_request(reqwest::Method::GET, Some(&key), None, None, &extra)?;
        let response = self.send(request, &[200, 304, 404])?;
        let status = response.status().as_u16();
        let etag = raw_etag(&response);
        if status == 404 {
            return Ok(Blob::not_found());
        }
        if status == 304 {
            return Ok(Blob::not_modified(
                etag.or_else(|| if_none_match.map(str::to_string)),
            ));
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
        let key = self.key(path);
        let extra: Vec<(&str, String)> = if_match
            .filter(|value| !value.is_empty())
            .map(|value| vec![("If-Match", value.to_string())])
            .unwrap_or_default();
        let request = self.signed_request(
            reqwest::Method::PUT,
            Some(&key),
            Some(data),
            Some(content_type),
            &extra,
        )?;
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
        let key = self.key(path);
        let request = self.signed_request(reqwest::Method::DELETE, Some(&key), None, None, &[])?;
        let _ = self.send(request, &[200, 204, 404])?;
        Ok(())
    }

    fn ensure_directory(&self, _dir: &str) -> Result<(), TransportError> {
        Ok(())
    }
}

fn derive_signing_key(secret: &str, date_stamp: &str, region: &str) -> Vec<u8> {
    let k_date = hmac_sha256(format!("AWS4{secret}").as_bytes(), date_stamp.as_bytes());
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, b"s3");
    hmac_sha256(&k_service, b"aws4_request")
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(key).expect("HMAC 接受任意长度密钥");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

fn sha256_hex(data: &[u8]) -> String {
    hex_lower(&Sha256::digest(data))
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// SigV4 严格 URI 编码：只保留 RFC 3986 非保留字符。
fn encode_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        let unreserved =
            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~');
        if unreserved {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn encode_path(path: &str) -> String {
    path.split('/')
        .filter(|segment| !segment.is_empty())
        .map(encode_segment)
        .collect::<Vec<_>>()
        .join("/")
}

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

    fn transport() -> S3Transport {
        S3Transport::new(
            "https://oss-cn-hangzhou.aliyuncs.com",
            "huiyi",
            "cn-hangzhou",
            "HuiYiSync",
            "AKIDEXAMPLE",
            "secret",
            false,
        )
        .unwrap()
    }

    #[test]
    fn force_path_style_for_local_endpoints() {
        let local = S3Transport::new(
            "http://127.0.0.1:9000",
            "huiyi",
            "us-east-1",
            "",
            "minio",
            "minio123",
            false,
        )
        .unwrap();
        assert!(local.path_style);
        let (url, canonical_uri, host) = local.target(Some("manifest.dat")).unwrap();
        assert_eq!(url.as_str(), "http://127.0.0.1:9000/huiyi/manifest.dat");
        assert_eq!(canonical_uri, "/huiyi/manifest.dat");
        assert_eq!(host, "127.0.0.1:9000");
    }

    #[test]
    fn builds_virtual_hosted_and_path_style_targets() {
        let transport = transport();
        assert!(!transport.path_style);
        let (url, canonical_uri, host) = transport.target(Some("meta/glossary.dat")).unwrap();
        assert_eq!(
            url.as_str(),
            "https://huiyi.oss-cn-hangzhou.aliyuncs.com/meta/glossary.dat"
        );
        assert_eq!(canonical_uri, "/meta/glossary.dat");
        assert_eq!(host, "huiyi.oss-cn-hangzhou.aliyuncs.com");

        let (bucket_url, bucket_path, _) = transport.target(None).unwrap();
        assert_eq!(
            bucket_url.as_str(),
            "https://huiyi.oss-cn-hangzhou.aliyuncs.com/"
        );
        assert_eq!(bucket_path, "/");

        let path_style = S3Transport::new(
            "https://s3.example.com",
            "huiyi",
            "us-east-1",
            "",
            "key",
            "secret",
            true,
        )
        .unwrap();
        let (url, canonical_uri, host) = path_style.target(Some("manifest.dat")).unwrap();
        assert_eq!(url.as_str(), "https://s3.example.com/huiyi/manifest.dat");
        assert_eq!(canonical_uri, "/huiyi/manifest.dat");
        assert_eq!(host, "s3.example.com");
    }

    #[test]
    fn does_not_double_prepend_bucket_in_endpoint() {
        let transport = S3Transport::new(
            "https://huiyi.oss-cn-hangzhou.aliyuncs.com",
            "huiyi",
            "cn-hangzhou",
            "",
            "key",
            "secret",
            false,
        )
        .unwrap();
        let (url, _, host) = transport.target(Some("manifest.dat")).unwrap();
        assert_eq!(
            url.as_str(),
            "https://huiyi.oss-cn-hangzhou.aliyuncs.com/manifest.dat"
        );
        assert_eq!(host, "huiyi.oss-cn-hangzhou.aliyuncs.com");
    }

    #[test]
    fn keys_are_prefixed_once() {
        let transport = transport();
        assert_eq!(transport.key("manifest.dat"), "HuiYiSync/manifest.dat");
        assert_eq!(transport.key("/meta/glossary.dat"), "HuiYiSync/meta/glossary.dat");
        assert_eq!(transport.key(""), "HuiYiSync");
    }

    #[test]
    fn signature_is_deterministic_and_well_formed() {
        let transport = transport();
        let now = DateTime::parse_from_rfc3339("2026-12-10T03:04:05Z")
            .unwrap()
            .with_timezone(&Utc);
        let (amz_date, authorization) = transport.sign(
            "GET",
            "/manifest.dat",
            "huiyi.oss-cn-hangzhou.aliyuncs.com",
            EMPTY_SHA256,
            now,
        );
        assert_eq!(amz_date, "20261210T030405Z");
        assert!(authorization.starts_with(
            "AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/20261210/cn-hangzhou/s3/aws4_request, \
             SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature="
        ));
        let signature = authorization.rsplit("Signature=").next().unwrap();
        assert_eq!(signature.len(), 64);
        // 期望值由独立实现（Python hmac）按同一 canonical request 算出，防止签名逻辑走样。
        assert_eq!(
            signature,
            "d68d8b591f68bbf8b9120b44792f218f43b5a21000e0145a5361f9d4f3b35f59"
        );

        let (_, again) = transport.sign(
            "GET",
            "/manifest.dat",
            "huiyi.oss-cn-hangzhou.aliyuncs.com",
            EMPTY_SHA256,
            now,
        );
        assert_eq!(again, authorization);
    }
}
