//! 同步载荷的压缩与端到端加密。
//!
//! 加密后的线格式与参考实现一致：`[4B "HYE1"][12B nonce][16B tag][GZip 密文]`；
//! 不加密时就是原始 GZip 字节（以 `0x1F 0x8B` 开头），旧客户端仍能读。
//! 口令经 PBKDF2-HMAC-SHA256（20 万次）派生 32 字节密钥，盐放在远端 `meta/e2ee.json`。

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};

pub const MAGIC: &[u8; 4] = b"HYE1";
const NONCE_SIZE: usize = 12;
const TAG_SIZE: usize = 16;
const SALT_SIZE: usize = 16;
pub const KEY_SIZE: usize = 32;
const PBKDF2_ITERATIONS: u32 = 200_000;
const CHECK_PLAINTEXT: &[u8] = b"HUIYI-E2EE-OK-V1";

/// 解码失败的原因；界面按这三种给不同提示。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CryptoError {
    /// 远端是加密载荷，但本地没填口令。
    PassphraseRequired,
    /// 口令不对（GCM 校验失败）。
    WrongPassphrase,
    /// 压缩或格式损坏。
    CorruptData(String),
}

impl std::fmt::Display for CryptoError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PassphraseRequired => write!(formatter, "远端同步数据已加密，需要填写同步口令"),
            Self::WrongPassphrase => write!(formatter, "同步口令不正确"),
            Self::CorruptData(detail) => write!(formatter, "同步数据已损坏：{detail}"),
        }
    }
}

pub fn generate_salt() -> [u8; SALT_SIZE] {
    let mut salt = [0u8; SALT_SIZE];
    salt.copy_from_slice(&uuid::Uuid::new_v4().into_bytes());
    salt
}

/// 口令 + 盐 → 32 字节密钥。
pub fn derive_key(passphrase: &str, salt: &[u8]) -> Result<[u8; KEY_SIZE], String> {
    let passphrase = passphrase.trim();
    if passphrase.is_empty() {
        return Err("同步口令不能为空".into());
    }
    if salt.len() < 8 {
        return Err("盐太短".into());
    }
    let mut key = [0u8; KEY_SIZE];
    pbkdf2::pbkdf2_hmac::<Sha256>(passphrase.as_bytes(), salt, PBKDF2_ITERATIONS, &mut key);
    Ok(key)
}

/// 远端存一段用密钥加密的固定明文，用来验证口令是否正确。
pub fn create_key_check(key: &[u8; KEY_SIZE]) -> String {
    let payload = encrypt_raw(CHECK_PLAINTEXT, key).unwrap_or_default();
    crate::codec::base64_encode(&payload)
}

pub fn verify_key_check(check_base64: &str, key: &[u8; KEY_SIZE]) -> bool {
    let Ok(raw) = crate::codec::base64_decode(check_base64) else {
        return false;
    };
    match decrypt_raw(&raw, key) {
        Ok(plain) => plain == CHECK_PLAINTEXT,
        Err(_) => false,
    }
}

pub fn is_encrypted(payload: &[u8]) -> bool {
    payload.len() >= MAGIC.len() + NONCE_SIZE + TAG_SIZE
        && &payload[..MAGIC.len()] == MAGIC
}

/// 压缩，必要时加密。
pub fn encode(plain: &[u8], key: Option<&[u8; KEY_SIZE]>) -> Result<Vec<u8>, String> {
    let compressed = compress(plain)?;
    match key {
        Some(key) => encrypt_raw(&compressed, key),
        None => Ok(compressed),
    }
}

/// 解密（如果加密了）并解压。
pub fn decode(payload: &[u8], key: Option<&[u8; KEY_SIZE]>) -> Result<Vec<u8>, CryptoError> {
    let compressed = if is_encrypted(payload) {
        let Some(key) = key else {
            return Err(CryptoError::PassphraseRequired);
        };
        decrypt_raw(payload, key)?
    } else {
        payload.to_vec()
    };
    decompress(&compressed)
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn compress(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(data)
        .map_err(|error| format!("压缩失败：{error}"))?;
    encoder.finish().map_err(|error| format!("压缩失败：{error}"))
}

fn decompress(data: &[u8]) -> Result<Vec<u8>, CryptoError> {
    let mut output = Vec::new();
    GzDecoder::new(data)
        .read_to_end(&mut output)
        .map_err(|error| CryptoError::CorruptData(error.to_string()))?;
    Ok(output)
}

fn encrypt_raw(plain: &[u8], key: &[u8; KEY_SIZE]) -> Result<Vec<u8>, String> {
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key));
    let mut nonce_bytes = [0u8; NONCE_SIZE];
    nonce_bytes.copy_from_slice(&uuid::Uuid::new_v4().into_bytes()[..NONCE_SIZE]);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(nonce, plain)
        .map_err(|_| "加密失败".to_string())?;
    // aes-gcm 把 16 字节 tag 附在密文末尾；这里按线格式拆开存放。
    let (body, tag) = ciphertext.split_at(ciphertext.len() - TAG_SIZE);
    let mut output = Vec::with_capacity(MAGIC.len() + NONCE_SIZE + TAG_SIZE + body.len());
    output.extend_from_slice(MAGIC);
    output.extend_from_slice(&nonce_bytes);
    output.extend_from_slice(tag);
    output.extend_from_slice(body);
    Ok(output)
}

fn decrypt_raw(payload: &[u8], key: &[u8; KEY_SIZE]) -> Result<Vec<u8>, CryptoError> {
    if !is_encrypted(payload) {
        return Err(CryptoError::CorruptData("缺少加密头".into()));
    }
    let nonce = Nonce::from_slice(&payload[MAGIC.len()..MAGIC.len() + NONCE_SIZE]);
    let tag = &payload[MAGIC.len() + NONCE_SIZE..MAGIC.len() + NONCE_SIZE + TAG_SIZE];
    let body = &payload[MAGIC.len() + NONCE_SIZE + TAG_SIZE..];
    let mut sealed = Vec::with_capacity(body.len() + TAG_SIZE);
    sealed.extend_from_slice(body);
    sealed.extend_from_slice(tag);
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key));
    cipher
        .decrypt(nonce, sealed.as_ref())
        .map_err(|_| CryptoError::WrongPassphrase)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSPHRASE: &str = "会译 同步口令";

    #[test]
    fn unencrypted_payload_is_plain_gzip() {
        let plain = b"{\"sessions\":{}}".to_vec();
        let encoded = encode(&plain, None).unwrap();
        assert_eq!(&encoded[..2], &[0x1f, 0x8b]);
        assert!(!is_encrypted(&encoded));
        assert_eq!(decode(&encoded, None).unwrap(), plain);
    }

    #[test]
    fn encrypted_payload_round_trips() {
        let salt = generate_salt();
        let key = derive_key(PASSPHRASE, &salt).unwrap();
        let plain = "一次会议记录".as_bytes().to_vec();
        let encoded = encode(&plain, Some(&key)).unwrap();
        assert!(is_encrypted(&encoded));
        assert_eq!(&encoded[..4], MAGIC);
        assert_eq!(decode(&encoded, Some(&key)).unwrap(), plain);
    }

    #[test]
    fn wrong_passphrase_and_missing_key_are_distinguished() {
        let salt = generate_salt();
        let key = derive_key(PASSPHRASE, &salt).unwrap();
        let encoded = encode(b"secret", Some(&key)).unwrap();

        assert_eq!(decode(&encoded, None).unwrap_err(), CryptoError::PassphraseRequired);

        let other = derive_key("别的口令", &salt).unwrap();
        assert_eq!(
            decode(&encoded, Some(&other)).unwrap_err(),
            CryptoError::WrongPassphrase
        );
    }

    #[test]
    fn key_check_detects_the_right_passphrase() {
        let salt = generate_salt();
        let key = derive_key(PASSPHRASE, &salt).unwrap();
        let check = create_key_check(&key);
        assert!(verify_key_check(&check, &key));

        let other = derive_key("错的", &salt).unwrap();
        assert!(!verify_key_check(&check, &other));
        assert!(!verify_key_check("not base64!!", &key));
    }

    #[test]
    fn corrupted_payload_reports_corrupt_data() {
        let mut encoded = encode(b"hello", None).unwrap();
        encoded.truncate(encoded.len() / 2);
        assert!(matches!(
            decode(&encoded, None).unwrap_err(),
            CryptoError::CorruptData(_)
        ));
    }

    #[test]
    fn sha256_hex_is_lowercase_hex() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }
}
