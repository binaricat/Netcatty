//! Shared provider editor and local backup field codec.
use super::{SecretStore, WebCryptoCompatibleCrypto};

mod restore;
pub use restore::verify_local_restore;

pub const CREDENTIAL_ENC_PREFIX: &str = "enc:v1:";
pub(super) const CREDENTIAL_KEYRING_ACCOUNT: &str = "ai-field-encryption-key-v1";
pub(super) const CREDENTIAL_V10_HEADER: [u8; 3] = *b"v10";

pub(super) const B64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn encode_base64_standard(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64_TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(B64_TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(B64_TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(B64_TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub fn decode_base64_standard(input: &str) -> Result<Vec<u8>, String> {
    let bytes = input.as_bytes();
    if bytes.is_empty() || !bytes.len().is_multiple_of(4) {
        return Err("invalid base64 length".to_string());
    }
    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    for chunk in bytes.chunks_exact(4) {
        let mut vals = [0u32; 4];
        let mut pad = 0usize;
        for (i, &c) in chunk.iter().enumerate() {
            if c == b'=' {
                if i < 2 {
                    return Err("invalid base64 padding".to_string());
                }
                pad += 1;
                vals[i] = 0;
            } else {
                if pad > 0 {
                    return Err("invalid base64 character after padding".to_string());
                }
                vals[i] = match c {
                    b'A'..=b'Z' => (c - b'A') as u32,
                    b'a'..=b'z' => (c - b'a' + 26) as u32,
                    b'0'..=b'9' => (c - b'0' + 52) as u32,
                    b'+' => 62,
                    b'/' => 63,
                    _ => return Err("invalid base64 character".to_string()),
                };
            }
        }
        let triple = (vals[0] << 18) | (vals[1] << 12) | (vals[2] << 6) | vals[3];
        out.push(((triple >> 16) & 0xFF) as u8);
        if pad < 2 {
            out.push(((triple >> 8) & 0xFF) as u8);
        }
        if pad < 1 {
            out.push((triple & 0xFF) as u8);
        }
    }
    Ok(out)
}

pub(super) fn load_or_create_field_key(store: &dyn SecretStore) -> Result<[u8; 32], String> {
    static KEY_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = KEY_LOCK.lock().map_err(|_| "Credential key lock is unavailable".to_string())?;
    if let Some(encoded) = store.get_secret(CREDENTIAL_KEYRING_ACCOUNT).map_err(|e|format!("Unable to read credential key: {e}"))? {
        let raw = decode_base64_standard(encoded.trim())?;
        if raw.len() == 32 {
            let mut key = [0u8; 32];
            key.copy_from_slice(&raw);
            return Ok(key);
        }
        return Err("Existing credential key has the wrong length".into());
    }
    let key = WebCryptoCompatibleCrypto::random_salt();
    let encoded = encode_base64_standard(&key);
    store
        .set_secret(CREDENTIAL_KEYRING_ACCOUNT, &encoded)
        .map_err(|e| format!("Secure credential storage is unavailable: {e}"))?;
    Ok(key)
}

pub fn encrypt_secret_field_with_store(
    plaintext: &str,
    store: &dyn SecretStore,
) -> Result<String, String> {
    if plaintext.is_empty() {
        return Ok(String::new());
    }
    if plaintext.starts_with(CREDENTIAL_ENC_PREFIX) {
        return Ok(plaintext.to_string());
    }
    if let Some(fields) = store.credential_fields() {
        return fields.protect(plaintext).map_err(|e|e.to_string());
    }
    let key = load_or_create_field_key(store)?;
    let iv = WebCryptoCompatibleCrypto::random_iv();
    let ciphertext = WebCryptoCompatibleCrypto::encrypt_raw_with_iv(plaintext.as_bytes(), &key, &iv)
        .map_err(|e| format!("Field encryption failed: {e}"))?;
    let mut blob = Vec::with_capacity(3 + 12 + ciphertext.len());
    blob.extend_from_slice(&CREDENTIAL_V10_HEADER);
    blob.extend_from_slice(&iv);
    blob.extend_from_slice(&ciphertext);
    Ok(format!(
        "{CREDENTIAL_ENC_PREFIX}{}",
        encode_base64_standard(&blob)
    ))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecryptFieldOutcome {
    pub value: Option<String>,
    pub unread: bool,
}

pub fn decrypt_secret_field_with_store(
    stored: &str,
    store: &dyn SecretStore,
) -> DecryptFieldOutcome {
    if stored.is_empty() {
        return DecryptFieldOutcome {
            value: Some(String::new()),
            unread: false,
        };
    }
    if let Some(fields) = store.credential_fields() {
        let value = fields.reveal(stored).ok();
        return DecryptFieldOutcome { unread: value.is_none(), value };
    }
    let Some(payload) = stored.strip_prefix(CREDENTIAL_ENC_PREFIX) else {
        // Legacy plaintext fallback for non-sealed entries.
        return DecryptFieldOutcome {
            value: Some(stored.to_string()),
            unread: false,
        };
    };
    let Ok(blob) = decode_base64_standard(payload) else {
        return DecryptFieldOutcome {
            value: None,
            unread: true,
        };
    };
    if blob.len() < 3 + 12 + 16 || blob[..3] != CREDENTIAL_V10_HEADER {
        return DecryptFieldOutcome {
            value: None,
            unread: true,
        };
    }
    let Ok(Some(encoded_key)) = store.get_secret(CREDENTIAL_KEYRING_ACCOUNT) else {
        return DecryptFieldOutcome {
            value: None,
            unread: true,
        };
    };
    let Ok(raw_key) = decode_base64_standard(encoded_key.trim()) else {
        return DecryptFieldOutcome {
            value: None,
            unread: true,
        };
    };
    if raw_key.len() != 32 {
        return DecryptFieldOutcome {
            value: None,
            unread: true,
        };
    }
    let mut key = [0u8; 32];
    key.copy_from_slice(&raw_key);
    let mut iv = [0u8; 12];
    iv.copy_from_slice(&blob[3..15]);
    match WebCryptoCompatibleCrypto::decrypt_raw(&blob[15..], &key, &iv) {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(plain) => DecryptFieldOutcome {
                value: Some(plain),
                unread: false,
            },
            Err(_) => DecryptFieldOutcome {
                value: None,
                unread: true,
            },
        },
        Err(_) => DecryptFieldOutcome {
            value: None,
            unread: true,
        },
    }
}
