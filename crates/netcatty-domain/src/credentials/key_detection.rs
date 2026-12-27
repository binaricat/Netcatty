use super::*;

// Electron's String.trim also strips U+FEFF around pasted labels and key
// material. Never apply this to the passphrase or the user's source path.
pub fn key_padding(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

pub fn trim_key_field(value: &str) -> &str {
    value.trim_matches(key_padding)
}

pub(super) const ECDSA_CURVES: &[(&str, u32)] = &[
    ("ecdsa-sha2-nistp256", 256),
    ("ecdsa-sha2-nistp384", 384),
    ("ecdsa-sha2-nistp521", 521),
];

// DER OID byte sequences (id-RSAEncryption, id-ecPublicKey, id-Ed25519, secp256r1/384r1/521r1).
pub(super) const RSA_OID: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01];
pub(super) const EC_PUBLIC_KEY_OID: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
pub(super) const ED25519_OID: &[u8] = &[0x2b, 0x65, 0x70];
pub(super) const EC_CURVE_OIDS: &[(&[u8], u32)] = &[
    (&[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07], 256),
    (&[0x2b, 0x81, 0x04, 0x00, 0x22], 384),
    (&[0x2b, 0x81, 0x04, 0x00, 0x23], 521),
];

pub(super) fn contains_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

pub(super) fn decode_pem_base64_body(pem: &str) -> Option<Vec<u8>> {
    let body: String = pem
        .lines()
        .filter(|line| !line.contains("-----"))
        .flat_map(|line| line.chars().filter(|c| !c.is_whitespace()))
        .collect();
    if body.is_empty() {
        return None;
    }
    BASE64.decode(body).ok()
}

pub(super) fn read_ssh_string(binary: &[u8], offset: usize) -> Option<(&[u8], usize)> {
    if offset.checked_add(4)? > binary.len() {
        return None;
    }
    let len = u32::from_be_bytes([
        binary[offset],
        binary[offset + 1],
        binary[offset + 2],
        binary[offset + 3],
    ]) as usize;
    let end = offset.checked_add(4)?.checked_add(len)?;
    if end > binary.len() {
        return None;
    }
    Some((&binary[offset + 4..end], end))
}

/// Decode an `openssh-key-v1\0` private-key binary blob and read its embedded public-key algorithm
/// (`domain/keyTypeDetect.ts:72-95`).
pub fn detect_from_openssh_body(binary: &[u8]) -> Option<SshKeyTypeInfo> {
    const MAGIC: &[u8] = b"openssh-key-v1\0";
    if !binary.starts_with(MAGIC) {
        return None;
    }
    let mut offset = MAGIC.len();
    for _ in 0..3 {
        let (_, end) = read_ssh_string(binary, offset)?; // cipher, KDF, KDF options
        offset = end;
    }
    if offset.checked_add(4)? > binary.len() || &binary[offset..offset + 4] == &[0, 0, 0, 0] {
        return None;
    }
    let (pub_blob, _) = read_ssh_string(binary, offset + 4)?;
    let (alg_bytes, _) = read_ssh_string(pub_blob, 0)?;
    let algorithm = std::str::from_utf8(alg_bytes).ok()?;
    match algorithm {
        "sk-ssh-ed25519@openssh.com" => Some(SshKeyTypeInfo {
            key_type: crate::models::KeyType::Ed25519Sk,
            key_size: None,
        }),
        "sk-ecdsa-sha2-nistp256@openssh.com" => Some(SshKeyTypeInfo {
            key_type: crate::models::KeyType::EcdsaSk,
            key_size: Some(256),
        }),
        "ssh-ed25519" => Some(SshKeyTypeInfo {
            key_type: crate::models::KeyType::Ed25519,
            key_size: None,
        }),
        "ssh-rsa" => Some(SshKeyTypeInfo {
            key_type: crate::models::KeyType::Rsa,
            key_size: None,
        }),
        other => ECDSA_CURVES
            .iter()
            .find(|(name, _)| *name == other)
            .map(|(_, size)| SshKeyTypeInfo {
                key_type: crate::models::KeyType::Ecdsa,
                key_size: Some(*size),
            }),
    }
}

pub(super) fn detect_from_der_body(binary: &[u8]) -> Option<SshKeyTypeInfo> {
    if contains_subslice(binary, ED25519_OID) {
        return Some(SshKeyTypeInfo {
            key_type: crate::models::KeyType::Ed25519,
            key_size: None,
        });
    }
    if contains_subslice(binary, RSA_OID) {
        return Some(SshKeyTypeInfo {
            key_type: crate::models::KeyType::Rsa,
            key_size: None,
        });
    }
    if contains_subslice(binary, EC_PUBLIC_KEY_OID) {
        let key_size = EC_CURVE_OIDS
            .iter()
            .find(|(oid, _)| contains_subslice(binary, oid))
            .map(|(_, size)| *size);
        return Some(SshKeyTypeInfo {
            key_type: crate::models::KeyType::Ecdsa,
            key_size,
        });
    }
    None
}

pub(super) fn detect_from_private_key(private_key: &str) -> Option<SshKeyTypeInfo> {
    let pk = private_key.to_ascii_lowercase();
    if pk.contains("openssh private key") {
        if let Some(binary) = decode_pem_base64_body(private_key) {
            if let Some(info) = detect_from_openssh_body(&binary) {
                return Some(info);
            }
        }
    }
    if pk.contains("begin ") && pk.contains("private key") {
        if let Some(binary) = decode_pem_base64_body(private_key) {
            if let Some(info) = detect_from_der_body(&binary) {
                return Some(info);
            }
        }
    }
    if pk.contains("rsa") {
        return Some(SshKeyTypeInfo {
            key_type: crate::models::KeyType::Rsa,
            key_size: None,
        });
    }
    if pk.contains("ecdsa") || pk.contains("ec ") || pk.contains("ec private") {
        return Some(SshKeyTypeInfo {
            key_type: crate::models::KeyType::Ecdsa,
            key_size: None,
        });
    }
    if pk.contains("ed25519") {
        return Some(SshKeyTypeInfo {
            key_type: crate::models::KeyType::Ed25519,
            key_size: None,
        });
    }
    None
}

pub(super) fn detect_from_public_key(public_key: &str) -> Option<SshKeyTypeInfo> {
    let algorithm = public_key.split_whitespace().next()?.to_ascii_lowercase();
    if algorithm.starts_with("sk-ssh-ed25519") {
        return Some(SshKeyTypeInfo {
            key_type: crate::models::KeyType::Ed25519Sk,
            key_size: None,
        });
    }
    if algorithm.starts_with("sk-ecdsa-") {
        return Some(SshKeyTypeInfo {
            key_type: crate::models::KeyType::EcdsaSk,
            key_size: Some(256),
        });
    }
    for (curve, size) in ECDSA_CURVES {
        if algorithm.contains(curve) {
            return Some(SshKeyTypeInfo {
                key_type: crate::models::KeyType::Ecdsa,
                key_size: Some(*size),
            });
        }
    }
    if algorithm.contains("ed25519") {
        return Some(SshKeyTypeInfo {
            key_type: crate::models::KeyType::Ed25519,
            key_size: None,
        });
    }
    if algorithm.contains("rsa") {
        return Some(SshKeyTypeInfo {
            key_type: crate::models::KeyType::Rsa,
            key_size: None,
        });
    }
    None
}

/// Detect SSH key type & size (`domain/keyTypeDetect.ts:154-164`).
/// Private-key evidence wins; public key is fallback; unrecognizable defaults to `ED25519`.
pub fn detect_ssh_key_type(private_key: Option<&str>, public_key: Option<&str>) -> SshKeyTypeInfo {
    if let Some(pk) = private_key.filter(|s| !s.trim().is_empty()) {
        if let Some(info) = detect_from_private_key(pk) {
            return info;
        }
    }
    if let Some(pubk) = public_key.filter(|s| !s.trim().is_empty()) {
        if let Some(info) = detect_from_public_key(pubk) {
            return info;
        }
    }
    SshKeyTypeInfo {
        key_type: crate::models::KeyType::Ed25519,
        key_size: None,
    }
}

// ============================================================================
// Known Hosts & Certificate Public Key Fingerprinting (`domain/knownHosts.ts`,
// `domain/sshPublicKey.shared.cjs`, `10a-079`, `10a-080`, `10a-083`)
// ============================================================================

/// Extract the underlying public-key wire blob from an OpenSSH v00/v01 host/user certificate
/// (`domain/sshPublicKey.shared.cjs:8-82`). Returns `None` if not a valid certificate.
pub fn extract_certificate_public_key(blob: &[u8]) -> Option<Vec<u8>> {
    let mut offset = 0usize;
    let skip = |off: &mut usize, len: usize| -> Option<()> {
        let next = off.checked_add(len)?;
        if next > blob.len() {
            return None;
        }
        *off = next;
        Some(())
    };
    let read_str = |off: &mut usize| -> Option<&[u8]> {
        let (bytes, end) = read_ssh_string(blob, *off)?;
        *off = end;
        Some(bytes)
    };

    let type_bytes = read_str(&mut offset)?;
    if type_bytes.len() > 128 {
        return None;
    }
    let cert_type = std::str::from_utf8(type_bytes).ok()?;
    let (prefix, v01) = if let Some(p) = cert_type.strip_suffix("-cert-v01@openssh.com") {
        (p, true)
    } else if let Some(p) = cert_type.strip_suffix("-cert-v00@openssh.com") {
        (p, false)
    } else {
        return None;
    };

    let base_type = match prefix {
        "rsa-sha2-256" | "rsa-sha2-512" | "ssh-rsa" => "ssh-rsa",
        "ssh-dss" => "ssh-dss",
        "ssh-ed25519" => "ssh-ed25519",
        "sk-ssh-ed25519" => "sk-ssh-ed25519@openssh.com",
        "sk-ecdsa-sha2-nistp256" => "sk-ecdsa-sha2-nistp256@openssh.com",
        "ecdsa-sha2-nistp256" => "ecdsa-sha2-nistp256",
        "ecdsa-sha2-nistp384" => "ecdsa-sha2-nistp384",
        "ecdsa-sha2-nistp521" => "ecdsa-sha2-nistp521",
        _ => return None,
    };
    let fields: usize = match base_type {
        "ssh-rsa" | "sk-ssh-ed25519@openssh.com" | "ecdsa-sha2-nistp256" | "ecdsa-sha2-nistp384"
        | "ecdsa-sha2-nistp521" => 2,
        "ssh-dss" => 4,
        "ssh-ed25519" => 1,
        "sk-ecdsa-sha2-nistp256@openssh.com" => 3,
        _ => return None,
    };

    if v01 {
        read_str(&mut offset)?; // nonce
    }
    let key_start = offset;
    for i in 0..fields {
        let field = read_str(&mut offset)?;
        let is_application = base_type.starts_with("sk-") && i == fields - 1;
        if field.is_empty() && !is_application {
            return None;
        }
        if i == 0 && base_type.contains("ed25519") && field.len() != 32 {
            return None;
        }
        if i == 0 && base_type.contains("ecdsa") {
            let curve = base_type
                .strip_prefix("sk-")
                .unwrap_or(base_type)
                .strip_suffix("@openssh.com")
                .unwrap_or(base_type)
                .strip_prefix("ecdsa-sha2-")
                .unwrap_or("");
            if field.len() > 8 || std::str::from_utf8(field).ok() != Some(curve) {
                return None;
            }
        }
    }
    let key_end = offset;

    if v01 {
        skip(&mut offset, 8)?; // serial
    }
    skip(&mut offset, 4)?; // host/user type
    read_str(&mut offset)?; // key ID
    read_str(&mut offset)?; // principals
    skip(&mut offset, 16)?; // validity
    read_str(&mut offset)?; // critical options / v00 constraints
    read_str(&mut offset)?; // extensions / v00 nonce
    read_str(&mut offset)?; // reserved
    let sig_key = read_str(&mut offset)?;
    let sig = read_str(&mut offset)?;
    if sig_key.is_empty() || sig.is_empty() || offset != blob.len() {
        return None;
    }

    let mut out = Vec::with_capacity(4 + base_type.len() + (key_end - key_start));
    out.extend_from_slice(&(base_type.len() as u32).to_be_bytes());
    out.extend_from_slice(base_type.as_bytes());
    out.extend_from_slice(&blob[key_start..key_end]);
    Some(out)
}

pub(super) fn sha256_unpadded_base64(bytes: &[u8]) -> String {
    use base64::engine::general_purpose::STANDARD_NO_PAD;
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    STANDARD_NO_PAD.encode(digest)
}

pub(super) fn is_ssh_key_type_prefix(token: &str) -> bool {
    token.starts_with("ssh-") || token.starts_with("ecdsa-") || token.starts_with("sk-")
}

pub(super) fn decode_ssh_base64(blob: &str) -> Option<Vec<u8>> {
    BASE64.decode(blob).or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(blob)).ok()
}

pub(crate) fn is_typed_ssh_blob(key_type: &str, blob: &str) -> bool {
    is_ssh_key_type_prefix(key_type) && decode_ssh_base64(blob).is_some_and(|bytes| {
        read_ssh_string(&bytes, 0).is_some_and(|(name, end)| name == key_type.as_bytes() && end < bytes.len())
    })
}

