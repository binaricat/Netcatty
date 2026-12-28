//! Standard RDP Security Layer ([MS-RDPBCGR] section 5.3).
//!
//! Supports 40-bit, 56-bit, and 128-bit RC4 (with standard MAC, salted MAC, and
//! 4096-packet key updates) as well as FIPS (3DES-EDE3-CBC + HMAC-SHA1) across
//! both Slow-Path (MCS SendData) and Fast-Path Input/Output frames.

use core::fmt;
use core::sync::atomic::{AtomicBool, Ordering};
use std::borrow::Cow;
use std::sync::Arc;

use bit_field::BitField as _;
use ironrdp_core::{
    Decode, DecodeResult, Encode, EncodeResult, ReadCursor, WriteCursor, cast_length, decode, encode_vec,
    ensure_fixed_part_size, ensure_size, invalid_field_err,
};
use md5::Digest as _;
use sha1::Digest as _;

use crate::crypto::des::TripleDesCbc;
use crate::crypto::rc4::Rc4;
use crate::crypto::rsa::{encrypt_with_modulus_exponent, encrypt_with_public_key};
use crate::fast_path::{EncryptionFlags, FastPathHeader};
use crate::gcc::{EncryptionLevel, EncryptionMethod, ServerSecurityData};
use crate::mcs::{McsMessage, SendDataIndication, SendDataRequest};
use crate::per;
use crate::rdp::headers::{BASIC_SECURITY_HEADER_SIZE, BasicSecurityHeader, BasicSecurityHeaderFlags};
use crate::rdp::server_license::{ServerCertificate, cert::CertificateType};
use crate::x224::X224;

const PAD1: [u8; 40] = [0x36; 40];
const PAD2: [u8; 48] = [0x5C; 48];
const SALT_40_56: [u8; 3] = [0xD1, 0x26, 0x9E];
const FIPS_INITIAL_IV: [u8; 8] = [0x12, 0x34, 0x56, 0x78, 0x90, 0xAB, 0xCD, 0xEF];
const FIPS_HEADER_LENGTH: u16 = 0x0010;
const FIPS_VERSION_1: u8 = 0x01;
const MAC_SIGNATURE_LEN: usize = 8;
const FIPS_INFO_LEN: usize = 4;
const KEY_UPDATE_INTERVAL: u32 = 4096;

/// Payload-type flags in `BasicSecurityHeader` that are also expected by
/// IronRDP's plaintext decoders (unlike pure `SEC_ENCRYPT` on ShareControl / SVC).
const PRESERVED_SECURITY_HEADER_FLAGS: BasicSecurityHeaderFlags = BasicSecurityHeaderFlags::from_bits_truncate(
    BasicSecurityHeaderFlags::INFO_PKT.bits()
        | BasicSecurityHeaderFlags::LICENSE_PKT.bits()
        | BasicSecurityHeaderFlags::REDIRECTION_PKT.bits()
        | BasicSecurityHeaderFlags::AUTODETECT_REQ.bits()
        | BasicSecurityHeaderFlags::AUTODETECT_RSP.bits()
        | BasicSecurityHeaderFlags::HEARTBEAT.bits()
        | BasicSecurityHeaderFlags::TRANSPORT_REQ.bits()
        | BasicSecurityHeaderFlags::TRANSPORT_RSP.bits(),
);

#[rustfmt::skip]
const FIPS_REVERSE_TABLE: [u8; 256] = [
    0x00, 0x80, 0x40, 0xc0, 0x20, 0xa0, 0x60, 0xe0, 0x10, 0x90, 0x50, 0xd0, 0x30, 0xb0, 0x70, 0xf0,
    0x08, 0x88, 0x48, 0xc8, 0x28, 0xa8, 0x68, 0xe8, 0x18, 0x98, 0x58, 0xd8, 0x38, 0xb8, 0x78, 0xf8,
    0x04, 0x84, 0x44, 0xc4, 0x24, 0xa4, 0x64, 0xe4, 0x14, 0x94, 0x54, 0xd4, 0x34, 0xb4, 0x74, 0xf4,
    0x0c, 0x8c, 0x4c, 0xcc, 0x2c, 0xac, 0x6c, 0xec, 0x1c, 0x9c, 0x5c, 0xdc, 0x3c, 0xbc, 0x7c, 0xfc,
    0x02, 0x82, 0x42, 0xc2, 0x22, 0xa2, 0x62, 0xe2, 0x12, 0x92, 0x52, 0xd2, 0x32, 0xb2, 0x72, 0xf2,
    0x0a, 0x8a, 0x4a, 0xca, 0x2a, 0xaa, 0x6a, 0xea, 0x1a, 0x9a, 0x5a, 0xda, 0x3a, 0xba, 0x7a, 0xfa,
    0x06, 0x86, 0x46, 0xc6, 0x26, 0xa6, 0x66, 0xe6, 0x16, 0x96, 0x56, 0xd6, 0x36, 0xb6, 0x76, 0xf6,
    0x0e, 0x8e, 0x4e, 0xce, 0x2e, 0xae, 0x6e, 0xee, 0x1e, 0x9e, 0x5e, 0xde, 0x3e, 0xbe, 0x7e, 0xfe,
    0x01, 0x81, 0x41, 0xc1, 0x21, 0xa1, 0x61, 0xe1, 0x11, 0x91, 0x51, 0xd1, 0x31, 0xb1, 0x71, 0xf1,
    0x09, 0x89, 0x49, 0xc9, 0x29, 0xa9, 0x69, 0xe9, 0x19, 0x99, 0x59, 0xd9, 0x39, 0xb9, 0x79, 0xf9,
    0x05, 0x85, 0x45, 0xc5, 0x25, 0xa5, 0x65, 0xe5, 0x15, 0x95, 0x55, 0xd5, 0x35, 0xb5, 0x75, 0xf5,
    0x0d, 0x8d, 0x4d, 0xcd, 0x2d, 0xad, 0x6d, 0xed, 0x1d, 0x9d, 0x5d, 0xdd, 0x3d, 0xbd, 0x7d, 0xfd,
    0x03, 0x83, 0x43, 0xc3, 0x23, 0xa3, 0x63, 0xe3, 0x13, 0x93, 0x53, 0xd3, 0x33, 0xb3, 0x73, 0xf3,
    0x0b, 0x8b, 0x4b, 0xcb, 0x2b, 0xab, 0x6b, 0xeb, 0x1b, 0x9b, 0x5b, 0xdb, 0x3b, 0xbb, 0x7b, 0xfb,
    0x07, 0x87, 0x47, 0xc7, 0x27, 0xa7, 0x67, 0xe7, 0x17, 0x97, 0x57, 0xd7, 0x37, 0xb7, 0x77, 0xf7,
    0x0f, 0x8f, 0x4f, 0xcf, 0x2f, 0xaf, 0x6f, 0xef, 0x1f, 0x9f, 0x5f, 0xdf, 0x3f, 0xbf, 0x7f, 0xff,
];

#[rustfmt::skip]
const FIPS_ODDPARITY_TABLE: [u8; 256] = [
    0x01, 0x01, 0x02, 0x02, 0x04, 0x04, 0x07, 0x07, 0x08, 0x08, 0x0b, 0x0b, 0x0d, 0x0d, 0x0e, 0x0e,
    0x10, 0x10, 0x13, 0x13, 0x15, 0x15, 0x16, 0x16, 0x19, 0x19, 0x1a, 0x1a, 0x1c, 0x1c, 0x1f, 0x1f,
    0x20, 0x20, 0x23, 0x23, 0x25, 0x25, 0x26, 0x26, 0x29, 0x29, 0x2a, 0x2a, 0x2c, 0x2c, 0x2f, 0x2f,
    0x31, 0x31, 0x32, 0x32, 0x34, 0x34, 0x37, 0x37, 0x38, 0x38, 0x3b, 0x3b, 0x3d, 0x3d, 0x3e, 0x3e,
    0x40, 0x40, 0x43, 0x43, 0x45, 0x45, 0x46, 0x46, 0x49, 0x49, 0x4a, 0x4a, 0x4c, 0x4c, 0x4f, 0x4f,
    0x51, 0x51, 0x52, 0x52, 0x54, 0x54, 0x57, 0x57, 0x58, 0x58, 0x5b, 0x5b, 0x5d, 0x5d, 0x5e, 0x5e,
    0x61, 0x61, 0x62, 0x62, 0x64, 0x64, 0x67, 0x67, 0x68, 0x68, 0x6b, 0x6b, 0x6d, 0x6d, 0x6e, 0x6e,
    0x70, 0x70, 0x73, 0x73, 0x75, 0x75, 0x76, 0x76, 0x79, 0x79, 0x7a, 0x7a, 0x7c, 0x7c, 0x7f, 0x7f,
    0x80, 0x80, 0x83, 0x83, 0x85, 0x85, 0x86, 0x86, 0x89, 0x89, 0x8a, 0x8a, 0x8c, 0x8c, 0x8f, 0x8f,
    0x91, 0x91, 0x92, 0x92, 0x94, 0x94, 0x97, 0x97, 0x98, 0x98, 0x9b, 0x9b, 0x9d, 0x9d, 0x9e, 0x9e,
    0xa1, 0xa1, 0xa2, 0xa2, 0xa4, 0xa4, 0xa7, 0xa7, 0xa8, 0xa8, 0xab, 0xab, 0xad, 0xad, 0xae, 0xae,
    0xb0, 0xb0, 0xb3, 0xb3, 0xb5, 0xb5, 0xb6, 0xb6, 0xb9, 0xb9, 0xba, 0xba, 0xbc, 0xbc, 0xbf, 0xbf,
    0xc1, 0xc1, 0xc2, 0xc2, 0xc4, 0xc4, 0xc7, 0xc7, 0xc8, 0xc8, 0xcb, 0xcb, 0xcd, 0xcd, 0xce, 0xce,
    0xd0, 0xd0, 0xd3, 0xd3, 0xd5, 0xd5, 0xd6, 0xd6, 0xd9, 0xd9, 0xda, 0xda, 0xdc, 0xdc, 0xdf, 0xdf,
    0xe0, 0xe0, 0xe3, 0xe3, 0xe5, 0xe5, 0xe6, 0xe6, 0xe9, 0xe9, 0xea, 0xea, 0xec, 0xec, 0xef, 0xef,
    0xf1, 0xf1, 0xf2, 0xf2, 0xf4, 0xf4, 0xf7, 0xf7, 0xf8, 0xf8, 0xfb, 0xfb, 0xfd, 0xfd, 0xfe, 0xfe,
];

/// [MS-RDPBCGR] 2.2.1.10.1 Client Security Exchange PDU.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecurityExchangePdu {
    pub flags: BasicSecurityHeaderFlags,
    pub encrypted_client_random: Vec<u8>,
}

impl SecurityExchangePdu {
    const NAME: &'static str = "SecurityExchangePdu";
    const FIXED_PART_SIZE: usize = BASIC_SECURITY_HEADER_SIZE + 4;

    pub fn new(encrypted_client_random: Vec<u8>) -> Self {
        Self {
            flags: BasicSecurityHeaderFlags::EXCHANGE_PKT,
            encrypted_client_random,
        }
    }
}

impl Encode for SecurityExchangePdu {
    fn encode(&self, dst: &mut WriteCursor<'_>) -> EncodeResult<()> {
        ensure_size!(in: dst, size: self.size());
        BasicSecurityHeader { flags: self.flags }.encode(dst)?;
        dst.write_u32(cast_length!("encryptedClientRandomLen", self.encrypted_client_random.len(), in: dst)?);
        dst.write_slice(&self.encrypted_client_random);
        Ok(())
    }

    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn size(&self) -> usize {
        Self::FIXED_PART_SIZE + self.encrypted_client_random.len()
    }
}

impl<'de> Decode<'de> for SecurityExchangePdu {
    fn decode(src: &mut ReadCursor<'de>) -> DecodeResult<Self> {
        ensure_fixed_part_size!(in: src);
        let security_header = BasicSecurityHeader::decode(src)?;
        if !security_header.flags.contains(BasicSecurityHeaderFlags::EXCHANGE_PKT) {
            return Err(invalid_field_err!(
                "securityHeader",
                "expected SEC_EXCHANGE_PKT flag in SecurityExchangePdu",
                in: src
            ));
        }
        let len: usize = cast_length!("encryptedClientRandomLen", src.read_u32(), in: src)?;
        ensure_size!(in: src, size: len);
        let encrypted_client_random = src.read_slice(len).to_vec();
        Ok(Self {
            flags: security_header.flags,
            encrypted_client_random,
        })
    }
}

fn salted_hash(salt: &[u8; 48], input: &[u8], salt1: &[u8; 32], salt2: &[u8; 32]) -> [u8; 16] {
    let mut sha = sha1::Sha1::new();
    sha.update(input);
    sha.update(salt);
    sha.update(salt1);
    sha.update(salt2);
    let sha_digest = sha.finalize();

    let mut md5 = md5::Md5::new();
    md5.update(salt);
    md5.update(sha_digest);
    let digest = md5.finalize();
    let mut out = [0u8; 16];
    out.copy_from_slice(&digest);
    out
}

fn final_hash(key: &[u8], client_random: &[u8; 32], server_random: &[u8; 32]) -> [u8; 16] {
    let mut md5 = md5::Md5::new();
    md5.update(key);
    md5.update(client_random);
    md5.update(server_random);
    let digest = md5.finalize();
    let mut out = [0u8; 16];
    out.copy_from_slice(&digest);
    out
}

fn hmac_sha1_8(key: &[u8], data: &[u8], use_count: u32) -> [u8; 8] {
    // RFC 2104 HMAC-SHA1 with 64-byte block size
    let mut key_block = [0u8; 64];
    if key.len() > 64 {
        let mut h = sha1::Sha1::new();
        h.update(key);
        key_block[..20].copy_from_slice(&h.finalize());
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5Cu8; 64];
    for i in 0..64 {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }

    let mut inner = sha1::Sha1::new();
    inner.update(ipad);
    inner.update(data);
    inner.update(use_count.to_le_bytes());
    let inner_digest = inner.finalize();

    let mut outer = sha1::Sha1::new();
    outer.update(opad);
    outer.update(inner_digest);
    let full = outer.finalize();

    let mut out = [0u8; 8];
    out.copy_from_slice(&full[..8]);
    out
}

fn fips_expand_key_bits(input: &[u8; 21]) -> [u8; 24] {
    let mut buf = [0u8; 21];
    for (dst, &src) in buf.iter_mut().zip(input.iter()) {
        *dst = FIPS_REVERSE_TABLE[usize::from(src)];
    }

    let mut out = [0u8; 24];
    let mut b = 0usize;
    for slot in &mut out {
        let p = b / 8;
        let r = b % 8;
        if r <= 1 {
            *slot = (buf[p] << r) & 0xFE;
        } else {
            let c = (buf[p] << r) | (buf[p + 1] >> (8 - r));
            *slot = c & 0xFE;
        }
        b += 7;
    }

    for byte in &mut out {
        *byte = FIPS_ODDPARITY_TABLE[usize::from(FIPS_REVERSE_TABLE[usize::from(*byte)])];
    }
    out
}

#[derive(Clone)]
struct Rc4DirectionState {
    method: EncryptionMethod,
    key_len: usize,
    mac_key: [u8; 16],
    initial_key: [u8; 16],
    current_key: [u8; 16],
    cipher: Rc4,
    use_count: u32,
    checksum_use_count: u32,
}

impl Rc4DirectionState {
    fn new(method: EncryptionMethod, key_len: usize, mac_key: [u8; 16], initial_key: [u8; 16]) -> Self {
        let cipher = Rc4::new(&initial_key[..key_len]);
        Self {
            method,
            key_len,
            mac_key,
            initial_key,
            current_key: initial_key,
            cipher,
            use_count: 0,
            checksum_use_count: 0,
        }
    }

    fn update_session_key(&mut self) {
        let mut sha = sha1::Sha1::new();
        sha.update(&self.initial_key[..self.key_len]);
        sha.update(PAD1);
        sha.update(&self.current_key[..self.key_len]);
        let sha_digest = sha.finalize();

        let mut md5 = md5::Md5::new();
        md5.update(&self.initial_key[..self.key_len]);
        md5.update(PAD2);
        md5.update(sha_digest);
        let md5_digest = md5.finalize();
        self.current_key.copy_from_slice(&md5_digest);

        let mut tmp_rc4 = Rc4::new(&self.current_key[..self.key_len]);
        let encrypted_key = tmp_rc4.process(&self.current_key[..self.key_len]);
        self.current_key[..self.key_len].copy_from_slice(&encrypted_key);

        if self.method == EncryptionMethod::BIT_40 {
            self.current_key[..3].copy_from_slice(&SALT_40_56);
        } else if self.method == EncryptionMethod::BIT_56 {
            self.current_key[0] = SALT_40_56[0];
        }

        self.cipher = Rc4::new(&self.current_key[..self.key_len]);
        self.use_count = 0;
    }

    fn compute_mac(&self, plaintext: &[u8], salted: bool, count: u32) -> [u8; 8] {
        let len_le = u32::try_from(plaintext.len()).unwrap_or(u32::MAX).to_le_bytes();
        let mut sha = sha1::Sha1::new();
        sha.update(&self.mac_key[..self.key_len]);
        sha.update(PAD1);
        sha.update(len_le);
        sha.update(plaintext);
        if salted {
            sha.update(count.to_le_bytes());
        }
        let sha_digest = sha.finalize();

        let mut md5 = md5::Md5::new();
        md5.update(&self.mac_key[..self.key_len]);
        md5.update(PAD2);
        md5.update(sha_digest);
        let full = md5.finalize();
        let mut out = [0u8; 8];
        out.copy_from_slice(&full[..8]);
        out
    }

    fn encrypt(&mut self, plaintext: &[u8], salted: bool) -> ([u8; 8], Vec<u8>) {
        if self.use_count >= KEY_UPDATE_INTERVAL {
            self.update_session_key();
        }
        let mac = self.compute_mac(plaintext, salted, self.checksum_use_count);
        let ciphertext = self.cipher.process(plaintext);
        self.use_count = self.use_count.wrapping_add(1);
        self.checksum_use_count = self.checksum_use_count.wrapping_add(1);
        (mac, ciphertext)
    }

    fn decrypt(&mut self, ciphertext: &[u8], expected_mac: &[u8; 8], salted: bool) -> Result<Vec<u8>, String> {
        if self.use_count >= KEY_UPDATE_INTERVAL {
            self.update_session_key();
        }
        let count_for_mac = self.checksum_use_count;
        let plaintext = self.cipher.process(ciphertext);
        self.use_count = self.use_count.wrapping_add(1);
        self.checksum_use_count = self.checksum_use_count.wrapping_add(1);
        let computed_mac = self.compute_mac(&plaintext, salted, count_for_mac);
        if computed_mac != *expected_mac {
            return Err(String::from("Standard RDP RC4 MAC verification failed"));
        }
        Ok(plaintext)
    }
}

#[derive(Clone)]
struct FipsDirectionState {
    sign_key: [u8; 20],
    cipher: TripleDesCbc,
    use_count: u32,
}

impl FipsDirectionState {
    fn new(sign_key: [u8; 20], des_key: [u8; 24]) -> Self {
        Self {
            sign_key,
            cipher: TripleDesCbc::new(&des_key, &FIPS_INITIAL_IV),
            use_count: 0,
        }
    }

    fn encrypt(&mut self, plaintext: &[u8]) -> (u8, [u8; 8], Vec<u8>) {
        let pad_len = (8 - (plaintext.len() % 8)) % 8;
        let mac = hmac_sha1_8(&self.sign_key, plaintext, self.use_count);
        let mut buf = Vec::with_capacity(plaintext.len() + pad_len);
        buf.extend_from_slice(plaintext);
        buf.resize(plaintext.len() + pad_len, 0u8);
        self.cipher.encrypt_in_place(&mut buf);
        self.use_count = self.use_count.wrapping_add(1);
        (u8::try_from(pad_len).unwrap_or(0), mac, buf)
    }

    fn decrypt(&mut self, ciphertext: &[u8], pad_len: u8, expected_mac: &[u8; 8]) -> Result<Vec<u8>, String> {
        if ciphertext.is_empty() || !ciphertext.len().is_multiple_of(8) {
            return Err(format!(
                "FIPS ciphertext length {} is not a non-zero multiple of 8",
                ciphertext.len()
            ));
        }
        let pad = usize::from(pad_len);
        if pad >= 8 || pad > ciphertext.len() {
            return Err(format!("invalid FIPS pad length {pad_len}"));
        }
        let mut buf = ciphertext.to_vec();
        self.cipher.decrypt_in_place(&mut buf);
        let unpadded_len = buf.len() - pad;
        let count_for_mac = self.use_count;
        self.use_count = self.use_count.wrapping_add(1);
        let computed = hmac_sha1_8(&self.sign_key, &buf[..unpadded_len], count_for_mac);
        if computed != *expected_mac {
            return Err(String::from("Standard RDP FIPS HMAC-SHA1 verification failed"));
        }
        buf.truncate(unpadded_len);
        Ok(buf)
    }
}

#[derive(Clone)]
enum DirectionCipher {
    Rc4(Rc4DirectionState),
    Fips(FipsDirectionState),
}

impl DirectionCipher {
    fn is_fips(&self) -> bool {
        matches!(self, Self::Fips(_))
    }
}

/// Negotiated Standard RDP Security summary for diagnostics and UI indicators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StandardRdpSecurityInfo {
    pub encryption_method: EncryptionMethod,
    pub encryption_level: EncryptionLevel,
}

/// Outbound (client -> server) frame encryptor for Standard RDP Security.
pub struct StandardRdpEncryptor {
    info: StandardRdpSecurityInfo,
    cipher: DirectionCipher,
    io_channel_id: u16,
    message_channel_id: Option<u16>,
    encrypt_client_license: Arc<AtomicBool>,
    use_salted_checksum: bool,
}

impl fmt::Debug for StandardRdpEncryptor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StandardRdpEncryptor")
            .field("encryption_method", &self.info.encryption_method)
            .field("encryption_level", &self.info.encryption_level)
            .finish()
    }
}

/// Inbound (server -> client) frame decryptor for Standard RDP Security.
pub struct StandardRdpDecryptor {
    info: StandardRdpSecurityInfo,
    cipher: DirectionCipher,
    io_channel_id: u16,
    message_channel_id: Option<u16>,
    encrypt_client_license: Arc<AtomicBool>,
}

impl fmt::Debug for StandardRdpDecryptor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StandardRdpDecryptor")
            .field("encryption_method", &self.info.encryption_method)
            .field("encryption_level", &self.info.encryption_level)
            .finish()
    }
}

/// Full bidirectional Standard RDP Security state produced after Security Exchange.
pub struct StandardRdpSecurity {
    encryptor: StandardRdpEncryptor,
    decryptor: StandardRdpDecryptor,
}

impl fmt::Debug for StandardRdpSecurity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StandardRdpSecurity")
            .field("encryption_method", &self.encryptor.info.encryption_method)
            .field("encryption_level", &self.encryptor.info.encryption_level)
            .finish()
    }
}

fn derive_direction_ciphers(
    method: EncryptionMethod,
    client_random: &[u8; 32],
    server_random: &[u8; 32],
    is_server: bool,
) -> Result<(DirectionCipher, DirectionCipher), String> {
    if method == EncryptionMethod::FIPS {
        let mut client_encrypt_key_t = [0u8; 21];
        let mut sha = sha1::Sha1::new();
        sha.update(&client_random[16..32]);
        sha.update(&server_random[16..32]);
        client_encrypt_key_t[..20].copy_from_slice(&sha.finalize());
        client_encrypt_key_t[20] = client_encrypt_key_t[0];

        let mut client_decrypt_key_t = [0u8; 21];
        let mut sha = sha1::Sha1::new();
        sha.update(&client_random[0..16]);
        sha.update(&server_random[0..16]);
        client_decrypt_key_t[..20].copy_from_slice(&sha.finalize());
        client_decrypt_key_t[20] = client_decrypt_key_t[0];

        let mut sign_key = [0u8; 20];
        let mut sha = sha1::Sha1::new();
        sha.update(&client_decrypt_key_t[..20]);
        sha.update(&client_encrypt_key_t[..20]);
        sign_key.copy_from_slice(&sha.finalize());

        let c2s_key = fips_expand_key_bits(&client_encrypt_key_t);
        let s2c_key = fips_expand_key_bits(&client_decrypt_key_t);

        let (enc_key, dec_key) = if is_server {
            (s2c_key, c2s_key)
        } else {
            (c2s_key, s2c_key)
        };

        return Ok((
            DirectionCipher::Fips(FipsDirectionState::new(sign_key, enc_key)),
            DirectionCipher::Fips(FipsDirectionState::new(sign_key, dec_key)),
        ));
    }

    let key_len = match method {
        EncryptionMethod::BIT_40 | EncryptionMethod::BIT_56 => 8,
        EncryptionMethod::BIT_128 => 16,
        _ => return Err(format!("unsupported Standard RDP encryption method: {method:?}")),
    };

    let mut pre_master_secret = [0u8; 48];
    pre_master_secret[..24].copy_from_slice(&client_random[..24]);
    pre_master_secret[24..].copy_from_slice(&server_random[..24]);

    let mut master_secret = [0u8; 48];
    master_secret[0..16].copy_from_slice(&salted_hash(&pre_master_secret, b"A", client_random, server_random));
    master_secret[16..32].copy_from_slice(&salted_hash(&pre_master_secret, b"BB", client_random, server_random));
    master_secret[32..48].copy_from_slice(&salted_hash(&pre_master_secret, b"CCC", client_random, server_random));

    let mut session_key_blob = [0u8; 48];
    session_key_blob[0..16].copy_from_slice(&salted_hash(&master_secret, b"X", client_random, server_random));
    session_key_blob[16..32].copy_from_slice(&salted_hash(&master_secret, b"YY", client_random, server_random));
    session_key_blob[32..48].copy_from_slice(&salted_hash(&master_secret, b"ZZZ", client_random, server_random));

    let mut mac_key = [0u8; 16];
    mac_key.copy_from_slice(&session_key_blob[0..16]);

    let mut s2c_key = final_hash(&session_key_blob[16..32], client_random, server_random);
    let mut c2s_key = final_hash(&session_key_blob[32..48], client_random, server_random);

    if method == EncryptionMethod::BIT_40 {
        mac_key[..3].copy_from_slice(&SALT_40_56);
        s2c_key[..3].copy_from_slice(&SALT_40_56);
        c2s_key[..3].copy_from_slice(&SALT_40_56);
    } else if method == EncryptionMethod::BIT_56 {
        mac_key[0] = SALT_40_56[0];
        s2c_key[0] = SALT_40_56[0];
        c2s_key[0] = SALT_40_56[0];
    }

    let (enc_key, dec_key) = if is_server {
        (s2c_key, c2s_key)
    } else {
        (c2s_key, s2c_key)
    };

    Ok((
        DirectionCipher::Rc4(Rc4DirectionState::new(method, key_len, mac_key, enc_key)),
        DirectionCipher::Rc4(Rc4DirectionState::new(method, key_len, mac_key, dec_key)),
    ))
}

/// Encrypts the 32-byte `client_random` with the RSA public key embedded in
/// `SC_SECURITY.server_cert` (`SERVER_CERTIFICATE`, proprietary or X.509).
pub fn encrypt_client_random_with_server_cert(
    server_cert_bytes: &[u8],
    client_random: &[u8; 32],
) -> Result<Vec<u8>, String> {
    let cert = decode::<ServerCertificate>(server_cert_bytes)
        .map_err(|err| format!("failed to decode Standard RDP server certificate: {err}"))?;

    match &cert.certificate {
        CertificateType::Proprietary(prop) => encrypt_with_modulus_exponent(
            client_random,
            &prop.public_key.modulus,
            prop.public_key.public_exponent,
        )
        .map_err(|err| format!("failed to RSA-encrypt client random with proprietary cert: {err}")),
        CertificateType::X509(_) => {
            let public_key_der = cert
                .get_public_key()
                .map_err(|err| format!("failed to extract X.509 public key: {err:?}"))?;
            encrypt_with_public_key(client_random, &public_key_der)
                .map_err(|err| format!("failed to RSA-encrypt client random with X.509 cert: {err}"))
        }
    }
}

impl StandardRdpSecurity {
    /// Initializes client-side Standard RDP Security from the server's `SC_SECURITY`
    /// block and a freshly generated 32-byte `client_random`, returning both the
    /// active security context and the `SecurityExchangePdu` to transmit.
    pub fn new_client(
        server_security: &ServerSecurityData,
        client_random: [u8; 32],
        io_channel_id: u16,
        message_channel_id: Option<u16>,
    ) -> Result<(Self, SecurityExchangePdu), String> {
        if server_security.encryption_level == EncryptionLevel::None || server_security.encryption_method.is_empty() {
            return Err(String::from(
                "cannot initialize Standard RDP encryption for ENCRYPTION_LEVEL_NONE",
            ));
        }

        let server_random = server_security
            .server_random
            .as_ref()
            .ok_or_else(|| String::from("SC_SECURITY missing 32-byte server random"))?;
        if server_security.server_cert.is_empty() {
            return Err(String::from("SC_SECURITY missing server certificate"));
        }

        let encrypted_client_random =
            encrypt_client_random_with_server_cert(&server_security.server_cert, &client_random)?;

        let (encrypt_cipher, decrypt_cipher) = derive_direction_ciphers(
            server_security.encryption_method,
            &client_random,
            server_random,
            false,
        )?;

        let info = StandardRdpSecurityInfo {
            encryption_method: server_security.encryption_method,
            encryption_level: server_security.encryption_level,
        };
        let encrypt_client_license = Arc::new(AtomicBool::new(
            server_security.encryption_method == EncryptionMethod::FIPS,
        ));

        let security = Self {
            encryptor: StandardRdpEncryptor {
                info,
                cipher: encrypt_cipher,
                io_channel_id,
                message_channel_id,
                encrypt_client_license: Arc::clone(&encrypt_client_license),
                use_salted_checksum: false,
            },
            decryptor: StandardRdpDecryptor {
                info,
                cipher: decrypt_cipher,
                io_channel_id,
                message_channel_id,
                encrypt_client_license,
            },
        };

        Ok((security, SecurityExchangePdu::new(encrypted_client_random)))
    }

    pub fn info(&self) -> StandardRdpSecurityInfo {
        self.encryptor.info
    }

    pub fn encrypt_frame(&mut self, plain_frame: &[u8]) -> Result<Vec<u8>, String> {
        self.encryptor.encrypt_frame(plain_frame)
    }

    pub fn encrypt_frames(&mut self, plain_frames: &[u8]) -> Result<Vec<u8>, String> {
        self.encryptor.encrypt_frames(plain_frames)
    }

    pub fn decrypt_frame(&mut self, wire_frame: &[u8]) -> Result<Vec<u8>, String> {
        self.decryptor.decrypt_frame(wire_frame)
    }

    /// Splits into independent outbound encryptor and inbound decryptor halves.
    pub fn split(self) -> (StandardRdpEncryptor, StandardRdpDecryptor) {
        (self.encryptor, self.decryptor)
    }

    #[cfg(test)]
    pub(crate) fn new_pair_for_test(
        method: EncryptionMethod,
        level: EncryptionLevel,
        client_random: [u8; 32],
        server_random: [u8; 32],
        io_channel_id: u16,
        message_channel_id: Option<u16>,
    ) -> (Self, Self) {
        let (c_enc, c_dec) = derive_direction_ciphers(method, &client_random, &server_random, false).unwrap();
        let (s_enc, s_dec) = derive_direction_ciphers(method, &client_random, &server_random, true).unwrap();
        let info = StandardRdpSecurityInfo {
            encryption_method: method,
            encryption_level: level,
        };
        let c_lic = Arc::new(AtomicBool::new(method == EncryptionMethod::FIPS));
        let s_lic = Arc::new(AtomicBool::new(method == EncryptionMethod::FIPS));
        let client = Self {
            encryptor: StandardRdpEncryptor {
                info,
                cipher: c_enc,
                io_channel_id,
                message_channel_id,
                encrypt_client_license: Arc::clone(&c_lic),
                use_salted_checksum: false,
            },
            decryptor: StandardRdpDecryptor {
                info,
                cipher: c_dec,
                io_channel_id,
                message_channel_id,
                encrypt_client_license: c_lic,
            },
        };
        let server = Self {
            encryptor: StandardRdpEncryptor {
                info,
                cipher: s_enc,
                io_channel_id,
                message_channel_id,
                encrypt_client_license: Arc::clone(&s_lic),
                use_salted_checksum: false,
            },
            decryptor: StandardRdpDecryptor {
                info,
                cipher: s_dec,
                io_channel_id,
                message_channel_id,
                encrypt_client_license: s_lic,
            },
        };
        (client, server)
    }
}

/// Checks if a plaintext client `SendDataRequest.user_data` already begins with
/// a `BasicSecurityHeader` (`INFO_PKT`, `LICENSE_PKT`, or message-channel PDU).
///
/// Restricted strictly to `io_channel_id` and `message_channel_id` because static
/// virtual-channel payloads start with a 4-byte `ChannelPduHeader.length` (e.g.
/// 64 = `0x00000040`, 128 = `0x00000080`, 2048 = `0x00000800`) which would
/// otherwise collide with `INFO_PKT` / `LICENSE_PKT` / `TRANSPORT_RSP`.
fn detect_existing_client_security_header(
    user_data: &[u8],
    channel_id: u16,
    io_channel_id: u16,
    message_channel_id: Option<u16>,
) -> Option<BasicSecurityHeaderFlags> {
    if user_data.len() < BASIC_SECURITY_HEADER_SIZE {
        return None;
    }
    // IronRDP always encodes `flagsHi = 0` in BasicSecurityHeader, whereas
    // ShareControlHeader always has non-zero pduType (version 0x10) at bytes [2..4].
    if user_data[2] != 0 || user_data[3] != 0 {
        return None;
    }
    let raw_flags = u16::from_le_bytes([user_data[0], user_data[1]]);
    let flags = BasicSecurityHeaderFlags::from_bits_truncate(raw_flags);
    if Some(channel_id) == message_channel_id {
        if flags.intersects(
            BasicSecurityHeaderFlags::AUTODETECT_REQ
                | BasicSecurityHeaderFlags::AUTODETECT_RSP
                | BasicSecurityHeaderFlags::HEARTBEAT
                | BasicSecurityHeaderFlags::TRANSPORT_REQ
                | BasicSecurityHeaderFlags::TRANSPORT_RSP,
        ) {
            return Some(flags);
        }
        return None;
    }
    if channel_id != io_channel_id {
        return None;
    }
    if flags == BasicSecurityHeaderFlags::INFO_PKT
        || flags == BasicSecurityHeaderFlags::LICENSE_PKT
        || flags == BasicSecurityHeaderFlags::TRANSPORT_RSP
    {
        return Some(flags);
    }
    None
}

fn next_frame_len(buf: &[u8]) -> Result<usize, String> {
    if buf.is_empty() {
        return Ok(0);
    }
    if buf[0] == 0x03 {
        if buf.len() < 4 {
            return Err(String::from("truncated TPKT header"));
        }
        let len = usize::from(u16::from_be_bytes([buf[2], buf[3]]));
        if len < 4 || len > buf.len() {
            return Err(format!("invalid TPKT frame length {len} (buffer len {})", buf.len()));
        }
        Ok(len)
    } else if (buf[0] & 0x03) == 0x00 {
        if buf.len() < 2 {
            return Err(String::from("truncated Fast-Path header"));
        }
        let mut cursor = ReadCursor::new(&buf[1..]);
        let (len, _sz) = per::read_length(&mut cursor).map_err(|e| format!("invalid Fast-Path PER length: {e}"))?;
        let len = usize::from(len);
        if len < 2 || len > buf.len() {
            return Err(format!("invalid Fast-Path frame length {len} (buffer len {})", buf.len()));
        }
        Ok(len)
    } else {
        Err(format!("unrecognized RDP frame leading byte 0x{:02x}", buf[0]))
    }
}

fn encrypt_payload(
    cipher: &mut DirectionCipher,
    plaintext: &[u8],
    salted: bool,
    out: &mut Vec<u8>,
) -> bool {
    match cipher {
        DirectionCipher::Rc4(rc4) => {
            let (mac, ct) = rc4.encrypt(plaintext, salted);
            out.extend_from_slice(&mac);
            out.extend_from_slice(&ct);
            salted
        }
        DirectionCipher::Fips(fips) => {
            let (pad_len, mac, ct) = fips.encrypt(plaintext);
            out.extend_from_slice(&FIPS_HEADER_LENGTH.to_le_bytes());
            out.push(FIPS_VERSION_1);
            out.push(pad_len);
            out.extend_from_slice(&mac);
            out.extend_from_slice(&ct);
            false
        }
    }
}

fn decrypt_payload(
    cipher: &mut DirectionCipher,
    encrypted: &[u8],
    salted: bool,
) -> Result<Vec<u8>, String> {
    match cipher {
        DirectionCipher::Rc4(rc4) => {
            if encrypted.len() < MAC_SIGNATURE_LEN {
                return Err(String::from("Standard RDP RC4 payload shorter than 8-byte MAC"));
            }
            let mut mac = [0u8; 8];
            mac.copy_from_slice(&encrypted[..MAC_SIGNATURE_LEN]);
            rc4.decrypt(&encrypted[MAC_SIGNATURE_LEN..], &mac, salted)
        }
        DirectionCipher::Fips(fips) => {
            if encrypted.len() < FIPS_INFO_LEN + MAC_SIGNATURE_LEN {
                return Err(String::from("Standard RDP FIPS payload shorter than 12-byte FIPS header"));
            }
            let hdr_len = u16::from_le_bytes([encrypted[0], encrypted[1]]);
            let version = encrypted[2];
            let pad_len = encrypted[3];
            if hdr_len != FIPS_HEADER_LENGTH || version != FIPS_VERSION_1 {
                return Err(format!(
                    "unexpected Standard RDP FIPS header (len=0x{hdr_len:04x}, version={version})"
                ));
            }
            let mut mac = [0u8; 8];
            mac.copy_from_slice(&encrypted[FIPS_INFO_LEN..FIPS_INFO_LEN + MAC_SIGNATURE_LEN]);
            fips.decrypt(&encrypted[FIPS_INFO_LEN + MAC_SIGNATURE_LEN..], pad_len, &mac)
        }
    }
}

fn write_per_len_vec(dst: &mut Vec<u8>, len: usize) -> Result<(), String> {
    if len > 0x7FFF {
        return Err(format!("Fast-Path length overflow: {len}"));
    }
    let len_u16 = u16::try_from(len).map_err(|_| format!("Fast-Path length overflow: {len}"))?;
    if len_u16 <= 0x7F {
        dst.push(u8::try_from(len_u16).unwrap_or(0));
    } else {
        dst.push(u8::try_from((len_u16 >> 8) | 0x80).unwrap_or(0));
        dst.push(u8::try_from(len_u16 & 0xFF).unwrap_or(0));
    }
    Ok(())
}

impl StandardRdpEncryptor {
    pub fn info(&self) -> StandardRdpSecurityInfo {
        self.info
    }

    pub fn set_use_salted_checksum(&mut self, enabled: bool) {
        self.use_salted_checksum = enabled && !self.cipher.is_fips();
    }

    /// Encrypts a buffer containing one or more concatenated plaintext RDP frames
    /// (TPKT Slow-Path or Fast-Path Input).
    pub fn encrypt_frames(&mut self, plain_frames: &[u8]) -> Result<Vec<u8>, String> {
        let mut out = Vec::with_capacity(plain_frames.len() + 32);
        let mut offset = 0usize;
        while offset < plain_frames.len() {
            let frame_len = next_frame_len(&plain_frames[offset..])?;
            let encrypted = self.encrypt_frame(&plain_frames[offset..offset + frame_len])?;
            out.extend_from_slice(&encrypted);
            offset += frame_len;
        }
        Ok(out)
    }

    /// Encrypts a single outbound plaintext RDP frame (TPKT or Fast-Path Input).
    pub fn encrypt_frame(&mut self, plain_frame: &[u8]) -> Result<Vec<u8>, String> {
        if plain_frame.is_empty() {
            return Ok(Vec::new());
        }

        if plain_frame[0] == 0x03 {
            let x224 = decode::<X224<McsMessage<'_>>>(plain_frame)
                .map_err(|err| format!("failed to decode outbound MCS frame for encryption: {err}"))?
                .0;
            match x224 {
                McsMessage::SendDataRequest(req) => {
                    let user_data = req.user_data.as_ref();
                    let existing_flags = detect_existing_client_security_header(
                        user_data,
                        req.channel_id,
                        self.io_channel_id,
                        self.message_channel_id,
                    );

                    // Per [MS-RDPBCGR] 5.3.2, client licensing PDUs stay unencrypted
                    // unless the server requested SEC_LICENSE_ENCRYPT_CS or FIPS is active.
                    if existing_flags == Some(BasicSecurityHeaderFlags::LICENSE_PKT)
                        && !self.cipher.is_fips()
                        && !self.encrypt_client_license.load(Ordering::Acquire)
                    {
                        return Ok(plain_frame.to_vec());
                    }

                    let (mut flags, plaintext) = match existing_flags {
                        Some(f) => (f, &user_data[BASIC_SECURITY_HEADER_SIZE..]),
                        None => (BasicSecurityHeaderFlags::empty(), user_data),
                    };

                    flags.insert(BasicSecurityHeaderFlags::ENCRYPT);
                    let salted = self.use_salted_checksum && !self.cipher.is_fips();
                    if salted {
                        flags.insert(BasicSecurityHeaderFlags::SECURE_CHECKSUM);
                    }

                    let mut encrypted_user_data = Vec::with_capacity(BASIC_SECURITY_HEADER_SIZE + 20 + plaintext.len());
                    encrypted_user_data.extend_from_slice(&flags.bits().to_le_bytes());
                    encrypted_user_data.extend_from_slice(&0u16.to_le_bytes());
                    encrypt_payload(&mut self.cipher, plaintext, salted, &mut encrypted_user_data);

                    let wrapped = McsMessage::SendDataRequest(SendDataRequest {
                        initiator_id: req.initiator_id,
                        channel_id: req.channel_id,
                        user_data: Cow::Owned(encrypted_user_data),
                    });
                    encode_vec(&X224(wrapped))
                        .map_err(|err| format!("failed to re-encode encrypted SendDataRequest: {err}"))
                }
                _ => Ok(plain_frame.to_vec()),
            }
        } else if (plain_frame[0] & 0x03) == 0x00 {
            self.encrypt_fast_path_input(plain_frame)
        } else {
            Err(format!(
                "unrecognized outbound RDP frame byte 0x{:02x}",
                plain_frame[0]
            ))
        }
    }

    fn encrypt_fast_path_input(&mut self, plain_frame: &[u8]) -> Result<Vec<u8>, String> {
        let mut cursor = ReadCursor::new(plain_frame);
        let first_byte = cursor.read_u8();
        let num_events_inline = first_byte.get_bits(2..6);
        let (total_len, _len_size) =
            per::read_length(&mut cursor).map_err(|e| format!("invalid Fast-Path input length: {e}"))?;
        let total_len = usize::from(total_len);
        let header_consumed = plain_frame.len() - cursor.len();
        if total_len < header_consumed || total_len > plain_frame.len() {
            return Err(String::from("truncated Fast-Path input frame"));
        }
        // Per [MS-RDPBCGR] 2.2.8.1.2 (TS_FP_INPUT_PDU), when `fpInputHeader.numEvents == 0`,
        // the extended 1-byte `numEvents` field sits AFTER `fipsInformation` and `dataSignature`
        // and MUST be signed and encrypted together with `fpInputEvents`.
        let plaintext = &plain_frame[header_consumed..total_len];
        if num_events_inline == 0 && plaintext.is_empty() {
            return Err(String::from("Fast-Path input missing numEvents byte"));
        }

        let salted = self.use_salted_checksum && !self.cipher.is_fips();
        let mut body = Vec::with_capacity(plaintext.len() + 20);
        encrypt_payload(&mut self.cipher, plaintext, salted, &mut body);

        let mut enc_flags = EncryptionFlags::ENCRYPTED;
        if salted {
            enc_flags.insert(EncryptionFlags::SECURE_CHECKSUM);
        }
        let mut new_first_byte = 0u8;
        new_first_byte.set_bits(0..2, 0);
        new_first_byte.set_bits(2..6, num_events_inline);
        new_first_byte.set_bits(6..8, enc_flags.bits());

        let tentative = 1 + 1 + body.len();
        let new_total_len = if tentative <= 0x7F { tentative } else { 1 + 2 + body.len() };

        let mut out = Vec::with_capacity(new_total_len);
        out.push(new_first_byte);
        write_per_len_vec(&mut out, new_total_len)?;
        out.extend_from_slice(&body);
        Ok(out)
    }

    /// Server-side slow-path & fast-path encryption helper used in round-trip tests.
    #[cfg(test)]
    pub(crate) fn encrypt_server_frame_for_test(
        &mut self,
        plain_frame: &[u8],
        extra_flags: BasicSecurityHeaderFlags,
        flags_hi: u16,
    ) -> Result<Vec<u8>, String> {
        if self.info.encryption_level == EncryptionLevel::Low {
            return Ok(plain_frame.to_vec());
        }
        if plain_frame[0] == 0x03 {
            let x224 = decode::<X224<McsMessage<'_>>>(plain_frame).unwrap().0;
            let McsMessage::SendDataIndication(ind) = x224 else {
                return Ok(plain_frame.to_vec());
            };
            let user_data = ind.user_data.as_ref();
            let (base_flags, plaintext) = if !extra_flags.is_empty() && user_data.len() >= BASIC_SECURITY_HEADER_SIZE {
                let hdr = decode::<BasicSecurityHeader>(&user_data[..BASIC_SECURITY_HEADER_SIZE]).unwrap();
                (hdr.flags | extra_flags, &user_data[BASIC_SECURITY_HEADER_SIZE..])
            } else {
                (BasicSecurityHeaderFlags::empty(), user_data)
            };
            let mut flags = base_flags | BasicSecurityHeaderFlags::ENCRYPT;
            let salted = self.use_salted_checksum && !self.cipher.is_fips();
            if salted {
                flags.insert(BasicSecurityHeaderFlags::SECURE_CHECKSUM);
            }
            let mut enc_user_data = Vec::new();
            enc_user_data.extend_from_slice(&flags.bits().to_le_bytes());
            enc_user_data.extend_from_slice(&flags_hi.to_le_bytes());
            encrypt_payload(&mut self.cipher, plaintext, salted, &mut enc_user_data);
            let wrapped = McsMessage::SendDataIndication(SendDataIndication {
                initiator_id: ind.initiator_id,
                channel_id: ind.channel_id,
                user_data: Cow::Owned(enc_user_data),
            });
            encode_vec(&X224(wrapped)).map_err(|e| format!("{e}"))
        } else {
            let mut cursor = ReadCursor::new(plain_frame);
            let header = FastPathHeader::decode(&mut cursor).map_err(|e| format!("{e}"))?;
            let plaintext = cursor.read_slice(header.data_length);
            let salted = self.use_salted_checksum && !self.cipher.is_fips();
            let mut body = Vec::new();
            encrypt_payload(&mut self.cipher, plaintext, salted, &mut body);
            let mut flags = EncryptionFlags::ENCRYPTED;
            if salted {
                flags.insert(EncryptionFlags::SECURE_CHECKSUM);
            }
            let new_hdr = FastPathHeader::new(flags, body.len());
            let mut out = encode_vec(&new_hdr).map_err(|e| format!("{e}"))?;
            out.extend_from_slice(&body);
            Ok(out)
        }
    }
}

impl StandardRdpDecryptor {
    pub fn info(&self) -> StandardRdpSecurityInfo {
        self.info
    }

    /// Decrypts a single inbound wire RDP frame (TPKT Slow-Path or Fast-Path Output).
    pub fn decrypt_frame(&mut self, wire_frame: &[u8]) -> Result<Vec<u8>, String> {
        if wire_frame.is_empty() {
            return Ok(Vec::new());
        }

        // Under ENCRYPTION_LEVEL_LOW only client -> server traffic is encrypted.
        if self.info.encryption_level == EncryptionLevel::Low {
            return Ok(wire_frame.to_vec());
        }

        if wire_frame[0] == 0x03 {
            let x224 = decode::<X224<McsMessage<'_>>>(wire_frame)
                .map_err(|err| format!("failed to decode inbound MCS frame for decryption: {err}"))?
                .0;
            match x224 {
                McsMessage::SendDataIndication(ind) => {
                    let user_data = ind.user_data.as_ref();
                    if user_data.len() < BASIC_SECURITY_HEADER_SIZE {
                        return Err(String::from("inbound Standard RDP SendDataIndication missing security header"));
                    }
                    // Ignore flagsHi (Windows 2003 R2 populates non-zero bytes such as 0x0302).
                    let raw_flags = u16::from_le_bytes([user_data[0], user_data[1]]);
                    let flags = BasicSecurityHeaderFlags::from_bits_truncate(raw_flags);

                    if ind.channel_id == self.io_channel_id
                        && flags.contains(BasicSecurityHeaderFlags::LICENSE_ENCRYPT_CS)
                    {
                        self.encrypt_client_license.store(true, Ordering::Release);
                    }

                    if !flags.contains(BasicSecurityHeaderFlags::ENCRYPT) {
                        return Ok(wire_frame.to_vec());
                    }

                    let salted = flags.contains(BasicSecurityHeaderFlags::SECURE_CHECKSUM);
                    let plaintext = decrypt_payload(&mut self.cipher, &user_data[BASIC_SECURITY_HEADER_SIZE..], salted)?;

                    let is_control_channel =
                        ind.channel_id == self.io_channel_id || Some(ind.channel_id) == self.message_channel_id;
                    let preserved = if is_control_channel {
                        flags.intersection(PRESERVED_SECURITY_HEADER_FLAGS)
                    } else {
                        BasicSecurityHeaderFlags::empty()
                    };
                    let plain_user_data = if !preserved.is_empty() {
                        let mut buf = Vec::with_capacity(BASIC_SECURITY_HEADER_SIZE + plaintext.len());
                        buf.extend_from_slice(&preserved.bits().to_le_bytes());
                        buf.extend_from_slice(&0u16.to_le_bytes());
                        buf.extend_from_slice(&plaintext);
                        buf
                    } else {
                        plaintext
                    };

                    let unwrapped = McsMessage::SendDataIndication(SendDataIndication {
                        initiator_id: ind.initiator_id,
                        channel_id: ind.channel_id,
                        user_data: Cow::Owned(plain_user_data),
                    });
                    encode_vec(&X224(unwrapped))
                        .map_err(|err| format!("failed to re-encode decrypted SendDataIndication: {err}"))
                }
                _ => Ok(wire_frame.to_vec()),
            }
        } else if (wire_frame[0] & 0x03) == 0x00 {
            self.decrypt_fast_path_output(wire_frame)
        } else {
            Err(format!("unrecognized inbound RDP frame byte 0x{:02x}", wire_frame[0]))
        }
    }

    fn decrypt_fast_path_output(&mut self, wire_frame: &[u8]) -> Result<Vec<u8>, String> {
        let mut cursor = ReadCursor::new(wire_frame);
        let header = FastPathHeader::decode(&mut cursor)
            .map_err(|err| format!("failed to decode inbound Fast-Path header: {err}"))?;
        if !header.flags.contains(EncryptionFlags::ENCRYPTED) {
            return Ok(wire_frame.to_vec());
        }
        if cursor.len() < header.data_length {
            return Err(String::from("truncated encrypted Fast-Path output frame"));
        }
        let encrypted = cursor.read_slice(header.data_length);
        let salted = header.flags.contains(EncryptionFlags::SECURE_CHECKSUM);
        let plaintext = decrypt_payload(&mut self.cipher, encrypted, salted)?;
        let plain_header = FastPathHeader::new(EncryptionFlags::empty(), plaintext.len());
        let mut out = encode_vec(&plain_header)
            .map_err(|err| format!("failed to re-encode decrypted Fast-Path header: {err}"))?;
        out.extend_from_slice(&plaintext);
        Ok(out)
    }

    /// Server-side decrypt helper used in unit tests to verify client -> server frames.
    #[cfg(test)]
    pub(crate) fn decrypt_client_frame_for_test(&mut self, wire_frame: &[u8]) -> Result<Vec<u8>, String> {
        if wire_frame[0] == 0x03 {
            let x224 = decode::<X224<McsMessage<'_>>>(wire_frame).map_err(|e| format!("{e}"))?.0;
            let McsMessage::SendDataRequest(req) = x224 else {
                return Ok(wire_frame.to_vec());
            };
            let user_data = req.user_data.as_ref();
            let raw_flags = u16::from_le_bytes([user_data[0], user_data[1]]);
            let flags = BasicSecurityHeaderFlags::from_bits_truncate(raw_flags);
            if !flags.contains(BasicSecurityHeaderFlags::ENCRYPT) {
                return Ok(wire_frame.to_vec());
            }
            let salted = flags.contains(BasicSecurityHeaderFlags::SECURE_CHECKSUM);
            let plaintext = decrypt_payload(&mut self.cipher, &user_data[BASIC_SECURITY_HEADER_SIZE..], salted)?;
            let is_control_channel =
                req.channel_id == self.io_channel_id || Some(req.channel_id) == self.message_channel_id;
            let preserved = if is_control_channel {
                flags.intersection(PRESERVED_SECURITY_HEADER_FLAGS)
            } else {
                BasicSecurityHeaderFlags::empty()
            };
            let plain_user_data = if !preserved.is_empty() {
                let mut buf = Vec::with_capacity(BASIC_SECURITY_HEADER_SIZE + plaintext.len());
                buf.extend_from_slice(&preserved.bits().to_le_bytes());
                buf.extend_from_slice(&0u16.to_le_bytes());
                buf.extend_from_slice(&plaintext);
                buf
            } else {
                plaintext
            };
            encode_vec(&X224(McsMessage::SendDataRequest(SendDataRequest {
                initiator_id: req.initiator_id,
                channel_id: req.channel_id,
                user_data: Cow::Owned(plain_user_data),
            })))
            .map_err(|e| format!("{e}"))
        } else {
            let mut cursor = ReadCursor::new(wire_frame);
            let first = cursor.read_u8();
            let flags = EncryptionFlags::from_bits_retain(first.get_bits(6..8));
            let num_events_inline = first.get_bits(2..6);
            let (total_len, _) = per::read_length(&mut cursor).map_err(|e| format!("{e}"))?;
            let consumed = wire_frame.len() - cursor.len();
            let encrypted = &wire_frame[consumed..usize::from(total_len)];
            let salted = flags.contains(EncryptionFlags::SECURE_CHECKSUM);
            // Per [MS-RDPBCGR] 2.2.8.1.2, when num_events_inline == 0 the extended
            // numEvents byte is inside the signed & encrypted payload after dataSignature.
            let plaintext = decrypt_payload(&mut self.cipher, encrypted, salted)?;
            if num_events_inline == 0 && plaintext.is_empty() {
                return Err(String::from("decrypted Fast-Path input missing extended numEvents byte"));
            }
            let tentative = 1 + 1 + plaintext.len();
            let new_len = if tentative <= 0x7F {
                tentative
            } else {
                1 + 2 + plaintext.len()
            };
            let mut out = Vec::with_capacity(new_len);
            let mut plain_first = 0u8;
            plain_first.set_bits(2..6, num_events_inline);
            out.push(plain_first);
            write_per_len_vec(&mut out, new_len)?;
            out.extend_from_slice(&plaintext);
            Ok(out)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcs::ConnectResponse;
    use crate::x224::X224Data;

    fn make_send_data_request(channel_id: u16, user_data: &[u8]) -> Vec<u8> {
        encode_vec(&X224(McsMessage::SendDataRequest(SendDataRequest {
            initiator_id: 1008,
            channel_id,
            user_data: Cow::Borrowed(user_data),
        })))
        .unwrap()
    }

    fn make_send_data_indication(channel_id: u16, user_data: &[u8]) -> Vec<u8> {
        encode_vec(&X224(McsMessage::SendDataIndication(SendDataIndication {
            initiator_id: 1001,
            channel_id,
            user_data: Cow::Borrowed(user_data),
        })))
        .unwrap()
    }

    #[test]
    fn fips_expand_key_bits_produces_odd_parity_24_bytes() {
        let input = [
            0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF, 0xFE, 0xDC, 0xBA, 0x98, 0x76, 0x54, 0x32, 0x10, 0x11, 0x22,
            0x33, 0x44, 0x01,
        ];
        let expanded = fips_expand_key_bits(&input);
        for byte in expanded {
            assert_eq!(byte.count_ones() % 2, 1, "DES key byte 0x{byte:02x} must have odd parity");
        }
    }

    #[test]
    fn real_windows_2003r2_connect_response_parses_and_builds_security_exchange() {
        // Real Server MCS Connect-Response captured from Windows Server 2003 R2
        // (GitHub issue #4482, rdp_mstsc.pcapng packet [03], 337 bytes).
        const WIN2003_CONNECT_RESPONSE_HEX: &str = concat!(
            "0300015102f0807f668201450a0100020100301a020122020103020100020101020100020101020300fff80201020482011f",
            "000500147c00012a14760a01010001c0004d63446e8108010c0c000400080000000000030c1000eb030400ec03ed03ee03ef",
            "03020cec00020000000200000020000000b800000023286d5fcf9e721276aef900cd57357ad5a7994d36c54536c329ae4378",
            "0b4f6601000000010000000100000006005c005253413148000000000200003f000000010001005534e90f476b234d5136a9",
            "e51bbcc948e7637149c89e493bfb2779e2f152f0ad6ffba9e852cffd756b2cf1e779ad63e4d9fc7400ca1a9348d72e240fcd",
            "25a6be00000000000000000800480086bb2e368312a7f431b4590216ea1cc7c650faa0ba6167da818e828a85e7330f679cfc",
            "99fa9155627628071ef2cf56e5ea7f64e1586a03b85d4463cd6264675f0000000000000000"
        );
        let bytes: Vec<u8> = (0..WIN2003_CONNECT_RESPONSE_HEX.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&WIN2003_CONNECT_RESPONSE_HEX[i..i + 2], 16).unwrap())
            .collect();

        let x224_data = decode::<X224<X224Data<'_>>>(&bytes).unwrap().0;
        let connect_response = decode::<ConnectResponse>(x224_data.data.as_ref()).unwrap();
        let sc_security = &connect_response.conference_create_response.gcc_blocks().security;

        assert_eq!(sc_security.encryption_method, EncryptionMethod::BIT_128);
        assert_eq!(sc_security.encryption_level, EncryptionLevel::ClientCompatible);
        assert_eq!(sc_security.server_cert.len(), 184);

        let client_random = [0x42u8; 32];
        let (sec, exchange_pdu) = StandardRdpSecurity::new_client(sc_security, client_random, 1003, None).unwrap();
        assert_eq!(sec.info().encryption_method, EncryptionMethod::BIT_128);
        assert_eq!(sec.info().encryption_level, EncryptionLevel::ClientCompatible);
        // 512-bit RSA modulus -> 64 bytes ciphertext + 8 bytes zero padding = 72 bytes (0x48)
        assert_eq!(exchange_pdu.encrypted_client_random.len(), 72);
        assert_eq!(&exchange_pdu.encrypted_client_random[64..72], &[0u8; 8]);

        let encoded = encode_vec(&exchange_pdu).unwrap();
        let decoded = decode::<SecurityExchangePdu>(&encoded).unwrap();
        assert_eq!(decoded, exchange_pdu);
    }

    #[test]
    fn roundtrip_all_methods_slow_path_and_fast_path() {
        let client_random = [0x11u8; 32];
        let server_random = [0x22u8; 32];

        for (method, level) in [
            (EncryptionMethod::BIT_40, EncryptionLevel::ClientCompatible),
            (EncryptionMethod::BIT_56, EncryptionLevel::ClientCompatible),
            (EncryptionMethod::BIT_128, EncryptionLevel::ClientCompatible),
            (EncryptionMethod::BIT_128, EncryptionLevel::High),
            (EncryptionMethod::FIPS, EncryptionLevel::Fips),
        ] {
            let (mut client, mut server) =
                StandardRdpSecurity::new_pair_for_test(method, level, client_random, server_random, 1003, Some(1009));

            // 1. ClientInfoPdu (existing BasicSecurityHeader with INFO_PKT)
            let mut client_info = vec![0x40, 0x00, 0x00, 0x00];
            client_info.extend_from_slice(b"client-info-payload-data-1234567890");
            let plain_ci = make_send_data_request(1003, &client_info);
            let enc_ci = client.encrypt_frame(&plain_ci).unwrap();
            let dec_ci = server.decryptor.decrypt_client_frame_for_test(&enc_ci).unwrap();
            assert_eq!(dec_ci, plain_ci, "ClientInfo roundtrip failed for {method:?}");

            // 2. Server encrypted LicensePdu with LICENSE_ENCRYPT_CS + LICENSE_ENCRYPT_SC
            let mut server_lic = vec![0x80, 0x00, 0x00, 0x00];
            server_lic.extend_from_slice(b"license-error-valid-client");
            let plain_slic = make_send_data_indication(1003, &server_lic);
            let enc_slic = server
                .encryptor
                .encrypt_server_frame_for_test(
                    &plain_slic,
                    BasicSecurityHeaderFlags::LICENSE_PKT
                        | BasicSecurityHeaderFlags::LICENSE_ENCRYPT_CS
                        | BasicSecurityHeaderFlags::LICENSE_ENCRYPT_SC,
                    0x0000,
                )
                .unwrap();
            let dec_slic = client.decrypt_frame(&enc_slic).unwrap();
            assert_eq!(dec_slic, plain_slic, "Server License roundtrip failed for {method:?}");

            // 3. Server ShareControl PDU with non-zero flagsHi (0x0302, like Windows 2003 R2!)
            let demand_active_payload = b"\x20\x00\x11\x00\xea\x03\x01\x00\x01\x00demand-active-body";
            let plain_da = make_send_data_indication(1003, demand_active_payload);
            let enc_da = server
                .encryptor
                .encrypt_server_frame_for_test(&plain_da, BasicSecurityHeaderFlags::empty(), 0x0302)
                .unwrap();
            let dec_da = client.decrypt_frame(&enc_da).unwrap();
            assert_eq!(dec_da, plain_da, "DemandActive roundtrip failed for {method:?}");

            // 4. Concatenated multi-TPKT outbound frames (ConnectionFinalization style)
            let pdu1 = make_send_data_request(1003, b"\x16\x00\x17\x00\xf0\x03sync-pdu");
            let pdu2 = make_send_data_request(1003, b"\x18\x00\x17\x00\xf0\x03control-pdu");
            let combined = [pdu1.as_slice(), pdu2.as_slice()].concat();
            let enc_combined = client.encrypt_frames(&combined).unwrap();
            let len1 = next_frame_len(&enc_combined).unwrap();
            let dec1 = server.decryptor.decrypt_client_frame_for_test(&enc_combined[..len1]).unwrap();
            let dec2 = server.decryptor.decrypt_client_frame_for_test(&enc_combined[len1..]).unwrap();
            assert_eq!(dec1, pdu1);
            assert_eq!(dec2, pdu2);

            // 5. Fast-Path Input (both inline numEvents < 16 and extra byte >= 16)
            let fp_in_small = vec![0x04, 0x07, 0x01, 0x02, 0x03, 0x04, 0x05]; // 1 event
            let enc_fp_in = client.encrypt_frame(&fp_in_small).unwrap();
            assert_ne!(enc_fp_in[0] & 0x80, 0);
            let dec_fp_in = server.decryptor.decrypt_client_frame_for_test(&enc_fp_in).unwrap();
            assert_eq!(dec_fp_in, fp_in_small, "FastPath input roundtrip failed for {method:?}");

            let mut fp_in_many = vec![0x00, 0x09, 0x10, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF]; // 16 events
            fp_in_many[1] = u8::try_from(fp_in_many.len()).unwrap();
            let enc_fp_many = client.encrypt_frame(&fp_in_many).unwrap();
            // Verify wire layout per [MS-RDPBCGR] 2.2.8.1.2:
            // [fpInputHeader(1)][PER len(1)][fipsInfo(4 if FIPS)][dataSignature(8)][encrypted(numEvents(1) || events(6))]
            assert_eq!(enc_fp_many[0] & 0x3C, 0, "inline numEvents must be 0");
            assert_ne!(enc_fp_many[0] & 0x80, 0, "FASTPATH_INPUT_ENCRYPTED must be set");
            let expected_wire_len = if method == EncryptionMethod::FIPS {
                // 1 + 1 + 4 (fips) + 8 (mac) + 8 (ceil((1+6)/8)*8 padded 3DES block) = 22
                22
            } else {
                // 1 + 1 + 8 (mac) + 7 (1-byte numEvents + 6-byte events) = 17
                17
            };
            assert_eq!(
                enc_fp_many.len(),
                expected_wire_len,
                "FastPath extended numEvents wire layout mismatch for {method:?}"
            );
            let dec_fp_many = server.decryptor.decrypt_client_frame_for_test(&enc_fp_many).unwrap();
            assert_eq!(dec_fp_many, fp_in_many);

            // 6. Fast-Path Output (server -> client)
            let fp_body = b"\x01\x02\x03\x04\x05\x06\x07\x08\x09\x0a\x0b";
            let fp_hdr = FastPathHeader::new(EncryptionFlags::empty(), fp_body.len());
            let mut plain_fp_out = encode_vec(&fp_hdr).unwrap();
            plain_fp_out.extend_from_slice(fp_body);
            let enc_fp_out = server
                .encryptor
                .encrypt_server_frame_for_test(&plain_fp_out, BasicSecurityHeaderFlags::empty(), 0)
                .unwrap();
            let dec_fp_out = client.decrypt_frame(&enc_fp_out).unwrap();
            assert_eq!(dec_fp_out, plain_fp_out, "FastPath output roundtrip failed for {method:?}");
        }
    }

    #[test]
    fn static_virtual_channel_lengths_64_128_2048_not_mistaken_for_security_headers() {
        // Static virtual channels (e.g. cliprdr / rdpdr on channel 1004) begin with a
        // 4-byte little-endian ChannelPduHeader.length. Lengths 64 (0x00000040),
        // 128 (0x00000080), and 2048 (0x00000800) numerically match INFO_PKT,
        // LICENSE_PKT, and TRANSPORT_RSP with flagsHi=0, so they MUST NOT be stripped
        // or exempted from encryption.
        let (mut client, mut server) = StandardRdpSecurity::new_pair_for_test(
            EncryptionMethod::BIT_128,
            EncryptionLevel::ClientCompatible,
            [0x77u8; 32],
            [0x88u8; 32],
            1003,
            Some(1009),
        );

        let svc_channel_id = 1004;
        for data_len in [64u32, 128u32, 2048u32] {
            let mut svc_pdu = Vec::with_capacity(8 + usize::try_from(data_len).unwrap());
            svc_pdu.extend_from_slice(&data_len.to_le_bytes()); // ChannelPduHeader.length
            svc_pdu.extend_from_slice(&0x0000_0003u32.to_le_bytes()); // CHANNEL_FLAG_FIRST | CHANNEL_FLAG_LAST
            svc_pdu.resize(8 + usize::try_from(data_len).unwrap(), 0x5A);

            let plain = make_send_data_request(svc_channel_id, &svc_pdu);
            let enc = client.encrypt_frame(&plain).unwrap();
            assert_ne!(enc, plain, "SVC packet with length {data_len} must be encrypted");

            let x224 = decode::<X224<McsMessage<'_>>>(&enc).unwrap().0;
            let McsMessage::SendDataRequest(req) = x224 else {
                panic!("expected SendDataRequest");
            };
            let wire_flags = BasicSecurityHeaderFlags::from_bits_truncate(u16::from_le_bytes([
                req.user_data[0],
                req.user_data[1],
            ]));
            assert_eq!(
                wire_flags,
                BasicSecurityHeaderFlags::ENCRYPT,
                "SVC packet with length {data_len} must only set SEC_ENCRYPT, got {wire_flags:?}"
            );

            let dec = server.decryptor.decrypt_client_frame_for_test(&enc).unwrap();
            assert_eq!(dec, plain, "SVC packet with length {data_len} must round-trip intact");
        }
    }

    #[test]
    fn fast_path_extended_num_events_is_signed_and_encrypted_after_mac() {
        // Independently verify [MS-RDPBCGR] 2.2.8.1.2 wire bytes:
        // [fpInputHeader][len][8-byte dataSignature over (numEvents || events)][RC4(numEvents || events)]
        let (mut client, mut server) = StandardRdpSecurity::new_pair_for_test(
            EncryptionMethod::BIT_128,
            EncryptionLevel::ClientCompatible,
            [0x91u8; 32],
            [0xA2u8; 32],
            1003,
            None,
        );

        let events = [0x20u8, 0x1E, 0x20, 0x1F, 0x20, 0x20];
        let mut plain_fp = vec![0x00, 0x00, 0x10]; // action=0, inline numEvents=0, extended numEvents=16
        plain_fp.extend_from_slice(&events);
        plain_fp[1] = u8::try_from(plain_fp.len()).unwrap();

        let enc_fp = client.encrypt_frame(&plain_fp).unwrap();
        // Header is 2 bytes: fpInputHeader + 1-byte PER length.
        assert_eq!(enc_fp[0], 0x80); // FASTPATH_INPUT_ENCRYPTED | numEvents=0 | action=0
        assert_eq!(usize::from(enc_fp[1]), enc_fp.len());
        // Bytes [2..10] are dataSignature; bytes [10..17] are encrypted (0x10 || events).
        let raw_payload = &enc_fp[2..];
        assert_eq!(raw_payload.len(), MAC_SIGNATURE_LEN + 1 + events.len());
        let decrypted_direct = decrypt_payload(&mut server.decryptor.cipher, raw_payload, false).unwrap();
        assert_eq!(decrypted_direct[0], 0x10, "first decrypted byte must be extended numEvents");
        assert_eq!(&decrypted_direct[1..], &events);
    }

    #[test]
    fn encryption_level_low_only_encrypts_client_to_server() {
        let (mut client, mut server) = StandardRdpSecurity::new_pair_for_test(
            EncryptionMethod::BIT_40,
            EncryptionLevel::Low,
            [0x33u8; 32],
            [0x44u8; 32],
            1003,
            None,
        );

        let plain_c2s = make_send_data_request(1003, b"client-secret-data");
        let enc_c2s = client.encrypt_frame(&plain_c2s).unwrap();
        assert_ne!(enc_c2s, plain_c2s);
        let dec_c2s = server.decryptor.decrypt_client_frame_for_test(&enc_c2s).unwrap();
        assert_eq!(dec_c2s, plain_c2s);

        let plain_s2c = make_send_data_indication(1003, b"plaintext-server-data");
        let dec_s2c = client.decrypt_frame(&plain_s2c).unwrap();
        assert_eq!(dec_s2c, plain_s2c);
    }

    #[test]
    fn rc4_key_update_at_4096_packets_and_salted_mac_stay_in_sync() {
        let (mut client, mut server) = StandardRdpSecurity::new_pair_for_test(
            EncryptionMethod::BIT_128,
            EncryptionLevel::ClientCompatible,
            [0x55u8; 32],
            [0x66u8; 32],
            1003,
            None,
        );
        server.encryptor.set_use_salted_checksum(true);
        client.encryptor.set_use_salted_checksum(true);

        // Drive 4105 packets across the 4096-packet key-update boundary in both directions.
        for i in 0..4105u32 {
            let payload = format!("packet-{i:05}");
            let plain_s2c = make_send_data_indication(1003, payload.as_bytes());
            let enc_s2c = server
                .encryptor
                .encrypt_server_frame_for_test(&plain_s2c, BasicSecurityHeaderFlags::empty(), 0x0302)
                .unwrap();
            let dec_s2c = client.decrypt_frame(&enc_s2c).unwrap();
            assert_eq!(dec_s2c, plain_s2c, "S->C mismatch at packet {i}");

            let plain_c2s = make_send_data_request(1003, payload.as_bytes());
            let enc_c2s = client.encrypt_frame(&plain_c2s).unwrap();
            let dec_c2s = server.decryptor.decrypt_client_frame_for_test(&enc_c2s).unwrap();
            assert_eq!(dec_c2s, plain_c2s, "C->S mismatch at packet {i}");
        }
    }
}
