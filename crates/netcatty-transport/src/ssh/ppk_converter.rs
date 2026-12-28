//! PuTTY PPK v2 / v3 private key converter & private key normalizer.
//!
//! 1:1 Rust port of `electron/bridges/ppkConverter.cjs` and
//! `electron/bridges/privateKeyNormalizer.cjs` (`11b2-133`, `11b2-134`,
//! `11b2-135`, `11b2-137`, `11b2-138`, `11b2-145`).

use aes::cipher::{block_padding::NoPadding, BlockDecryptMut, KeyIvInit};
use argon2::{Algorithm as Argon2Alg, Argon2, Params as Argon2Params, Version as Argon2Version};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use hmac::{Hmac, Mac};
use sha1::{Digest as _, Sha1};
use sha2::Sha256;
use zeroize::Zeroizing;

#[path = "legacy_rsa_pem.rs"]
mod legacy_rsa_pem;

type Aes256CbcDec = cbc::Decryptor<aes::Aes256>;
type HmacSha1 = Hmac<Sha1>;
type HmacSha256 = Hmac<Sha256>;

const OPENSSH_MAGIC: &[u8] = b"openssh-key-v1\0";
const PPK_V2_MAC_KEY_PREFIX: &[u8] = b"putty-private-key-file-mac-key";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PpkError {
    #[error("ERR_PPK_PASSPHRASE: {0}")]
    PassphraseRequiredOrWrong(String),
    #[error("ERR_PPK_UNSUPPORTED: {0}")]
    Unsupported(String),
    #[error("ERR_PPK_INVALID: {0}")]
    Invalid(String),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PrivateKeyNormalizeError {
    #[error("Private key passphrase required or incorrect: {0}")]
    Passphrase(String),
    #[error("Unsupported private key format: {0}")]
    Unsupported(String),
    #[error("ERR_PRIVATE_KEY_INVALID: {0}")]
    Invalid(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedPpk {
    pub version: u8,
    pub key_type: String,
    pub encryption: String,
    pub comment: String,
    pub public_blob: Vec<u8>,
    pub private_blob: Vec<u8>,
    pub private_mac_hex: String,
    pub key_derivation: Option<String>,
    pub argon2_memory: Option<u32>,
    pub argon2_passes: Option<u32>,
    pub argon2_parallelism: Option<u32>,
    pub argon2_salt_hex: Option<String>,
}

/// Strip UTF-8 BOM and normalize line endings to `\n`.
fn strip_bom_and_normalize_lf(input: &str) -> String {
    let without_bom = input.strip_prefix('\u{FEFF}').unwrap_or(input);
    without_bom.replace("\r\n", "\n").replace('\r', "\n")
}

/// Detect whether text is a PuTTY PPK v2 or v3 private key (`11b2-133`).
pub fn is_ppk_private_key(input: &str) -> bool {
    let normalized = strip_bom_and_normalize_lf(input);
    let first_non_empty = normalized
        .lines()
        .map(str::trim_start)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    first_non_empty.starts_with("PuTTY-User-Key-File-2:")
        || first_non_empty.starts_with("PuTTY-User-Key-File-3:")
}

/// Parse PuTTY PPK v2 or v3 file headers, base64 blocks, KDF metadata, and MAC (`11b2-133`).
pub fn parse_ppk(input: &str) -> Result<ParsedPpk, PpkError> {
    let normalized = strip_bom_and_normalize_lf(input);
    let lines: Vec<&str> = normalized.lines().collect();
    let mut idx = 0usize;
    while idx < lines.len() && lines[idx].trim().is_empty() {
        idx += 1;
    }
    if idx >= lines.len() {
        return Err(PpkError::Invalid("Empty PPK file".into()));
    }

    let first = lines[idx].trim_end();
    let (version, key_type) = if let Some(rest) = first.strip_prefix("PuTTY-User-Key-File-2:") {
        (2u8, rest.trim().to_string())
    } else if let Some(rest) = first.strip_prefix("PuTTY-User-Key-File-3:") {
        (3u8, rest.trim().to_string())
    } else {
        return Err(PpkError::Unsupported(
            "Not a PuTTY PPK v2 or v3 key file".into(),
        ));
    };
    if key_type.is_empty() {
        return Err(PpkError::Invalid("Missing PPK key type".into()));
    }
    idx += 1;

    let mut encryption: Option<String> = None;
    let mut comment = String::new();
    let mut public_blob: Option<Vec<u8>> = None;
    let mut private_blob: Option<Vec<u8>> = None;
    let mut private_mac_hex: Option<String> = None;
    let mut key_derivation: Option<String> = None;
    let mut argon2_memory: Option<u32> = None;
    let mut argon2_passes: Option<u32> = None;
    let mut argon2_parallelism: Option<u32> = None;
    let mut argon2_salt_hex: Option<String> = None;

    while idx < lines.len() {
        let line = lines[idx];
        idx += 1;
        if line.trim().is_empty() {
            continue;
        }
        let Some((header, raw_val)) = line.split_once(':') else {
            return Err(PpkError::Invalid(format!("Malformed PPK header line: {line}")));
        };
        let key = header.trim();
        let val = raw_val.trim();
        match key {
            "Encryption" => encryption = Some(val.to_string()),
            "Comment" => comment = val.to_string(),
            "Public-Lines" => {
                let count: usize = val
                    .parse()
                    .map_err(|_| PpkError::Invalid(format!("Invalid Public-Lines: {val}")))?;
                if idx + count > lines.len() {
                    return Err(PpkError::Invalid("Truncated Public-Lines block".into()));
                }
                let joined: String = lines[idx..idx + count]
                    .iter()
                    .map(|l| l.trim())
                    .collect();
                idx += count;
                public_blob = Some(
                    BASE64
                        .decode(joined.as_bytes())
                        .map_err(|e| PpkError::Invalid(format!("Invalid Public-Lines base64: {e}")))?,
                );
            }
            "Key-Derivation" => key_derivation = Some(val.to_string()),
            "Argon2-Memory" => {
                argon2_memory = Some(
                    val.parse()
                        .map_err(|_| PpkError::Invalid(format!("Invalid Argon2-Memory: {val}")))?,
                );
            }
            "Argon2-Passes" => {
                argon2_passes = Some(
                    val.parse()
                        .map_err(|_| PpkError::Invalid(format!("Invalid Argon2-Passes: {val}")))?,
                );
            }
            "Argon2-Parallelism" => {
                argon2_parallelism = Some(
                    val.parse()
                        .map_err(|_| PpkError::Invalid(format!("Invalid Argon2-Parallelism: {val}")))?,
                );
            }
            "Argon2-Salt" => argon2_salt_hex = Some(val.to_string()),
            "Private-Lines" => {
                let count: usize = val
                    .parse()
                    .map_err(|_| PpkError::Invalid(format!("Invalid Private-Lines: {val}")))?;
                if idx + count > lines.len() {
                    return Err(PpkError::Invalid("Truncated Private-Lines block".into()));
                }
                let joined: String = lines[idx..idx + count]
                    .iter()
                    .map(|l| l.trim())
                    .collect();
                idx += count;
                private_blob = Some(
                    BASE64
                        .decode(joined.as_bytes())
                        .map_err(|e| PpkError::Invalid(format!("Invalid Private-Lines base64: {e}")))?,
                );
            }
            "Private-MAC" => private_mac_hex = Some(val.to_ascii_lowercase()),
            _ => {}
        }
    }

    let encryption = encryption.ok_or_else(|| PpkError::Invalid("Missing Encryption header".into()))?;
    let public_blob = public_blob.ok_or_else(|| PpkError::Invalid("Missing Public-Lines".into()))?;
    let private_blob = private_blob.ok_or_else(|| PpkError::Invalid("Missing Private-Lines".into()))?;
    let private_mac_hex =
        private_mac_hex.ok_or_else(|| PpkError::Invalid("Missing Private-MAC".into()))?;

    Ok(ParsedPpk {
        version,
        key_type,
        encryption,
        comment,
        public_blob,
        private_blob,
        private_mac_hex,
        key_derivation,
        argon2_memory,
        argon2_passes,
        argon2_parallelism,
        argon2_salt_hex,
    })
}

fn push_ssh_string(buf: &mut Vec<u8>, bytes: &[u8]) {
    buf.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    buf.extend_from_slice(bytes);
}

fn read_ssh_string<'a>(input: &'a [u8], offset: &mut usize) -> Result<&'a [u8], PpkError> {
    if *offset + 4 > input.len() {
        return Err(PpkError::Invalid("Unexpected EOF reading SSH string length".into()));
    }
    let len = u32::from_be_bytes([
        input[*offset],
        input[*offset + 1],
        input[*offset + 2],
        input[*offset + 3],
    ]) as usize;
    *offset += 4;
    if *offset + len > input.len() {
        return Err(PpkError::Invalid("Unexpected EOF reading SSH string payload".into()));
    }
    let slice = &input[*offset..*offset + len];
    *offset += len;
    Ok(slice)
}

fn decode_hex(hex: &str) -> Result<Vec<u8>, PpkError> {
    let trimmed = hex.trim();
    if trimmed.len() % 2 != 0 {
        return Err(PpkError::Invalid("Odd-length hex string".into()));
    }
    let mut out = Vec::with_capacity(trimmed.len() / 2);
    for pair in trimmed.as_bytes().chunks_exact(2) {
        let s = std::str::from_utf8(pair).map_err(|_| PpkError::Invalid("Invalid hex UTF-8".into()))?;
        let byte = u8::from_str_radix(s, 16)
            .map_err(|_| PpkError::Invalid(format!("Invalid hex byte '{s}'")))?;
        out.push(byte);
    }
    Ok(out)
}

fn build_mac_payload(ppk: &ParsedPpk, decrypted_private: &[u8]) -> Vec<u8> {
    let mut mac_data = Vec::new();
    push_ssh_string(&mut mac_data, ppk.key_type.as_bytes());
    push_ssh_string(&mut mac_data, ppk.encryption.as_bytes());
    push_ssh_string(&mut mac_data, ppk.comment.as_bytes());
    push_ssh_string(&mut mac_data, &ppk.public_blob);
    push_ssh_string(&mut mac_data, decrypted_private);
    mac_data
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Decrypt PPK v2 or v3 private key payload and verify its Private-MAC (`11b2-134`, `11b2-135`).
pub fn decrypt_ppk_private_blob(
    ppk: &ParsedPpk,
    passphrase: Option<&str>,
) -> Result<Zeroizing<Vec<u8>>, PpkError> {
    let expected_mac = decode_hex(&ppk.private_mac_hex)?;
    let encrypted = ppk.encryption != "none";
    if encrypted && ppk.encryption != "aes256-cbc" {
        return Err(PpkError::Unsupported(format!(
            "Unsupported PPK encryption cipher '{}'",
            ppk.encryption
        )));
    }
    if encrypted && passphrase.is_none_or(|p| p.is_empty()) {
        return Err(PpkError::PassphraseRequiredOrWrong(
            "PPK key is encrypted; passphrase required".into(),
        ));
    }

    match ppk.version {
        2 => {
            let pass_bytes = passphrase.unwrap_or("").as_bytes();
            let decrypted = if encrypted {
                if ppk.private_blob.len() % 16 != 0 {
                    return Err(PpkError::Invalid(
                        "PPK v2 encrypted private blob length is not a multiple of 16".into(),
                    ));
                }
                let mut h0 = Sha1::new();
                h0.update(0u32.to_be_bytes());
                h0.update(pass_bytes);
                let d0 = h0.finalize();

                let mut h1 = Sha1::new();
                h1.update(1u32.to_be_bytes());
                h1.update(pass_bytes);
                let d1 = h1.finalize();

                let mut key = Zeroizing::new([0u8; 32]);
                key[..20].copy_from_slice(&d0);
                key[20..].copy_from_slice(&d1[..12]);
                let iv = [0u8; 16];

                let mut buf = Zeroizing::new(ppk.private_blob.clone());
                Aes256CbcDec::new((&*key).into(), (&iv).into())
                    .decrypt_padded_mut::<NoPadding>(&mut buf)
                    .map_err(|_| PpkError::Invalid("PPK v2 AES-256-CBC decryption failed".into()))?;
                buf
            } else {
                Zeroizing::new(ppk.private_blob.clone())
            };

            let mut mac_key_hasher = Sha1::new();
            mac_key_hasher.update(PPK_V2_MAC_KEY_PREFIX);
            if encrypted {
                mac_key_hasher.update(pass_bytes);
            }
            let mac_key = Zeroizing::new(mac_key_hasher.finalize().to_vec());
            let mut mac = <HmacSha1 as Mac>::new_from_slice(&mac_key[..])
                .map_err(|_| PpkError::Invalid("HMAC-SHA1 init failed".into()))?;
            mac.update(&build_mac_payload(ppk, &decrypted));
            let actual_mac = mac.finalize().into_bytes();
            if !constant_time_eq(&actual_mac, &expected_mac) {
                return if encrypted {
                    Err(PpkError::PassphraseRequiredOrWrong(
                        "Incorrect passphrase for PPK v2 key (MAC mismatch)".into(),
                    ))
                } else {
                    Err(PpkError::Invalid("PPK v2 Private-MAC verification failed".into()))
                };
            }
            Ok(decrypted)
        }
        3 => {
            if !encrypted {
                let mut mac = <HmacSha256 as Mac>::new_from_slice(&[])
                    .map_err(|_| PpkError::Invalid("HMAC-SHA256 init failed".into()))?;
                mac.update(&build_mac_payload(ppk, &ppk.private_blob));
                let actual_mac = mac.finalize().into_bytes();
                if !constant_time_eq(&actual_mac, &expected_mac) {
                    return Err(PpkError::Invalid("PPK v3 Private-MAC verification failed".into()));
                }
                return Ok(Zeroizing::new(ppk.private_blob.clone()));
            }

            if ppk.private_blob.len() % 16 != 0 {
                return Err(PpkError::Invalid(
                    "PPK v3 encrypted private blob length is not a multiple of 16".into(),
                ));
            }
            let kdf = ppk
                .key_derivation
                .as_deref()
                .ok_or_else(|| PpkError::Invalid("Missing Key-Derivation header in encrypted PPK v3".into()))?;
            let alg = match kdf {
                "Argon2id" => Argon2Alg::Argon2id,
                "Argon2i" => Argon2Alg::Argon2i,
                "Argon2d" => Argon2Alg::Argon2d,
                other => {
                    return Err(PpkError::Unsupported(format!(
                        "Unsupported PPK v3 Key-Derivation '{other}'"
                    )));
                }
            };
            let mem = ppk
                .argon2_memory
                .ok_or_else(|| PpkError::Invalid("Missing Argon2-Memory".into()))?;
            let passes = ppk
                .argon2_passes
                .ok_or_else(|| PpkError::Invalid("Missing Argon2-Passes".into()))?;
            let parallelism = ppk
                .argon2_parallelism
                .ok_or_else(|| PpkError::Invalid("Missing Argon2-Parallelism".into()))?;
            let salt_hex = ppk
                .argon2_salt_hex
                .as_deref()
                .ok_or_else(|| PpkError::Invalid("Missing Argon2-Salt".into()))?;
            assert_argon2_work_factors(mem, passes, parallelism)?;
            let salt = parse_argon2_salt(salt_hex)?;

            let params = Argon2Params::new(mem, passes, parallelism, Some(80))
                .map_err(|e| PpkError::Invalid(format!("Invalid Argon2 parameters: {e}")))?;
            let argon2 = Argon2::new(alg, Argon2Version::V0x13, params);
            let mut derived = Zeroizing::new([0u8; 80]);
            argon2
                .hash_password_into(passphrase.unwrap_or("").as_bytes(), &salt, &mut *derived)
                .map_err(|e| PpkError::Invalid(format!("Argon2 KDF failed: {e}")))?;

            let cipher_key = &derived[0..32];
            let iv = &derived[32..48];
            let mac_key = &derived[48..80];

            let mut buf = Zeroizing::new(ppk.private_blob.clone());
            Aes256CbcDec::new(cipher_key.into(), iv.into())
                .decrypt_padded_mut::<NoPadding>(&mut buf)
                .map_err(|_| PpkError::Invalid("PPK v3 AES-256-CBC decryption failed".into()))?;

            let mut mac = <HmacSha256 as Mac>::new_from_slice(mac_key)
                .map_err(|_| PpkError::Invalid("HMAC-SHA256 init failed".into()))?;
            mac.update(&build_mac_payload(ppk, &buf));
            let actual_mac = mac.finalize().into_bytes();
            if !constant_time_eq(&actual_mac, &expected_mac) {
                return Err(PpkError::PassphraseRequiredOrWrong(
                    "Incorrect passphrase for PPK v3 key (MAC mismatch)".into(),
                ));
            }
            Ok(buf)
        }
        other => Err(PpkError::Unsupported(format!("Unsupported PPK version {other}"))),
    }
}

const ARGON2_MIN_MEMORY_KIB: u32 = 8;
const ARGON2_MAX_MEMORY_KIB: u32 = 65_536;
const ARGON2_MIN_PASSES: u32 = 1;
const ARGON2_MAX_PASSES: u32 = 128;
const ARGON2_MIN_PARALLELISM: u32 = 1;
const ARGON2_MAX_PARALLELISM: u32 = 4;
const ARGON2_MIN_SALT_BYTES: usize = 8;
const ARGON2_MAX_SALT_BYTES: usize = 64;

fn assert_argon2_work_factors(memory: u32, passes: u32, parallelism: u32) -> Result<(), PpkError> {
    if !(ARGON2_MIN_MEMORY_KIB..=ARGON2_MAX_MEMORY_KIB).contains(&memory)
        || !(ARGON2_MIN_PASSES..=ARGON2_MAX_PASSES).contains(&passes)
        || !(ARGON2_MIN_PARALLELISM..=ARGON2_MAX_PARALLELISM).contains(&parallelism)
    {
        return Err(PpkError::Unsupported(format!(
            "PPK Argon2 parameters exceed supported limits (memory {ARGON2_MIN_MEMORY_KIB}-{ARGON2_MAX_MEMORY_KIB} KiB, passes {ARGON2_MIN_PASSES}-{ARGON2_MAX_PASSES}, parallelism {ARGON2_MIN_PARALLELISM}-{ARGON2_MAX_PARALLELISM})"
        )));
    }
    Ok(())
}

fn parse_argon2_salt(salt_hex: &str) -> Result<Vec<u8>, PpkError> {
    let salt = decode_hex(salt_hex)?;
    if !(ARGON2_MIN_SALT_BYTES..=ARGON2_MAX_SALT_BYTES).contains(&salt.len()) {
        return Err(PpkError::Invalid(format!(
            "Malformed PPK Argon2 salt length {} (expected {ARGON2_MIN_SALT_BYTES}-{ARGON2_MAX_SALT_BYTES} bytes)",
            salt.len()
        )));
    }
    Ok(salt)
}

fn build_openssh_private_pem(
    public_blob: &[u8],
    private_inner: &[u8],
    comment: &str,
) -> Zeroizing<String> {
    let check_int: u32 = 0x1357_9bdf;
    let mut priv_section = Zeroizing::new(Vec::with_capacity(8 + private_inner.len() + comment.len() + 16));
    priv_section.extend_from_slice(&check_int.to_be_bytes());
    priv_section.extend_from_slice(&check_int.to_be_bytes());
    priv_section.extend_from_slice(private_inner);
    push_ssh_string(&mut priv_section, comment.as_bytes());
    let mut pad = 1u8;
    while priv_section.len() % 8 != 0 {
        priv_section.push(pad);
        pad = pad.wrapping_add(1);
    }

    let mut outer = Zeroizing::new(Vec::with_capacity(
        OPENSSH_MAGIC.len() + public_blob.len() + priv_section.len() + 64,
    ));
    outer.extend_from_slice(OPENSSH_MAGIC);
    push_ssh_string(&mut outer, b"none"); // ciphername
    push_ssh_string(&mut outer, b"none"); // kdfname
    push_ssh_string(&mut outer, &[]); // kdfoptions
    outer.extend_from_slice(&1u32.to_be_bytes()); // num keys
    push_ssh_string(&mut outer, public_blob);
    push_ssh_string(&mut outer, &priv_section);

    let b64 = Zeroizing::new(BASE64.encode(&outer[..]));
    let mut pem = Zeroizing::new(String::with_capacity(b64.len() + 128));
    pem.push_str("-----BEGIN OPENSSH PRIVATE KEY-----\n");
    for chunk in b64.as_bytes().chunks(70) {
        pem.push_str(std::str::from_utf8(chunk).expect("base64 is ascii"));
        pem.push('\n');
    }
    pem.push_str("-----END OPENSSH PRIVATE KEY-----\n");
    pem
}

/// Convert `ssh-ed25519` PPK public/private blobs to OpenSSH private key inner payload (`11b2-137`).
fn ed25519_private_inner(public_blob: &[u8], private_blob: &[u8]) -> Result<Zeroizing<Vec<u8>>, PpkError> {
    let mut pub_off = 0;
    let algo = read_ssh_string(public_blob, &mut pub_off)?;
    if algo != b"ssh-ed25519" {
        return Err(PpkError::Invalid("Public blob algorithm is not ssh-ed25519".into()));
    }
    let pub_key = read_ssh_string(public_blob, &mut pub_off)?;
    if pub_key.len() != 32 {
        return Err(PpkError::Invalid("Ed25519 public key must be 32 bytes".into()));
    }

    let mut priv_off = 0;
    let seed = read_ssh_string(private_blob, &mut priv_off)?;
    if seed.len() != 32 {
        return Err(PpkError::Invalid("Ed25519 private seed must be 32 bytes".into()));
    }

    let mut combined = Zeroizing::new(Vec::with_capacity(64));
    combined.extend_from_slice(seed);
    combined.extend_from_slice(pub_key);

    let mut inner = Zeroizing::new(Vec::with_capacity(128));
    push_ssh_string(&mut inner, b"ssh-ed25519");
    push_ssh_string(&mut inner, pub_key);
    push_ssh_string(&mut inner, &combined);
    Ok(inner)
}

/// Convert `ssh-rsa` PPK public/private blobs (`e, n, d, p, q, iqmp`) to OpenSSH inner payload (`11b2-138`).
fn rsa_private_inner(public_blob: &[u8], private_blob: &[u8]) -> Result<Zeroizing<Vec<u8>>, PpkError> {
    let mut pub_off = 0;
    let algo = read_ssh_string(public_blob, &mut pub_off)?;
    if algo != b"ssh-rsa" {
        return Err(PpkError::Invalid("Public blob algorithm is not ssh-rsa".into()));
    }
    let e = read_ssh_string(public_blob, &mut pub_off)?;
    let n = read_ssh_string(public_blob, &mut pub_off)?;

    let mut priv_off = 0;
    let d = read_ssh_string(private_blob, &mut priv_off)?;
    let p = read_ssh_string(private_blob, &mut priv_off)?;
    let q = read_ssh_string(private_blob, &mut priv_off)?;
    let iqmp = read_ssh_string(private_blob, &mut priv_off)?;

    let mut inner = Zeroizing::new(Vec::new());
    push_ssh_string(&mut inner, b"ssh-rsa");
    push_ssh_string(&mut inner, n);
    push_ssh_string(&mut inner, e);
    push_ssh_string(&mut inner, d);
    push_ssh_string(&mut inner, iqmp);
    push_ssh_string(&mut inner, p);
    push_ssh_string(&mut inner, q);
    Ok(inner)
}

/// Convert `ecdsa-sha2-nistp{256,384,521}` PPK blobs to OpenSSH inner payload.
fn ecdsa_private_inner(
    expected_algo: &str,
    public_blob: &[u8],
    private_blob: &[u8],
) -> Result<Zeroizing<Vec<u8>>, PpkError> {
    let mut pub_off = 0;
    let algo = read_ssh_string(public_blob, &mut pub_off)?;
    if algo != expected_algo.as_bytes() {
        return Err(PpkError::Invalid(format!(
            "Public blob algorithm mismatch for {expected_algo}"
        )));
    }
    let curve = read_ssh_string(public_blob, &mut pub_off)?;
    let q_point = read_ssh_string(public_blob, &mut pub_off)?;

    let mut priv_off = 0;
    let scalar = read_ssh_string(private_blob, &mut priv_off)?;

    let mut inner = Zeroizing::new(Vec::new());
    push_ssh_string(&mut inner, expected_algo.as_bytes());
    push_ssh_string(&mut inner, curve);
    push_ssh_string(&mut inner, q_point);
    push_ssh_string(&mut inner, scalar);
    Ok(inner)
}

/// Convert a PuTTY PPK v2/v3 key string into an unencrypted OpenSSH PEM private key (`11b2-133..138`).
pub fn convert_ppk_to_openssh_pem(
    ppk_text: &str,
    passphrase: Option<&str>,
) -> Result<Zeroizing<String>, PpkError> {
    let parsed = parse_ppk(ppk_text)?;
    let decrypted = decrypt_ppk_private_blob(&parsed, passphrase)?;
    let inner = match parsed.key_type.as_str() {
        "ssh-ed25519" => ed25519_private_inner(&parsed.public_blob, &decrypted)?,
        "ssh-rsa" => rsa_private_inner(&parsed.public_blob, &decrypted)?,
        "ecdsa-sha2-nistp256" | "ecdsa-sha2-nistp384" | "ecdsa-sha2-nistp521" => {
            ecdsa_private_inner(&parsed.key_type, &parsed.public_blob, &decrypted)?
        }
        other => {
            return Err(PpkError::Unsupported(format!(
                "Unsupported PPK key algorithm '{other}'"
            )));
        }
    };
    Ok(build_openssh_private_pem(
        &parsed.public_blob,
        &inner,
        &parsed.comment,
    ))
}

/// Rebuild clean PEM framing for a key whose newlines were collapsed to spaces,
/// escaped into literal `\n`/`\r\n`, or indented (`privateKeyNormalizer.cjs:57-85`, `11b2-143`).
/// Leaves encrypted legacy PEM (`Proc-Type:` / `DEK-Info:`) untouched.
pub fn repair_malformed_pem(text: &str) -> Option<Zeroizing<String>> {
    const LABELS: [&str; 6] = [
        "OPENSSH PRIVATE KEY",
        "RSA PRIVATE KEY",
        "DSA PRIVATE KEY",
        "EC PRIVATE KEY",
        "ENCRYPTED PRIVATE KEY",
        "PRIVATE KEY",
    ];
    let unescaped = text
        .replace("\\r\\n", "\n")
        .replace("\\n", "\n")
        .replace("\\r", "\n");

    let mut matched: Option<(&str, &str)> = None;
    for label in LABELS {
        let begin = format!("-----BEGIN {label}-----");
        let end = format!("-----END {label}-----");
        if let Some(start_idx) = unescaped.find(&begin) {
            let body_start = start_idx + begin.len();
            if let Some(rel_end) = unescaped[body_start..].find(&end) {
                matched = Some((label, &unescaped[body_start..body_start + rel_end]));
                break;
            }
        }
    }
    let (label, body) = matched?;
    let lower_body = body.to_ascii_lowercase();
    if lower_body.contains("proc-type:") || lower_body.contains("dek-info:") {
        return None;
    }

    let base64: String = body
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '='))
        .collect();
    if base64.is_empty() {
        return None;
    }

    let mut out = Zeroizing::new(String::with_capacity(base64.len() + 96));
    out.push_str("-----BEGIN ");
    out.push_str(label);
    out.push_str("-----\n");
    for chunk in base64.as_bytes().chunks(64) {
        out.push_str(std::str::from_utf8(chunk).expect("base64 is ascii"));
        out.push('\n');
    }
    out.push_str("-----END ");
    out.push_str(label);
    out.push_str("-----\n");
    Some(out)
}

/// Normalize private key text for SSH authentication (`privateKeyNormalizer.cjs`, `11b2-145`):
/// - Transparently converts PuTTY PPK v2/v3 keys into unencrypted OpenSSH PEM.
/// - Unlocks traditional RSA PEM using the cipher in its DEK-Info header.
/// - Repairs mangled PEM blocks (literal `\n`, collapsed spaces, indented lines).
/// - Strips UTF-8 BOM and normalizes CRLF/CR line endings on PEM keys.
/// - Rejects public-only keys or non-key garbage without echoing raw key content.
pub fn normalize_private_key_for_ssh(
    key_text: &str,
    passphrase: Option<&str>,
) -> Result<(Zeroizing<String>, Option<String>), PrivateKeyNormalizeError> {
    let cleaned = Zeroizing::new(strip_bom_and_normalize_lf(key_text));
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return Err(PrivateKeyNormalizeError::Invalid(
            "Private key content is empty".into(),
        ));
    }

    if is_ppk_private_key(trimmed) {
        let converted = convert_ppk_to_openssh_pem(trimmed, passphrase).map_err(|err| match err {
            PpkError::PassphraseRequiredOrWrong(msg) => PrivateKeyNormalizeError::Passphrase(msg),
            PpkError::Unsupported(msg) => PrivateKeyNormalizeError::Unsupported(msg),
            PpkError::Invalid(msg) => PrivateKeyNormalizeError::Invalid(msg),
        })?;
        // Converted OpenSSH PEM is already decrypted (unencrypted), so no passphrase is needed downstream.
        return Ok((converted, None));
    }

    if trimmed.starts_with("ssh-")
        || trimmed.starts_with("ecdsa-sha2-")
        || trimmed.starts_with("sk-")
        || trimmed.contains("-----BEGIN PUBLIC KEY-----")
        || trimmed.contains("-----BEGIN SSH2 PUBLIC KEY-----")
    {
        return Err(PrivateKeyNormalizeError::Invalid(
            "Input appears to be a public key rather than a private key".into(),
        ));
    }

    if !trimmed.contains("-----BEGIN ") || !trimmed.contains("PRIVATE KEY-----") {
        return Err(PrivateKeyNormalizeError::Invalid(
            "Unrecognized private key format (expected OpenSSH/PEM or PuTTY PPK)".into(),
        ));
    }

    if legacy_rsa_pem::has_headers(trimmed) {
        return legacy_rsa_pem::unlock(trimmed, passphrase).map(|pem| (pem, None));
    }

    let mut normalized_pem = Zeroizing::new(trimmed.to_string());
    normalized_pem.push('\n');
    if russh::keys::decode_secret_key(trimmed, passphrase).is_err() {
        if let Some(repaired) = repair_malformed_pem(trimmed) {
            normalized_pem = repaired;
        }
    }

    // russh chooses the PKCS#8 decoder by password presence, ignoring the PEM label.
    // A referenced file can become unencrypted while its old passphrase is cached.
    if normalized_pem.starts_with("-----BEGIN PRIVATE KEY-----\n") {
        return Ok((normalized_pem, None));
    }
    if passphrase.is_none()
        && normalized_pem.starts_with("-----BEGIN ENCRYPTED PRIVATE KEY-----\n")
        && pkcs8::SecretDocument::from_pem(&normalized_pem).is_ok_and(|(_, doc)| {
            doc.decode_msg::<pkcs8::EncryptedPrivateKeyInfoRef<'_>>().is_ok()
        })
    {
        return Err(PrivateKeyNormalizeError::Passphrase(
            "Encrypted PKCS#8 private key requires a passphrase".into(),
        ));
    }
    Ok((normalized_pem, passphrase.map(str::to_string)))
}


#[cfg(test)]
#[path = "ppk_converter_tests.rs"]
mod tests;
