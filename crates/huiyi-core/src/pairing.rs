//! 跨设备配置配对：把云同步与 AI 服务的设置（含密钥）打包成一段一次性口令保护的配对码，
//! 在另一台设备粘贴或扫码导入。
//!
//! 线格式与参考实现一致：`HYP1:` + Base64Url(`[16B 盐][12B nonce][16B tag][AES-256-GCM(GZip(JSON))]`)。
//! 密钥由用户输入的口令经 PBKDF2-SHA256（10 万次）派生；全程不经过任何服务器，
//! 明文配置不落盘。

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::io::{Read, Write};

pub const PREFIX: &str = "HYP1:";
const SALT_SIZE: usize = 16;
const NONCE_SIZE: usize = 12;
const TAG_SIZE: usize = 16;
const KEY_SIZE: usize = 32;
const PBKDF2_ROUNDS: u32 = 100_000;
const MIN_PIN_LENGTH: usize = 4;

/// 配对码里的云同步设置（含密钥，随配对码加密传输）。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct PairingSyncData {
    pub preset: String,
    pub server_url: String,
    pub remote_folder: String,
    pub username: String,
    pub bucket: String,
    pub region: String,
    pub path_style: bool,
    pub auto_sync: bool,
    pub encrypt_enabled: bool,
    pub password: Option<String>,
    pub passphrase: Option<String>,
}

/// 配对码里的 AI 服务设置。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct PairingAiData {
    pub preset: String,
    pub name: String,
    pub base_url: String,
    pub model: String,
    pub api_key: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct PairingPayload {
    pub version: i32,
    pub sync: Option<PairingSyncData>,
    pub ai: Option<PairingAiData>,
}

impl Default for PairingPayload {
    fn default() -> Self {
        Self {
            version: 1,
            sync: None,
            ai: None,
        }
    }
}

impl PairingPayload {
    pub fn is_empty(&self) -> bool {
        self.sync.is_none() && self.ai.is_none()
    }
}

/// 生成 6 位数字口令。
pub fn generate_pin() -> String {
    let bytes = uuid::Uuid::new_v4().into_bytes();
    let value = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) % 1_000_000;
    format!("{value:06}")
}

pub fn looks_like_pairing_code(text: &str) -> bool {
    text.trim().starts_with(PREFIX)
}

/// 加密打包：口令至少 4 位。
pub fn encode(payload: &PairingPayload, pin: &str) -> Result<String, String> {
    let pin = pin.trim();
    if pin.chars().count() < MIN_PIN_LENGTH {
        return Err(format!("配对口令至少 {MIN_PIN_LENGTH} 位"));
    }
    let json = serde_json::to_vec(payload)
        .map_err(|error| format!("配对内容无法序列化：{error}"))?;
    let compressed = compress(&json)?;

    let mut salt = [0u8; SALT_SIZE];
    salt.copy_from_slice(&uuid::Uuid::new_v4().into_bytes());
    let mut nonce_bytes = [0u8; NONCE_SIZE];
    nonce_bytes.copy_from_slice(&uuid::Uuid::new_v4().into_bytes()[..NONCE_SIZE]);

    let key = derive_key(pin, &salt);
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&key));
    let sealed = cipher
        .encrypt(Nonce::from_slice(&nonce_bytes), compressed.as_ref())
        .map_err(|_| "加密配对码失败".to_string())?;
    let (body, tag) = sealed.split_at(sealed.len() - TAG_SIZE);

    let mut raw = Vec::with_capacity(SALT_SIZE + NONCE_SIZE + TAG_SIZE + body.len());
    raw.extend_from_slice(&salt);
    raw.extend_from_slice(&nonce_bytes);
    raw.extend_from_slice(tag);
    raw.extend_from_slice(body);
    Ok(format!("{PREFIX}{}", base64_url_encode(&raw)))
}

/// 解密导入；口令错误、内容被改动或格式不对都返回 `None`。
pub fn decode(code: &str, pin: &str) -> Option<PairingPayload> {
    let code = code.trim();
    let pin = pin.trim();
    if !looks_like_pairing_code(code) || pin.chars().count() < MIN_PIN_LENGTH {
        return None;
    }
    let raw = base64_url_decode(&code[PREFIX.len()..])?;
    if raw.len() <= SALT_SIZE + NONCE_SIZE + TAG_SIZE {
        return None;
    }
    let salt = &raw[..SALT_SIZE];
    let nonce = Nonce::from_slice(&raw[SALT_SIZE..SALT_SIZE + NONCE_SIZE]);
    let tag = &raw[SALT_SIZE + NONCE_SIZE..SALT_SIZE + NONCE_SIZE + TAG_SIZE];
    let body = &raw[SALT_SIZE + NONCE_SIZE + TAG_SIZE..];

    let key = derive_key(pin, salt);
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&key));
    let mut sealed = Vec::with_capacity(body.len() + TAG_SIZE);
    sealed.extend_from_slice(body);
    sealed.extend_from_slice(tag);
    let compressed = cipher.decrypt(nonce, sealed.as_ref()).ok()?;

    let json = decompress(&compressed)?;
    let payload: PairingPayload = serde_json::from_slice(&json).ok()?;
    if payload.version != 1 || payload.is_empty() {
        return None;
    }
    Some(payload)
}

/// 生成二维码 SVG；静区已包含在 SVG 里，界面直接展示即可。
pub fn qr_svg(text: &str) -> Result<String, String> {
    let code = qrcode::QrCode::with_error_correction_level(text.as_bytes(), qrcode::EcLevel::M)
        .map_err(|error| format!("无法生成二维码：{error}"))?;
    Ok(code
        .render::<qrcode::render::svg::Color>()
        .quiet_zone(true)
        .min_dimensions(240, 240)
        .build())
}

fn derive_key(pin: &str, salt: &[u8]) -> [u8; KEY_SIZE] {
    let mut key = [0u8; KEY_SIZE];
    pbkdf2::pbkdf2_hmac::<Sha256>(pin.as_bytes(), salt, PBKDF2_ROUNDS, &mut key);
    key
}

fn compress(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(data)
        .map_err(|error| format!("压缩失败：{error}"))?;
    encoder.finish().map_err(|error| format!("压缩失败：{error}"))
}

fn decompress(data: &[u8]) -> Option<Vec<u8>> {
    let mut output = Vec::new();
    GzDecoder::new(data).read_to_end(&mut output).ok()?;
    Some(output)
}

fn base64_url_encode(bytes: &[u8]) -> String {
    crate::codec::base64_encode(bytes)
        .replace('+', "-")
        .replace('/', "_")
        .trim_end_matches('=')
        .to_string()
}

fn base64_url_decode(text: &str) -> Option<Vec<u8>> {
    let mut padded = text.replace('-', "+").replace('_', "/");
    match padded.len() % 4 {
        2 => padded.push_str("=="),
        3 => padded.push('='),
        _ => {}
    }
    crate::codec::base64_decode(&padded).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn payload() -> PairingPayload {
        PairingPayload {
            version: 1,
            sync: Some(PairingSyncData {
                preset: "nutstore".into(),
                server_url: "https://dav.jianguoyun.com/dav/".into(),
                remote_folder: "HuiYiSync".into(),
                username: "me@example.com".into(),
                password: Some("app-pass".into()),
                encrypt_enabled: true,
                passphrase: Some("同步口令".into()),
                auto_sync: true,
                ..PairingSyncData::default()
            }),
            ai: Some(PairingAiData {
                preset: "deepseek".into(),
                name: "DeepSeek".into(),
                base_url: "https://api.deepseek.com/v1".into(),
                model: "deepseek-chat".into(),
                api_key: Some("sk-test".into()),
            }),
        }
    }

    #[test]
    fn round_trips_sync_and_ai() {
        let encoded = encode(&payload(), "246810").unwrap();
        assert!(encoded.starts_with(PREFIX));
        assert!(looks_like_pairing_code(&encoded));
        let decoded = decode(&encoded, "246810").unwrap();
        let sync = decoded.sync.unwrap();
        assert_eq!(sync.server_url, "https://dav.jianguoyun.com/dav/");
        assert_eq!(sync.password.as_deref(), Some("app-pass"));
        assert!(sync.encrypt_enabled);
        let ai = decoded.ai.unwrap();
        assert_eq!(ai.model, "deepseek-chat");
        assert_eq!(ai.api_key.as_deref(), Some("sk-test"));
    }

    #[test]
    fn wrong_pin_and_tampering_are_rejected() {
        let encoded = encode(&payload(), "246810").unwrap();
        assert!(decode(&encoded, "000000").is_none());

        // 改中间某一位：base64 最后一位可能带着被解码忽略的填充位，
        // 只改末尾有概率解出同样的字节，签名照样通过。
        let mut chars: Vec<char> = encoded.chars().collect();
        let middle = chars.len() / 2;
        chars[middle] = if chars[middle] == 'A' { 'B' } else { 'A' };
        let tampered: String = chars.into_iter().collect();
        assert_ne!(tampered, encoded);
        assert!(decode(&tampered, "246810").is_none());

        assert!(decode("not-a-code", "246810").is_none());
        assert!(decode(&encoded, "123").is_none());
    }

    #[test]
    fn short_pins_cannot_encode() {
        assert!(encode(&payload(), "12").is_err());
        assert!(encode(&payload(), "   ").is_err());
    }

    #[test]
    fn generates_six_digit_pins() {
        let pin = generate_pin();
        assert_eq!(pin.len(), 6);
        assert!(pin.chars().all(|c| c.is_ascii_digit()));
    }

    #[test]
    fn renders_qr_svg() {
        let svg = qr_svg("HYP1:abcdef").unwrap();
        assert!(svg.contains("<svg"));
        assert!(svg.contains("<path"));
    }
}
