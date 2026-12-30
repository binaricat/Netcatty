use super::*;

pub(super) const AES_SBOX: [u8; 256] = [
    0x63, 0x7c, 0x77, 0x7b, 0xf2, 0x6b, 0x6f, 0xc5, 0x30, 0x01, 0x67, 0x2b, 0xfe, 0xd7, 0xab, 0x76,
    0xca, 0x82, 0xc9, 0x7d, 0xfa, 0x59, 0x47, 0xf0, 0xad, 0xd4, 0xa2, 0xaf, 0x9c, 0xa4, 0x72, 0xc0,
    0xb7, 0xfd, 0x93, 0x26, 0x36, 0x3f, 0xf7, 0xcc, 0x34, 0xa5, 0xe5, 0xf1, 0x71, 0xd8, 0x31, 0x15,
    0x04, 0xc7, 0x23, 0xc3, 0x18, 0x96, 0x05, 0x9a, 0x07, 0x12, 0x80, 0xe2, 0xeb, 0x27, 0xb2, 0x75,
    0x09, 0x83, 0x2c, 0x1a, 0x1b, 0x6e, 0x5a, 0xa0, 0x52, 0x3b, 0xd6, 0xb3, 0x29, 0xe3, 0x2f, 0x84,
    0x53, 0xd1, 0x00, 0xed, 0x20, 0xfc, 0xb1, 0x5b, 0x6a, 0xcb, 0xbe, 0x39, 0x4a, 0x4c, 0x58, 0xcf,
    0xd0, 0xef, 0xaa, 0xfb, 0x43, 0x4d, 0x33, 0x85, 0x45, 0xf9, 0x02, 0x7f, 0x50, 0x3c, 0x9f, 0xa8,
    0x51, 0xa3, 0x40, 0x8f, 0x92, 0x9d, 0x38, 0xf5, 0xbc, 0xb6, 0xda, 0x21, 0x10, 0xff, 0xf3, 0xd2,
    0xcd, 0x0c, 0x13, 0xec, 0x5f, 0x97, 0x44, 0x17, 0xc4, 0xa7, 0x7e, 0x3d, 0x64, 0x5d, 0x19, 0x73,
    0x60, 0x81, 0x4f, 0xdc, 0x22, 0x2a, 0x90, 0x88, 0x46, 0xee, 0xb8, 0x14, 0xde, 0x5e, 0x0b, 0xdb,
    0xe0, 0x32, 0x3a, 0x0a, 0x49, 0x06, 0x24, 0x5c, 0xc2, 0xd3, 0xac, 0x62, 0x91, 0x95, 0xe4, 0x79,
    0xe7, 0xc8, 0x37, 0x6d, 0x8d, 0xd5, 0x4e, 0xa9, 0x6c, 0x56, 0xf4, 0xea, 0x65, 0x7a, 0xae, 0x08,
    0xba, 0x78, 0x25, 0x2e, 0x1c, 0xa6, 0xb4, 0xc6, 0xe8, 0xdd, 0x74, 0x1f, 0x4b, 0xbd, 0x8b, 0x8a,
    0x70, 0x3e, 0xb5, 0x66, 0x48, 0x03, 0xf6, 0x0e, 0x61, 0x35, 0x57, 0xb9, 0x86, 0xc1, 0x1d, 0x9e,
    0xe1, 0xf8, 0x98, 0x11, 0x69, 0xd9, 0x8e, 0x94, 0x9b, 0x1e, 0x87, 0xe9, 0xce, 0x55, 0x28, 0xdf,
    0x8c, 0xa1, 0x89, 0x0d, 0xbf, 0xe6, 0x42, 0x68, 0x41, 0x99, 0x2d, 0x0f, 0xb0, 0x54, 0xbb, 0x16,
];

pub(super) const AES_RCON: [u8; 11] = [
    0x00, 0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80, 0x1b, 0x36,
];

pub(super) const MOBA_WEAK_KEY_ALPHABET: &[u8] =
    b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz+/";

pub(super) fn aes_sub_word(value: u32) -> u32 {
    (u32::from(AES_SBOX[(value >> 24) as usize]) << 24)
        | (u32::from(AES_SBOX[((value >> 16) & 0xff) as usize]) << 16)
        | (u32::from(AES_SBOX[((value >> 8) & 0xff) as usize]) << 8)
        | u32::from(AES_SBOX[(value & 0xff) as usize])
}

pub(super) fn expand_aes256_key(key: &[u8; 32]) -> [u32; 60] {
    let mut w = [0u32; 60];
    for i in 0..8 {
        w[i] = u32::from_be_bytes([
            key[i * 4],
            key[i * 4 + 1],
            key[i * 4 + 2],
            key[i * 4 + 3],
        ]);
    }
    for i in 8..60 {
        let mut temp = w[i - 1];
        if i % 8 == 0 {
            temp = aes_sub_word(temp.rotate_left(8)) ^ (u32::from(AES_RCON[i / 8]) << 24);
        } else if i % 8 == 4 {
            temp = aes_sub_word(temp);
        }
        w[i] = w[i - 8] ^ temp;
    }
    w
}

pub(super) fn aes_xtime(value: u8) -> u8 {
    (value << 1) ^ if (value & 0x80) != 0 { 0x1b } else { 0 }
}

pub(super) fn aes256_encrypt_block_with_round_keys(round_keys: &[u32; 60], block: &[u8; 16]) -> [u8; 16] {
    let mut state = *block;

    let add_round_key = |state: &mut [u8; 16], round: usize| {
        for c in 0..4 {
            let word = round_keys[round * 4 + c].to_be_bytes();
            let offset = c * 4;
            state[offset] ^= word[0];
            state[offset + 1] ^= word[1];
            state[offset + 2] ^= word[2];
            state[offset + 3] ^= word[3];
        }
    };
    let sub_bytes = |state: &mut [u8; 16]| {
        for b in state.iter_mut() {
            *b = AES_SBOX[*b as usize];
        }
    };
    let shift_rows = |state: &mut [u8; 16]| {
        let r1 = [state[1], state[5], state[9], state[13]];
        state[1] = r1[1];
        state[5] = r1[2];
        state[9] = r1[3];
        state[13] = r1[0];

        let r2 = [state[2], state[6], state[10], state[14]];
        state[2] = r2[2];
        state[6] = r2[3];
        state[10] = r2[0];
        state[14] = r2[1];

        let r3 = [state[3], state[7], state[11], state[15]];
        state[3] = r3[3];
        state[7] = r3[0];
        state[11] = r3[1];
        state[15] = r3[2];
    };
    let mix_columns = |state: &mut [u8; 16]| {
        for c in 0..4 {
            let off = c * 4;
            let a0 = state[off];
            let a1 = state[off + 1];
            let a2 = state[off + 2];
            let a3 = state[off + 3];
            state[off] = aes_xtime(a0) ^ aes_xtime(a1) ^ a1 ^ a2 ^ a3;
            state[off + 1] = a0 ^ aes_xtime(a1) ^ aes_xtime(a2) ^ a2 ^ a3;
            state[off + 2] = a0 ^ a1 ^ aes_xtime(a2) ^ aes_xtime(a3) ^ a3;
            state[off + 3] = aes_xtime(a0) ^ a0 ^ a1 ^ a2 ^ aes_xtime(a3);
        }
    };

    add_round_key(&mut state, 0);
    for round in 1..14 {
        sub_bytes(&mut state);
        shift_rows(&mut state);
        mix_columns(&mut state);
        add_round_key(&mut state, round);
    }
    sub_bytes(&mut state);
    shift_rows(&mut state);
    add_round_key(&mut state, 14);
    state
}

pub(super) fn aes256_encrypt_block(key: &[u8; 32], block: &[u8; 16]) -> [u8; 16] {
    aes256_encrypt_block_with_round_keys(&expand_aes256_key(key), block)
}

pub(super) fn aes256_cfb8_decrypt(key: &[u8; 32], iv: &[u8; 16], ciphertext: &[u8]) -> Vec<u8> {
    let round_keys = expand_aes256_key(key);
    let mut shift = *iv;
    let mut out = Vec::with_capacity(ciphertext.len());
    for &byte in ciphertext {
        let encrypted = aes256_encrypt_block_with_round_keys(&round_keys, &shift);
        out.push(byte ^ encrypted[0]);
        shift.copy_within(1..16, 0);
        shift[15] = byte;
    }
    out
}

pub(super) fn decode_moba_base64(input: &str, alt_chars: bool) -> Vec<u8> {
    let mut normalized = String::with_capacity(input.len());
    for ch in input.chars() {
        if ch.is_whitespace() {
            continue;
        }
        if alt_chars {
            match ch {
                '@' => normalized.push('+'),
                '_' => normalized.push('/'),
                _ => normalized.push(ch),
            }
        } else {
            normalized.push(ch);
        }
    }
    if normalized.is_empty() {
        return Vec::new();
    }
    let rem = normalized.len() % 4;
    if rem == 1 {
        return Vec::new();
    }
    let pad = (4 - rem) % 4;
    for _ in 0..pad {
        normalized.push('=');
    }
    let eq_count = normalized.bytes().rev().take_while(|&b| b == b'=').count();
    if eq_count > 2 {
        return Vec::new();
    }
    let body_len = normalized.len() - eq_count;
    if !normalized.as_bytes()[..body_len]
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || *b == b'+' || *b == b'/')
    {
        return Vec::new();
    }
    let lenient = GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        GeneralPurposeConfig::new()
            .with_decode_allow_trailing_bits(true)
            .with_decode_padding_mode(DecodePaddingMode::Indifferent),
    );
    lenient.decode(normalized.as_bytes()).unwrap_or_default()
}

pub(super) fn moba_repeat_to_length(value: &str, min_length: usize) -> String {
    if value.is_empty() {
        return String::new();
    }
    let mut out = value.to_owned();
    while out.encode_utf16().count() < min_length {
        out.push_str(value);
    }
    out
}

pub(super) fn moba_craft_weak_key(key_space: [&str; 4]) -> [u8; 16] {
    let mut key = *b"0d5e9n1348/U2+67";
    for i in 0..key.len() {
        let source = key_space[(i + 1) % key_space.len()];
        if let Some(code) = source.encode_utf16().nth(i) {
            if code <= 0xff {
                let b = code as u8;
                if !key.contains(&b) && MOBA_WEAK_KEY_ALPHABET.contains(&b) {
                    key[i] = b;
                }
            }
        }
    }
    key
}

pub fn craft_moba_session_p_key(session_p: &str) -> [u8; 16] {
    let s = moba_repeat_to_length(session_p, 20);
    let upper = s.to_uppercase();
    let lower = s.to_lowercase();
    moba_craft_weak_key([&upper, &upper, &lower, &lower])
}

pub fn craft_moba_connection_key(
    sys_username: &str,
    sys_hostname: &str,
    conn_username: &str,
    conn_hostname: &str,
) -> [u8; 16] {
    let s1 = moba_repeat_to_length(&format!("{sys_username}{sys_hostname}"), 20);
    let s2 = moba_repeat_to_length(&format!("{conn_username}{conn_hostname}"), 20);
    let s1_up = s1.to_uppercase();
    let s2_up = s2.to_uppercase();
    let s1_low = s1.to_lowercase();
    let s2_low = s2.to_lowercase();
    moba_craft_weak_key([&s1_up, &s2_up, &s1_low, &s2_low])
}

pub fn decrypt_moba_weak_cipher(ciphertext: &str, key: &[u8; 16]) -> Option<Vec<u8>> {
    let mut filtered = Vec::new();
    for code in ciphertext.encode_utf16() {
        if code <= 0xff {
            let b = code as u8;
            if key.contains(&b) {
                filtered.push(b);
            }
        }
    }
    if filtered.is_empty() || !filtered.len().is_multiple_of(2) {
        return None;
    }
    let mut working = *key;
    let mut plaintext = Vec::with_capacity(filtered.len() / 2);
    for pair in filtered.chunks_exact(2) {
        let low = working.iter().position(|&b| b == pair[0])?;
        working.rotate_right(1);
        let high = working.iter().position(|&b| b == pair[1])?;
        working.rotate_right(1);
        plaintext.push(((high << 4) + low) as u8);
    }
    Some(plaintext)
}

pub fn decode_moba_plaintext(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return None;
    }
    let slice = if let Some(nul) = bytes.iter().position(|&b| b == 0) {
        if nul == 0 || bytes[nul..].iter().any(|&b| b != 0) {
            return None;
        }
        &bytes[..nul]
    } else {
        bytes
    };
    if slice.is_empty() {
        return None;
    }
    if slice.iter().any(|&b| b < 0x20 && b != 0x09) {
        return None;
    }
    std::str::from_utf8(slice).ok().map(ToOwned::to_owned)
}

pub(super) fn decrypt_moba_master_password_cipher(ciphertext: &str, master_password: &str) -> Option<Vec<u8>> {
    let digest = Sha512::digest(master_password.as_bytes());
    let key: [u8; 32] = digest[..32].try_into().ok()?;
    let utf16_len = ciphertext.encode_utf16().count();
    if ciphertext.starts_with("_@") && utf16_len >= 20 {
        let mut iv = [0u8; 16];
        for (dst, code) in iv.iter_mut().zip(ciphertext.encode_utf16().skip(2).take(16)) {
            *dst = (code & 0xff) as u8;
        }
        let decoded = decode_moba_base64(ciphertext, true);
        let body = decoded.get(15..)?;
        if body.is_empty() {
            return None;
        }
        return Some(aes256_cfb8_decrypt(&key, &iv, body));
    }
    let standard = decode_moba_base64(ciphertext, false);
    if standard.is_empty() {
        return None;
    }
    let iv = aes256_encrypt_block(&key, &[0u8; 16]);
    Some(aes256_cfb8_decrypt(&key, &iv, &standard))
}

#[derive(Debug, Clone, Copy, Default)]
pub struct MobaStoredSecretInput<'a> {
    pub ciphertext: &'a str,
    pub master_password: Option<&'a str>,
    pub session_p: Option<&'a str>,
    pub sys_username: Option<&'a str>,
    pub sys_hostname: Option<&'a str>,
    pub conn_username: Option<&'a str>,
    pub conn_hostname: Option<&'a str>,
}

pub fn decrypt_moba_stored_secret(input: MobaStoredSecretInput<'_>) -> Option<String> {
    let ciphertext = input.ciphertext.trim();
    if ciphertext.is_empty() {
        return None;
    }
    if let Some(master_password) = input.master_password.filter(|s| !s.is_empty()) {
        let plain = decrypt_moba_master_password_cipher(ciphertext, master_password)?;
        return decode_moba_plaintext(&plain);
    }
    if let (Some(cu), Some(ch), Some(su), Some(sh)) = (
        input.conn_username.filter(|s| !s.is_empty()),
        input.conn_hostname.filter(|s| !s.is_empty()),
        input.sys_username.filter(|s| !s.is_empty()),
        input.sys_hostname.filter(|s| !s.is_empty()),
    ) {
        if let Some(weak) =
            decrypt_moba_weak_cipher(ciphertext, &craft_moba_connection_key(su, sh, cu, ch))
        {
            if let Some(decoded) = decode_moba_plaintext(&weak) {
                return Some(decoded);
            }
        }
    }
    if let Some(session_p) = input.session_p.filter(|s| !s.is_empty()) {
        let weak = decrypt_moba_weak_cipher(ciphertext, &craft_moba_session_p_key(session_p))?;
        return decode_moba_plaintext(&weak);
    }
    None
}

pub(super) struct ParsedMobaPasswordKey<'a> {
    pub(super) protocol: Option<String>,
    pub(super) username: Option<&'a str>,
    pub(super) hostname: Option<&'a str>,
}

pub(super) fn parse_moba_password_key(raw: &str) -> ParsedMobaPasswordKey<'_> {
    let (protocol, stripped) = if let Some(colon) = raw.find(':') {
        let prefix = &raw[..colon];
        let alpha_len = prefix
            .bytes()
            .take_while(|b| b.is_ascii_alphabetic())
            .count();
        if alpha_len > 0 && prefix[alpha_len..].bytes().all(|b| b.is_ascii_digit()) {
            (
                Some(prefix[..alpha_len].to_ascii_lowercase()),
                &raw[colon + 1..],
            )
        } else {
            (None, raw)
        }
    } else {
        (None, raw)
    };

    if let Some(at) = stripped.rfind('@') {
        if at == 0 && stripped.len() > 1 {
            return ParsedMobaPasswordKey {
                protocol,
                username: None,
                hostname: Some(&stripped[1..]),
            };
        }
        if at > 0 && at < stripped.len() - 1 {
            return ParsedMobaPasswordKey {
                protocol,
                username: Some(&stripped[..at]),
                hostname: Some(&stripped[at + 1..]),
            };
        }
    } else if !stripped.is_empty() && protocol.is_some() {
        return ParsedMobaPasswordKey {
            protocol,
            username: None,
            hostname: Some(stripped),
        };
    }

    ParsedMobaPasswordKey {
        protocol,
        username: None,
        hostname: None,
    }
}

pub(super) fn moba_protocol_prefix_for_host(host: &Host) -> (&'static str, u16) {
    match host.protocol.as_ref().and_then(|p| p.built_in()) {
        Some(BuiltInHostProtocol::Rdp) => ("rdp", 3389),
        Some(BuiltInHostProtocol::Vnc) => ("vnc", 5900),
        _ => ("ssh", 22),
    }
}

pub(super) fn lookup_moba_plaintext<'a>(
    host: &Host,
    passwords: &'a [(String, String)],
    credentials_by_user: &'a BTreeMap<String, Vec<String>>,
) -> Option<&'a str> {
    let username = host.username.trim();
    let domain = if host.protocol == Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Rdp)) {
        host.rdp_config
            .as_ref()
            .and_then(|r| r.domain.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    } else {
        None
    };
    let domain_username = domain
        .filter(|_| !username.is_empty())
        .map(|d| format!("{d}\\{username}"));
    let hostname = &host.hostname;
    let (prefix, default_port) = moba_protocol_prefix_for_host(host);
    let port = host.port.unwrap_or(default_port);

    let mut exact_keys = Vec::new();
    if let Some(ref du) = domain_username {
        exact_keys.push(format!("{du}@{hostname}"));
        exact_keys.push(format!("{prefix}{port}:{du}@{hostname}"));
        exact_keys.push(format!("{prefix}:{du}@{hostname}"));
    }
    if !username.is_empty() {
        exact_keys.push(format!("{username}@{hostname}"));
        exact_keys.push(format!("{prefix}{port}:{username}@{hostname}"));
        exact_keys.push(format!("{prefix}:{username}@{hostname}"));
    } else if prefix == "vnc" || prefix == "rdp" {
        exact_keys.push(format!("{prefix}{port}:{hostname}"));
        exact_keys.push(format!("{prefix}:{hostname}"));
        exact_keys.push(format!("{prefix}{port}:@{hostname}"));
        exact_keys.push(format!("{prefix}:@{hostname}"));
    }

    for key in &exact_keys {
        if let Some((_, val)) = passwords.iter().find(|(k, _)| k == key) {
            return Some(val.as_str());
        }
    }

    let mut host_matches = Vec::new();
    for (key, value) in passwords {
        let parsed = parse_moba_password_key(key);
        if parsed
            .protocol
            .as_deref()
            .is_some_and(|p| p != prefix)
        {
            continue;
        }
        let Some(parsed_host) = parsed.hostname else {
            continue;
        };
        if parsed_host.to_lowercase() != hostname.to_lowercase() {
            continue;
        }
        if !username.is_empty() {
            if let Some(parsed_user) = parsed.username {
                if parsed_user == username
                    || domain_username.as_deref() == Some(parsed_user)
                {
                    return Some(value.as_str());
                }
                continue;
            }
        } else if parsed.username.is_some() {
            continue;
        }
        host_matches.push(value.as_str());
    }
    if username.is_empty() && host_matches.len() == 1 {
        return Some(host_matches[0]);
    }

    if !username.is_empty() {
        let named = credentials_by_user.get(username).or_else(|| {
            domain_username
                .as_deref()
                .and_then(|du| credentials_by_user.get(du))
        });
        if let Some(values) = named {
            if values.len() == 1 {
                return Some(values[0].as_str());
            }
        }
    }
    None
}

pub(super) struct MobaCredentialEntry {
    pub(super) username: String,
    pub(super) ciphertext: String,
}

pub(super) struct MobaIniSections {
    pub(super) passwords: Vec<(String, String)>,
    pub(super) credentials: Vec<(String, MobaCredentialEntry)>,
    pub(super) session_p: Option<String>,
    pub(super) sys_username: Option<String>,
    pub(super) sys_hostname: Option<String>,
    pub(super) passwords_in_registry: bool,
    pub(super) has_sesspass: bool,
}

pub(super) fn upsert_kv<V>(vec: &mut Vec<(String, V)>, key: String, val: V) {
    if let Some((_, existing)) = vec.iter_mut().find(|(k, _)| k == &key) {
        *existing = val;
    } else {
        vec.push((key, val));
    }
}

pub(super) fn attach_mobaxterm_passwords(
    hosts: &mut [Host],
    sections: &MobaIniSections,
    master_password: Option<&str>,
    warnings: &mut Vec<String>,
) {
    let master_password = master_password.filter(|s| !s.is_empty());
    let has_ciphertext = !sections.passwords.is_empty() || !sections.credentials.is_empty();

    if sections.passwords_in_registry && !has_ciphertext {
        warnings.push(
            "MobaXterm saved passwords in the Windows registry, so this file has no credentials to import."
                .into(),
        );
        return;
    }
    if !has_ciphertext {
        return;
    }
    if master_password.is_none() && sections.has_sesspass {
        warnings.push(
            "This MobaXterm file encrypts saved passwords with a master password. Enter it to import credentials."
                .into(),
        );
        return;
    }

    let mut decrypted_passwords: Vec<(String, String)> = Vec::new();
    let mut failed = 0usize;
    for (key, ciphertext) in &sections.passwords {
        let parsed = parse_moba_password_key(key);
        if let Some(plain) = decrypt_moba_stored_secret(MobaStoredSecretInput {
            ciphertext,
            master_password,
            session_p: sections.session_p.as_deref(),
            sys_username: sections.sys_username.as_deref(),
            sys_hostname: sections.sys_hostname.as_deref(),
            conn_username: parsed.username,
            conn_hostname: parsed.hostname,
        }) {
            decrypted_passwords.push((key.clone(), plain));
        } else {
            failed += 1;
        }
    }

    let mut credentials_by_user: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (_, credential) in &sections.credentials {
        if let Some(plain) = decrypt_moba_stored_secret(MobaStoredSecretInput {
            ciphertext: &credential.ciphertext,
            master_password,
            session_p: sections.session_p.as_deref(),
            ..Default::default()
        }) {
            credentials_by_user
                .entry(credential.username.clone())
                .or_default()
                .push(plain);
        } else {
            failed += 1;
        }
    }

    if master_password.is_some() && failed > 0 {
        warnings.push(
            "Could not decrypt MobaXterm passwords. Check the master password and try again."
                .into(),
        );
        return;
    }
    if failed > 0 && decrypted_passwords.is_empty() && credentials_by_user.is_empty() {
        warnings.push("Could not decrypt MobaXterm passwords from this file.".into());
        return;
    }
    if failed > 0 {
        warnings.push(format!(
            "Skipped {failed} MobaXterm password(s) that could not be decrypted."
        ));
    }

    let mut attached = 0usize;
    for host in hosts.iter_mut() {
        if let Some(password) =
            lookup_moba_plaintext(host, &decrypted_passwords, &credentials_by_user)
        {
            attached += 1;
            host.password = Some(password.to_string());
            host.save_password = Some(true);
            if matches!(
                host.protocol.as_ref().and_then(|p| p.built_in()),
                Some(BuiltInHostProtocol::Rdp | BuiltInHostProtocol::Vnc)
            ) {
                host.auth_method = Some(HostAuthMethod::Password);
                host.auth_policy_version = Some(1);
            }
        }
    }

    if attached == 0 {
        warnings.push(
            "Decrypted MobaXterm passwords, but none matched the imported sessions.".into(),
        );
    }
}

