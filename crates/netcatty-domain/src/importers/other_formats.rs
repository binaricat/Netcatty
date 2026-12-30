use super::*;

/// SecureCRT `.ini` session importer (`S:"Hostname"=...`, `D:"[SSH2] Port"=00000016`, `S:"Username"=...`).
#[derive(Debug, Clone, Default)]
pub struct SecureCrtImporter;

#[derive(Default)]
struct SecureCrtSession<'a> {
    label: &'a str,
    hostname: &'a str,
    username: &'a str,
    protocol: &'a str,
    port: Option<u16>,
    ssh1_port: Option<u16>,
    ssh2_port: Option<u16>,
}

fn secure_crt_port(value: &str) -> Option<u16> {
    let value = value.trim();
    if value.len() == 8 && value.bytes().all(|b| b.is_ascii_hexdigit()) {
        if let Ok(port @ 1..) = u16::from_str_radix(value, 16) {
            return Some(port);
        }
    }
    ssh_import::port(value)
}

impl SecureCrtImporter {
    pub fn import_with_file_name(
        &self,
        input: &str,
        file_name: Option<&str>,
    ) -> Result<VaultImportResult, DomainError> {
        let mut sessions = Vec::new();
        let mut current = SecureCrtSession::default();
        for line in input.trim_start_matches('\u{feff}').lines() {
            let Some((key, raw)) = line.trim().strip_prefix(['S', 'D', 'B'])
                .and_then(|s| s.strip_prefix(":\""))
                .and_then(|s| s.split_once("\"="))
            else {
                continue;
            };
            let value = raw.trim().trim_matches('"');
            match key {
                "Hostname" => {
                    if !current.hostname.is_empty() {
                        sessions.push(std::mem::take(&mut current));
                    }
                    current.hostname = value;
                }
                "Username" => current.username = value.trim(),
                "Session Name" => current.label = value,
                "Protocol Name" => current.protocol = value.trim(),
                "Port" => current.port = secure_crt_port(value),
                "[SSH1] Port" => current.ssh1_port = secure_crt_port(value),
                "[SSH2] Port" => current.ssh2_port = secure_crt_port(value),
                _ => {}
            }
        }
        if !current.hostname.is_empty() {
            sessions.push(current);
        }

        let base = file_name
            .map(|name| name.rsplit_once('.').filter(|(_, ext)| !ext.is_empty())
                .map_or(name, |(stem, _)| stem))
            .filter(|name| !name.is_empty())
            .unwrap_or("SecureCRT Session");
        let numbered = sessions.len() > 1;
        let mut result = VaultImportResult::default();
        for (index, session) in sessions.into_iter().enumerate() {
            let (protocol, specific_port) = match session.protocol.to_ascii_lowercase().as_str() {
                "rdp" | "vnc" | "local" => {
                    result.stats.skipped += 1;
                    result.warnings.push("SecureCRT session: unsupported protocol.".into());
                    continue;
                }
                "telnet" => (BuiltInHostProtocol::Telnet, None),
                "ssh1" => (BuiltInHostProtocol::Ssh, session.ssh1_port),
                "ssh2" | "ssh-2" => (BuiltInHostProtocol::Ssh, session.ssh2_port),
                _ => (BuiltInHostProtocol::Ssh, session.ssh2_port.or(session.ssh1_port)),
            };
            let label = if !session.label.is_empty() {
                session.label.to_owned()
            } else if numbered {
                format!("{base} {}", index + 1)
            } else {
                base.to_owned()
            };
            // A missing session name uses the file stem. A supplied but blank
            // label falls back to the address when the draft is normalized.
            let hostname = session.hostname.trim();
            let host = Host {
                id: Uuid::new_v4().to_string(),
                label: match label.trim() {
                    "" => hostname,
                    name => name,
                }.to_owned(),
                hostname: hostname.to_owned(),
                port: Some(specific_port.or(session.port).unwrap_or_else(|| protocol.default_port())),
                username: session.username.to_owned(),
                protocol: Some(HostProtocol::BuiltIn(protocol)),
                ssh_input_compatibility: Some(false),
                os_override: Some("auto".into()),
                ..Host::default()
            };
            validate_session_draft(&host)?;
            result.hosts.push(host);
        }
        result.finalize_stats();
        Ok(result)
    }
}

impl VaultImporter for SecureCrtImporter {
    fn format(&self) -> ImportFormat {
        ImportFormat::SecureCrt
    }

    fn import_str(&self, input: &str) -> Result<VaultImportResult, DomainError> {
        self.import_with_file_name(input, None)
    }

    fn export_hosts(&self, _hosts: &[Host]) -> Result<String, DomainError> {
        Err(DomainError::Import(
            "SecureCRT export is not supported".into(),
        ))
    }
}

// ============================================================================
// FinalShell Crypto & Importer (`02d-148`)
// ============================================================================

pub(super) const JAVA_RANDOM_MULTIPLIER: u64 = 0x5deece66d;
pub(super) const JAVA_RANDOM_ADDEND: u64 = 0xb;
pub(super) const JAVA_RANDOM_MASK: u64 = (1u64 << 48) - 1;

pub(super) struct JavaRandom {
    pub(super) seed: u64,
}

impl JavaRandom {
    pub(super) fn new(seed: i64) -> Self {
        Self {
            seed: ((seed as u64) ^ JAVA_RANDOM_MULTIPLIER) & JAVA_RANDOM_MASK,
        }
    }

    pub(super) fn next(&mut self, bits: u32) -> i32 {
        self.seed = (self
            .seed
            .wrapping_mul(JAVA_RANDOM_MULTIPLIER)
            .wrapping_add(JAVA_RANDOM_ADDEND))
            & JAVA_RANDOM_MASK;
        (self.seed >> (48 - bits)) as i32
    }

    pub(super) fn next_int(&mut self, bound: i32) -> i32 {
        if (bound & -bound) == bound {
            return (((i64::from(bound)) * i64::from(self.next(31))) >> 31) as i32;
        }
        loop {
            let bits = self.next(31);
            let value = bits % bound;
            if bits.wrapping_sub(value).wrapping_add(bound - 1) >= 0 {
                return value;
            }
        }
    }

    pub(super) fn next_long(&mut self) -> i64 {
        let high = i64::from(self.next(32));
        let low = i64::from(self.next(32));
        (high << 32).wrapping_add(low)
    }
}

pub(super) const DES_IP: [u8; 64] = [
    58, 50, 42, 34, 26, 18, 10, 2, 60, 52, 44, 36, 28, 20, 12, 4, 62, 54, 46, 38, 30, 22, 14, 6,
    64, 56, 48, 40, 32, 24, 16, 8, 57, 49, 41, 33, 25, 17, 9, 1, 59, 51, 43, 35, 27, 19, 11, 3, 61,
    53, 45, 37, 29, 21, 13, 5, 63, 55, 47, 39, 31, 23, 15, 7,
];
pub(super) const DES_FP: [u8; 64] = [
    40, 8, 48, 16, 56, 24, 64, 32, 39, 7, 47, 15, 55, 23, 63, 31, 38, 6, 46, 14, 54, 22, 62, 30,
    37, 5, 45, 13, 53, 21, 61, 29, 36, 4, 44, 12, 52, 20, 60, 28, 35, 3, 43, 11, 51, 19, 59, 27,
    34, 2, 42, 10, 50, 18, 58, 26, 33, 1, 41, 9, 49, 17, 57, 25,
];
pub(super) const DES_E: [u8; 48] = [
    32, 1, 2, 3, 4, 5, 4, 5, 6, 7, 8, 9, 8, 9, 10, 11, 12, 13, 12, 13, 14, 15, 16, 17, 16, 17, 18,
    19, 20, 21, 20, 21, 22, 23, 24, 25, 24, 25, 26, 27, 28, 29, 28, 29, 30, 31, 32, 1,
];
pub(super) const DES_P: [u8; 32] = [
    16, 7, 20, 21, 29, 12, 28, 17, 1, 15, 23, 26, 5, 18, 31, 10, 2, 8, 24, 14, 32, 27, 3, 9, 19,
    13, 30, 6, 22, 11, 4, 25,
];
pub(super) const DES_PC1: [u8; 56] = [
    57, 49, 41, 33, 25, 17, 9, 1, 58, 50, 42, 34, 26, 18, 10, 2, 59, 51, 43, 35, 27, 19, 11, 3,
    60, 52, 44, 36, 63, 55, 47, 39, 31, 23, 15, 7, 62, 54, 46, 38, 30, 22, 14, 6, 61, 53, 45, 37,
    29, 21, 13, 5, 28, 20, 12, 4,
];
pub(super) const DES_PC2: [u8; 48] = [
    14, 17, 11, 24, 1, 5, 3, 28, 15, 6, 21, 10, 23, 19, 12, 4, 26, 8, 16, 7, 27, 20, 13, 2, 41,
    52, 31, 37, 47, 55, 30, 40, 51, 45, 33, 48, 44, 49, 39, 56, 34, 53, 46, 42, 50, 36, 29, 32,
];
pub(super) const DES_SHIFTS: [u32; 16] = [1, 1, 2, 2, 2, 2, 2, 2, 1, 2, 2, 2, 2, 2, 2, 1];
pub(super) const DES_SBOXES: [[u8; 64]; 8] = [
    [
        14, 4, 13, 1, 2, 15, 11, 8, 3, 10, 6, 12, 5, 9, 0, 7, 0, 15, 7, 4, 14, 2, 13, 1, 10, 6, 12,
        11, 9, 5, 3, 8, 4, 1, 14, 8, 13, 6, 2, 11, 15, 12, 9, 7, 3, 10, 5, 0, 15, 12, 8, 2, 4, 9,
        1, 7, 5, 11, 3, 14, 10, 0, 6, 13,
    ],
    [
        15, 1, 8, 14, 6, 11, 3, 4, 9, 7, 2, 13, 12, 0, 5, 10, 3, 13, 4, 7, 15, 2, 8, 14, 12, 0, 1,
        10, 6, 9, 11, 5, 0, 14, 7, 11, 10, 4, 13, 1, 5, 8, 12, 6, 9, 3, 2, 15, 13, 8, 10, 1, 3,
        15, 4, 2, 11, 6, 7, 12, 0, 5, 14, 9,
    ],
    [
        10, 0, 9, 14, 6, 3, 15, 5, 1, 13, 12, 7, 11, 4, 2, 8, 13, 7, 0, 9, 3, 4, 6, 10, 2, 8, 5,
        14, 12, 11, 15, 1, 13, 6, 4, 9, 8, 15, 3, 0, 11, 1, 2, 12, 5, 10, 14, 7, 1, 10, 13, 0, 6,
        9, 8, 7, 4, 15, 14, 3, 11, 5, 2, 12,
    ],
    [
        7, 13, 14, 3, 0, 6, 9, 10, 1, 2, 8, 5, 11, 12, 4, 15, 13, 8, 11, 5, 6, 15, 0, 3, 4, 7, 2,
        12, 1, 10, 14, 9, 10, 6, 9, 0, 12, 11, 7, 13, 15, 1, 3, 14, 5, 2, 8, 4, 3, 15, 0, 6, 10, 1,
        13, 8, 9, 4, 5, 11, 12, 7, 2, 14,
    ],
    [
        2, 12, 4, 1, 7, 10, 11, 6, 8, 5, 3, 15, 13, 0, 14, 9, 14, 11, 2, 12, 4, 7, 13, 1, 5, 0,
        15, 10, 3, 9, 8, 6, 4, 2, 1, 11, 10, 13, 7, 8, 15, 9, 12, 5, 6, 3, 0, 14, 11, 8, 12, 7, 1,
        14, 2, 13, 6, 15, 0, 9, 10, 4, 5, 3,
    ],
    [
        12, 1, 10, 15, 9, 2, 6, 8, 0, 13, 3, 4, 14, 7, 5, 11, 10, 15, 4, 2, 7, 12, 9, 5, 6, 1,
        13, 14, 0, 11, 3, 8, 9, 14, 15, 5, 2, 8, 12, 3, 7, 0, 4, 10, 1, 13, 11, 6, 4, 3, 2, 12, 9,
        5, 15, 10, 11, 14, 1, 7, 6, 0, 8, 13,
    ],
    [
        4, 11, 2, 14, 15, 0, 8, 13, 3, 12, 9, 7, 5, 10, 6, 1, 13, 0, 11, 7, 4, 9, 1, 10, 14, 3, 5,
        12, 2, 15, 8, 6, 1, 4, 11, 13, 12, 3, 7, 14, 10, 15, 6, 8, 0, 5, 9, 2, 6, 11, 13, 8, 1, 4,
        10, 7, 9, 5, 0, 15, 14, 2, 3, 12,
    ],
    [
        13, 2, 8, 4, 6, 15, 11, 1, 10, 9, 3, 14, 5, 0, 12, 7, 1, 15, 13, 8, 10, 3, 7, 4, 12, 5, 6,
        11, 0, 14, 9, 2, 7, 11, 4, 1, 9, 12, 14, 2, 0, 6, 10, 13, 15, 3, 5, 8, 2, 1, 14, 7, 4, 10,
        8, 13, 15, 12, 9, 0, 3, 5, 6, 11,
    ],
];

pub(super) fn des_permute(value: u64, input_bits: u32, table: &[u8]) -> u64 {
    let mut result = 0u64;
    for &pos in table {
        result = (result << 1) | ((value >> (input_bits - u32::from(pos))) & 1);
    }
    result
}

pub(super) fn des_subkeys(key: &[u8; 8]) -> [u64; 16] {
    let selected = des_permute(u64::from_be_bytes(*key), 64, &DES_PC1);
    let mut left = ((selected >> 28) & 0x0fff_ffff) as u32;
    let mut right = (selected & 0x0fff_ffff) as u32;
    let mut subkeys = [0u64; 16];
    for (i, &shift) in DES_SHIFTS.iter().enumerate() {
        left = ((left << shift) | (left >> (28 - shift))) & 0x0fff_ffff;
        right = ((right << shift) | (right >> (28 - shift))) & 0x0fff_ffff;
        subkeys[i] = des_permute((u64::from(left) << 28) | u64::from(right), 56, &DES_PC2);
    }
    subkeys
}

pub(super) fn des_feistel(right: u32, subkey: u64) -> u32 {
    let expanded = des_permute(u64::from(right), 32, &DES_E) ^ subkey;
    let mut output = 0u32;
    for box_idx in 0..8 {
        let six_bits = ((expanded >> (42 - box_idx * 6)) & 0x3f) as usize;
        let row = ((six_bits & 0x20) >> 4) | (six_bits & 1);
        let col = (six_bits >> 1) & 0x0f;
        output = (output << 4) | u32::from(DES_SBOXES[box_idx][row * 16 + col]);
    }
    des_permute(u64::from(output), 32, &DES_P) as u32
}

pub(super) fn des_decrypt_block(block: &[u8; 8], subkeys: &[u64; 16]) -> [u8; 8] {
    let initial = des_permute(u64::from_be_bytes(*block), 64, &DES_IP);
    let mut left = ((initial >> 32) & 0xffff_ffff) as u32;
    let mut right = (initial & 0xffff_ffff) as u32;
    for &subkey in subkeys.iter().rev() {
        let next = left ^ des_feistel(right, subkey);
        left = right;
        right = next;
    }
    des_permute((u64::from(right) << 32) | u64::from(left), 64, &DES_FP).to_be_bytes()
}

pub(super) fn md5(input: &[u8]) -> [u8; 16] {
    const SHIFTS: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5,
        9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10,
        15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613,
        0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193,
        0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d,
        0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122,
        0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa,
        0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244,
        0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391,
    ];

    let bit_len = (input.len() as u64).wrapping_mul(8);
    let mut padded = input.to_vec();
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_le_bytes());

    let (mut a0, mut b0, mut c0, mut d0) = (0x6745_2301u32, 0xefcd_ab89u32, 0x98ba_dcfeu32, 0x1032_5476u32);
    for chunk in padded.chunks_exact(64) {
        let mut words = [0u32; 16];
        for (i, w) in words.iter_mut().enumerate() {
            let off = i * 4;
            *w = u32::from_le_bytes([chunk[off], chunk[off + 1], chunk[off + 2], chunk[off + 3]]);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | ((!b) & d), i),
                16..=31 => ((d & b) | ((!d) & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | (!d)), (7 * i) % 16),
            };
            let prev_d = d;
            d = c;
            c = b;
            let sum = a
                .wrapping_add(f)
                .wrapping_add(K[i])
                .wrapping_add(words[g]);
            b = b.wrapping_add(sum.rotate_left(SHIFTS[i]));
            a = prev_d;
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut out = [0u8; 16];
    for (i, w) in [a0, b0, c0, d0].iter().enumerate() {
        out[i * 4..(i + 1) * 4].copy_from_slice(&w.to_le_bytes());
    }
    out
}

pub(super) fn finalshell_derive_key(head: &[u8; 8]) -> Option<[u8; 8]> {
    let signed_byte = |b: u8| -> i64 { i64::from(b as i8) };
    let divisor = JavaRandom::new(signed_byte(head[5])).next_int(127);
    if divisor == 0 {
        return None;
    }
    let seed = 3_680_984_568_597_093_857_i64 / i64::from(divisor);
    let mut random = JavaRandom::new(seed);
    let iterations = signed_byte(head[0]);
    for _ in 0..iterations {
        random.next_long();
    }
    let mut second_random = JavaRandom::new(random.next_long());
    let longs: [i64; 8] = [
        signed_byte(head[4]),
        second_random.next_long(),
        signed_byte(head[7]),
        signed_byte(head[3]),
        second_random.next_long(),
        signed_byte(head[1]),
        random.next_long(),
        signed_byte(head[2]),
    ];
    let mut source = [0u8; 64];
    for (i, val) in longs.iter().enumerate() {
        source[i * 8..(i + 1) * 8].copy_from_slice(&val.to_be_bytes());
    }
    let digest = md5(&source);
    digest[..8].try_into().ok()
}

pub fn decode_finalshell_password(encoded: &str) -> Option<String> {
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(encoded.as_bytes())
        .ok()?;
    if decoded.len() < 16 || !(decoded.len() - 8).is_multiple_of(8) {
        return None;
    }
    let head: [u8; 8] = decoded[..8].try_into().ok()?;
    let key = finalshell_derive_key(&head)?;
    let subkeys = des_subkeys(&key);
    let ciphertext = &decoded[8..];
    let mut plaintext = Vec::with_capacity(ciphertext.len());
    for block in ciphertext.chunks_exact(8) {
        let block_arr: [u8; 8] = block.try_into().ok()?;
        plaintext.extend_from_slice(&des_decrypt_block(&block_arr, &subkeys));
    }
    let padding = *plaintext.last()?;
    if !(1..=8).contains(&padding) {
        return None;
    }
    let pad_start = plaintext.len().checked_sub(usize::from(padding))?;
    if plaintext[pad_start..].iter().any(|&b| b != padding) {
        return None;
    }
    let password = std::str::from_utf8(&plaintext[..pad_start]).ok()?;
    if password.is_empty() {
        return None;
    }
    let has_control = password.chars().any(|ch| {
        let code = ch as u32;
        code <= 0x1f || (0x7f..=0x9f).contains(&code)
    });
    if has_control {
        None
    } else {
        Some(password.to_owned())
    }
}

/// FinalShell JSON session importer (`name`, `host`, `port`, `user_name`, `conection_type === 100`, `password`, `description`).
#[derive(Debug, Clone, Default)]
pub struct FinalShellImporter;

impl VaultImporter for FinalShellImporter {
    fn format(&self) -> ImportFormat {
        ImportFormat::FinalShell
    }

    fn import_str(&self, input: &str) -> Result<VaultImportResult, DomainError> {
        let trimmed = input.trim_start_matches('\u{feff}').trim();
        let val: serde_json::Value = serde_json::from_str(trimmed)
            .map_err(|e| DomainError::Import(format!("Invalid FinalShell JSON: {e}")))?;
        let Some(connection) = val.as_object() else {
            return Err(DomainError::Import(
                "FinalShell connection must be a JSON object.".into(),
            ));
        };

        let mut result = VaultImportResult::default();
        let is_ssh = match connection.get("conection_type") {
            Some(serde_json::Value::Number(n)) => {
                n.as_u64() == Some(100) || n.as_f64() == Some(100.0)
            }
            Some(serde_json::Value::String(s)) => s.trim().parse::<f64>().ok() == Some(100.0),
            _ => false,
        };
        if !is_ssh {
            result.warnings.push(
                "FinalShell connection: unsupported connection type.".into(),
            );
            result.stats = VaultImportStats { parsed: 1, skipped: 1, imported: 0, duplicates: 0 };
            return Ok(result);
        }

        let hostname = connection
            .get("host")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("");
        if hostname.is_empty() {
            result
                .warnings
                .push("FinalShell connection: missing host.".into());
            result.stats = VaultImportStats { parsed: 1, skipped: 1, imported: 0, duplicates: 0 };
            return Ok(result);
        }

        let encrypted_password = connection
            .get("password")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("");
        let password = if encrypted_password.is_empty() {
            None
        } else {
            let decoded = decode_finalshell_password(encrypted_password);
            if decoded.is_none() {
                result.warnings.push(
                    "FinalShell password could not be decrypted and was skipped.".into(),
                );
            }
            decoded
        };

        let port = match connection.get("port") {
            Some(serde_json::Value::Number(n)) => ssh_import::port(&n.to_string()),
            Some(serde_json::Value::String(s)) => ssh_import::port(s),
            _ => None,
        };
        let label = connection
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(hostname)
            .to_string();
        let username = connection
            .get("user_name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        let notes = connection
            .get("description")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);

        let save_password = password.as_ref().map(|_| true);
        let host = Host {
            id: Uuid::new_v4().to_string(),
            label,
            hostname: hostname.to_string(),
            port: port.or(Some(BuiltInHostProtocol::Ssh.default_port())),
            username,
            password,
            save_password,
            notes,
            protocol: Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Ssh)),
            os_override: Some("auto".into()),
            ssh_input_compatibility: Some(false),
            ..Host::default()
        };
        validate_session_draft(&host)?;
        result.hosts.push(host);
        // Electron's FinalShell importer keeps every connection file separate (`stats` at
        // `domain/vaultImport.ts:1401`), so the counters are filled without merging.
        result.finish_stats();
        Ok(result)
    }

    fn export_hosts(&self, _hosts: &[Host]) -> Result<String, DomainError> {
        Err(DomainError::Import(
            "FinalShell export is not supported".into(),
        ))
    }
}

/// Microsoft `.rdp` file importer (`full address:s:host:port`, `username:s:...`, `domain:s:...`).
#[derive(Debug, Clone, Default)]
pub struct RdpFileImporter;

impl RdpFileImporter {
    pub fn import_with_file_name(
        &self,
        input: &str,
        file_name: Option<&str>,
    ) -> Result<VaultImportResult, DomainError> {
        let parsed = crate::remote_desktop::parse_rdp_file(input);
        let mut result = VaultImportResult::default();
        if parsed.hostname.is_empty() {
            // A missing address skips just this file in a multi-file import.
            result.stats.skipped = 1;
            result.warnings.push("RDP file is missing a valid full address.".into());
            return Ok(result);
        }
        if let Some(gateway) = &parsed.gateway_hostname {
            result.warnings.push(format!(
                "RDP file specifies an RD Gateway ({gateway}); use \"Open in System RDP Client\" if gateway tunneling is required."
            ));
        }
        result.hosts.push(crate::remote_desktop::rdp_file_to_host_draft(&parsed, file_name));
        result.finish_stats();
        Ok(result)
    }
}

impl VaultImporter for RdpFileImporter {
    fn format(&self) -> ImportFormat {
        ImportFormat::RdpFile
    }

    fn import_str(&self, input: &str) -> Result<VaultImportResult, DomainError> {
        self.import_with_file_name(input, None)
    }

    fn export_hosts(&self, hosts: &[Host]) -> Result<String, DomainError> {
        let Some(host) = hosts.first() else {
            return Ok(String::new());
        };
        let rdp = host.rdp_config.as_ref();
        let spec = crate::remote_desktop::GenerateRdpFileSpec {
            hostname: host.hostname.clone(),
            port: rdp.and_then(|r| r.port).or(host.port),
            username: (!host.username.is_empty())
                .then(|| host.username.clone())
                .or_else(|| rdp.and_then(|r| r.username.clone())),
            domain: rdp.and_then(|r| r.domain.clone()),
            width: rdp.and_then(|r| r.width),
            height: rdp.and_then(|r| r.height),
            color_depth: rdp.and_then(|r| r.color_depth),
            resolution_mode: rdp.and_then(|r| r.resolution_mode),
            clipboard_sync: rdp.and_then(|r| r.clipboard_sync),
            audio_enabled: rdp.and_then(|r| r.audio_enabled),
            security_mode: rdp.and_then(|r| r.security_mode),
            ignore_cert_errors: rdp.and_then(|r| r.ignore_cert_errors),
            load_balance_info: rdp.and_then(|r| r.load_balance_info.clone()),
            alternate_shell: rdp.and_then(|r| r.alternate_shell.clone()),
            shell_working_dir: rdp.and_then(|r| r.shell_working_dir.clone()),
            remote_application_mode: rdp.and_then(|r| r.remote_application_mode),
            remote_application_program: rdp.and_then(|r| r.remote_application_program.clone()),
            remote_application_cmdline: rdp.and_then(|r| r.remote_application_cmdline.clone()),
            remote_application_name: rdp.and_then(|r| r.remote_application_name.clone()),
            remote_application_file: rdp.and_then(|r| r.remote_application_file.clone()),
            remote_application_icon: rdp.and_then(|r| r.remote_application_icon.clone()),
            remote_application_expand_cmdline: rdp.and_then(|r| r.remote_application_expand_cmdline),
            remote_application_expand_working_dir: rdp
                .and_then(|r| r.remote_application_expand_working_dir),
            disable_remote_app_caps_check: rdp.and_then(|r| r.disable_remote_app_caps_check),
        };
        Ok(crate::remote_desktop::generate_rdp_file_content(&spec))
    }
}

// ============================================================================
// Netcatty Full-Vault JSON Export & Import (`10c-202`)
// ============================================================================

/// Full-vault JSON backup shape matching Electron `useVaultState.ts:exportData()`
/// (all 12 vault collections including `monitorPanels`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportableVaultData {
    #[serde(default)]
    pub monitor_panels: Vec<serde_json::Value>,
    #[serde(default)]
    pub hosts: Vec<Host>,
    #[serde(default)]
    pub keys: Vec<SshKey>,
    #[serde(default)]
    pub identities: Vec<Identity>,
    #[serde(default)]
    pub proxy_profiles: Vec<ProxyProfile>,
    #[serde(default)]
    pub snippets: Vec<Snippet>,
    #[serde(default)]
    pub custom_groups: Vec<String>,
    #[serde(default)]
    pub snippet_packages: Vec<SnippetPackage>,
    #[serde(default)]
    pub notes: Vec<Note>,
    #[serde(default)]
    pub note_groups: Vec<String>,
    #[serde(default)]
    pub known_hosts: Vec<KnownHost>,
    #[serde(default)]
    pub group_configs: Vec<GroupConfig>,
}

impl From<&SyncPayload> for ExportableVaultData {
    fn from(payload: &SyncPayload) -> Self {
        Self {
            monitor_panels: payload.monitor_panels.clone().unwrap_or_default(),
            hosts: payload.hosts.clone(),
            keys: payload.keys.clone(),
            identities: payload.identities.clone(),
            proxy_profiles: payload.proxy_profiles.clone(),
            snippets: payload.snippets.clone(),
            custom_groups: payload.custom_groups.clone(),
            snippet_packages: payload.snippet_packages.clone(),
            notes: payload.notes.clone(),
            note_groups: payload.note_groups.clone(),
            known_hosts: payload.known_hosts.clone(),
            group_configs: payload.group_configs.clone(),
        }
    }
}

/// Export all 12 vault collections from a `SyncPayload` into pretty JSON matching
/// Electron's `exportData()` (`10c-202`).
pub fn export_vault_json(payload: &SyncPayload) -> Result<String, DomainError> {
    let data = ExportableVaultData::from(payload);
    serde_json::to_string_pretty(&data)
        .map_err(|e| DomainError::Import(format!("export JSON failed: {e}")))
}

/// Official Netcatty JSON vault export importer/exporter.
#[derive(Debug, Clone, Default)]
pub struct NetcattyJsonImporter;

impl NetcattyJsonImporter {
    pub fn export_vault(&self, payload: &SyncPayload) -> Result<String, DomainError> {
        export_vault_json(payload)
    }

    pub fn import_payload(&self, input: &str) -> Result<SyncPayload, DomainError> {
        let trimmed = input.trim_start_matches('\u{feff}').trim();
        serde_json::from_str(trimmed)
            .map_err(|e| DomainError::Import(format!("invalid Netcatty JSON: {e}")))
    }
}

impl VaultImporter for NetcattyJsonImporter {
    fn format(&self) -> ImportFormat {
        ImportFormat::NetcattyJson
    }

    fn import_str(&self, input: &str) -> Result<VaultImportResult, DomainError> {
        let payload = self.import_payload(input)?;
        let mut result = VaultImportResult {
            hosts: payload.hosts,
            keys: payload.keys,
            groups: payload.custom_groups,
            ..Default::default()
        };
        // Electron has no Netcatty JSON importer; a restore keeps every host it was given.
        result.finish_stats();
        Ok(result)
    }

    fn export_hosts(&self, hosts: &[Host]) -> Result<String, DomainError> {
        let payload = SyncPayload {
            hosts: hosts.to_vec(),
            ..SyncPayload::default()
        };
        export_vault_json(&payload)
    }
}

/// Parse an OpenSSH `~/.ssh/known_hosts` file into `KnownHost` entries with SHA-256 fingerprints.
pub fn parse_openssh_known_hosts(input: &str, now_ms: i64) -> Vec<crate::models::KnownHost> {
    let mut out = Vec::new();
    for line in input.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(first) = parts.next() else {
            continue;
        };
        // CA and revoked records are not ordinary managed host pins.
        if first.starts_with('@') {
            continue;
        }
        let Some(key_type) = parts.next() else {
            continue;
        };
        let Some(pub_b64) = parts.next() else {
            continue;
        };
        if !crate::credentials::is_typed_ssh_blob(key_type, pub_b64) {
            continue;
        }
        let public_key = format!("{key_type} {pub_b64}");
        let fingerprint = crate::credentials::fingerprint_from_public_key(Some(&public_key));

        let entry = first.split(',').next().unwrap_or(first);
        if entry.is_empty() {
            continue;
        }
        let (hostname, port) = if entry.starts_with("|1|") {
            ("(hashed)".to_string(), 22)
        } else if let Some(rest) = entry.strip_prefix('[') {
            if let Some((h, after)) = rest.split_once("]:") {
                let Ok(port) = after.parse::<u16>() else {
                    continue;
                };
                (h.to_string(), port)
            } else {
                (entry.to_string(), 22)
            }
        } else {
            (entry.to_string(), 22)
        };
        out.push(crate::models::KnownHost {
            id: Uuid::new_v4().to_string(),
            hostname,
            port,
            key_type: key_type.to_string(),
            public_key,
            fingerprint: Some(fingerprint),
            discovered_at: now_ms,
            last_seen: Some(now_ms),
            converted_to_host_id: None,
            order: None,
            extras: BTreeMap::new(),
        });
    }
    out
}

pub(super) fn parse_protocol_name(raw: &str) -> HostProtocol {
    match raw.to_ascii_lowercase().as_str() {
        "telnet" => HostProtocol::BuiltIn(BuiltInHostProtocol::Telnet),
        "mosh" => HostProtocol::BuiltIn(BuiltInHostProtocol::Mosh),
        "et" => HostProtocol::BuiltIn(BuiltInHostProtocol::Et),
        "rdp" => HostProtocol::BuiltIn(BuiltInHostProtocol::Rdp),
        "vnc" => HostProtocol::BuiltIn(BuiltInHostProtocol::Vnc),
        "serial" => HostProtocol::BuiltIn(BuiltInHostProtocol::Serial),
        "local" => HostProtocol::BuiltIn(BuiltInHostProtocol::Local),
        other if other.starts_with("plugin:") => HostProtocol::Plugin(other.to_string()),
        _ => HostProtocol::BuiltIn(BuiltInHostProtocol::Ssh),
    }
}

pub(super) fn csv_escape(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

pub(super) fn decode_uri_component(encoded: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(encoded.len());
    let mut input = encoded.bytes();
    while let Some(byte) = input.next() {
        if byte != b'%' {
            bytes.push(byte);
            continue;
        }
        let hex = |byte: u8| (byte as char).to_digit(16);
        let high = input.next().and_then(hex)?;
        let low = input.next().and_then(hex)?;
        bytes.push((high * 16 + low) as u8);
    }
    String::from_utf8(bytes).ok()
}
