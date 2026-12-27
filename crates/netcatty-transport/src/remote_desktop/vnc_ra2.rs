//! RealVNC / TigerVNC RSA-AES (`RA2` = 5, `RA2ne` = 6, `RA2-256` = 129, `RA2ne-256` = 130)
//! authentication and AES-EAX authenticated stream transport (`11d3-033`).
//!
//! Wire-compatible with Electron `rfb2/src/security/rsa-aes.ts`:
//! 1. Server sends its RSA public key (`u32 bits || modulus || exponent`).
//! 2. Client generates an ephemeral RSA-2048 keypair (`aws-lc-rs`), sends its public key
//!    and `client_random` encrypted under the server's public key with EME-PKCS1-v1_5.
//! 3. Server sends `server_random` encrypted under the client's public key with EME-PKCS1-v1_5.
//! 4. Session keys are derived via SHA-1 (128-bit) or SHA-256 (256-bit) and AES-EAX framing
//!    (`[u16 BE len][ciphertext][16-byte tag]` with little-endian 128-bit counter nonces) begins.
//! 5. Both peers verify key-exchange transcript hashes over the encrypted stream.
//! 6. Server sends credential subtype (`1` = user+pass, `2` = pass only); client replies.
//! 7. For `RA2ne` / `RA2ne-256`, encryption is turned off before `SecurityResult`; for
//!    `RA2` / `RA2-256`, the `Ra2Stream` remains active for the entire RFB session.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use aes::cipher::{generic_array::GenericArray, BlockEncrypt, KeyInit};
use aes::{Aes128, Aes256};
use aws_lc_rs::constant_time::verify_slices_are_equal;
use aws_lc_rs::encoding::{AsDer, PublicKeyX509Der};
use aws_lc_rs::rsa::{KeySize, Pkcs1PrivateDecryptingKey, PrivateDecryptingKey, PublicKey};
use num_bigint::BigUint;
use sha1::Sha1;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use zeroize::Zeroizing;

use super::{
    read_rfb_security_result, SEC_RA2, SEC_RA2_256, SEC_RA2_NE, SEC_RA2_NE_256,
};
use crate::remote_desktop::DesktopIo;
use crate::types::{TransportError, VncConfig};

const CLIENT_KEY_BITS: u32 = 2048;
const CLIENT_KEY_BYTES: usize = (CLIENT_KEY_BITS as usize) / 8;
const MIN_SERVER_KEY_BITS: u32 = 1024;
const MAX_SERVER_KEY_BITS: u32 = 8192;
const BLOCK_LEN: usize = 16;
const MAX_FRAME_PLAINTEXT: usize = 0xffff;

enum AesBlockCipher {
    Aes128(Aes128),
    Aes256(Aes256),
}

impl AesBlockCipher {
    fn new(key: &[u8]) -> Result<Self, TransportError> {
        match key.len() {
            16 => Aes128::new_from_slice(key)
                .map(Self::Aes128)
                .map_err(|e| TransportError::Protocol(format!("RA2 AES-128 key init failed: {e}"))),
            32 => Aes256::new_from_slice(key)
                .map(Self::Aes256)
                .map_err(|e| TransportError::Protocol(format!("RA2 AES-256 key init failed: {e}"))),
            other => Err(TransportError::Protocol(format!(
                "RA2 invalid AES key length: {other}"
            ))),
        }
    }

    fn encrypt_block(&self, block: &mut [u8; BLOCK_LEN]) {
        let ga = GenericArray::from_mut_slice(block);
        match self {
            Self::Aes128(c) => c.encrypt_block(ga),
            Self::Aes256(c) => c.encrypt_block(ga),
        }
    }
}

fn shift_left_gf128(b: &[u8; BLOCK_LEN]) -> [u8; BLOCK_LEN] {
    let mut out = [0u8; BLOCK_LEN];
    for i in 0..BLOCK_LEN {
        let next = if i + 1 < BLOCK_LEN { b[i + 1] >> 7 } else { 0 };
        out[i] = (b[i] << 1) | next;
    }
    if b[0] & 0x80 != 0 {
        out[BLOCK_LEN - 1] ^= 0x87;
    }
    out
}

fn xor_block(dst: &mut [u8; BLOCK_LEN], src: &[u8; BLOCK_LEN]) {
    for (d, s) in dst.iter_mut().zip(src.iter()) {
        *d ^= *s;
    }
}

/// Bellare-Rogaway-Wagner AES-EAX (128-bit or 256-bit key, 16-byte tag) over OMAC1 + CTR.
pub(crate) struct EaxCipher {
    aes: AesBlockCipher,
    k1: [u8; BLOCK_LEN],
    k2: [u8; BLOCK_LEN],
}

impl EaxCipher {
    pub(crate) fn new(key: &[u8]) -> Result<Self, TransportError> {
        let aes = AesBlockCipher::new(key)?;
        let mut l = [0u8; BLOCK_LEN];
        aes.encrypt_block(&mut l);
        let k1 = shift_left_gf128(&l);
        let k2 = shift_left_gf128(&k1);
        Ok(Self { aes, k1, k2 })
    }

    /// OMAC^t(data): CMAC over `[0u8; 15] || [t] || data`.
    fn omac(&self, t: u8, data: &[u8]) -> [u8; BLOCK_LEN] {
        let mut t_block = [0u8; BLOCK_LEN];
        t_block[BLOCK_LEN - 1] = t;

        if data.is_empty() {
            xor_block(&mut t_block, &self.k1);
            self.aes.encrypt_block(&mut t_block);
            return t_block;
        }

        let mut mac = t_block;
        self.aes.encrypt_block(&mut mac);

        let full_blocks = data.len() / BLOCK_LEN;
        let rem = data.len() % BLOCK_LEN;

        if rem == 0 {
            for chunk in data[..data.len() - BLOCK_LEN].chunks_exact(BLOCK_LEN) {
                let block: &[u8; BLOCK_LEN] = chunk.try_into().unwrap();
                xor_block(&mut mac, block);
                self.aes.encrypt_block(&mut mac);
            }
            let last: &[u8; BLOCK_LEN] = data[data.len() - BLOCK_LEN..].try_into().unwrap();
            xor_block(&mut mac, last);
            xor_block(&mut mac, &self.k1);
            self.aes.encrypt_block(&mut mac);
        } else {
            let prefix_len = full_blocks * BLOCK_LEN;
            for chunk in data[..prefix_len].chunks_exact(BLOCK_LEN) {
                let block: &[u8; BLOCK_LEN] = chunk.try_into().unwrap();
                xor_block(&mut mac, block);
                self.aes.encrypt_block(&mut mac);
            }
            let mut last = [0u8; BLOCK_LEN];
            last[..rem].copy_from_slice(&data[prefix_len..]);
            last[rem] = 0x80;
            xor_block(&mut mac, &last);
            xor_block(&mut mac, &self.k2);
            self.aes.encrypt_block(&mut mac);
        }
        mac
    }

    /// AES-CTR with big-endian 128-bit counter increment (matching OpenSSL / NIST SP 800-38A).
    fn ctr(&self, iv: &[u8; BLOCK_LEN], input: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(input.len());
        let mut counter = u128::from_be_bytes(*iv);
        for chunk in input.chunks(BLOCK_LEN) {
            let mut ks = counter.to_be_bytes();
            self.aes.encrypt_block(&mut ks);
            for (b, k) in chunk.iter().zip(ks.iter()) {
                out.push(b ^ k);
            }
            counter = counter.wrapping_add(1);
        }
        out
    }

    pub(crate) fn encrypt(
        &self,
        nonce: &[u8; BLOCK_LEN],
        header: &[u8],
        plain: &[u8],
    ) -> (Vec<u8>, [u8; BLOCK_LEN]) {
        let n = self.omac(0, nonce);
        let h = self.omac(1, header);
        let ciphertext = self.ctr(&n, plain);
        let mut tag = self.omac(2, &ciphertext);
        xor_block(&mut tag, &n);
        xor_block(&mut tag, &h);
        (ciphertext, tag)
    }

    pub(crate) fn decrypt(
        &self,
        nonce: &[u8; BLOCK_LEN],
        header: &[u8],
        ciphertext: &[u8],
        tag: &[u8; BLOCK_LEN],
    ) -> Option<Vec<u8>> {
        let n = self.omac(0, nonce);
        let h = self.omac(1, header);
        let mut expected = self.omac(2, ciphertext);
        xor_block(&mut expected, &n);
        xor_block(&mut expected, &h);
        if verify_slices_are_equal(&expected, tag).is_err() {
            return None;
        }
        Some(self.ctr(&n, ciphertext))
    }
}

/// Framed AES-EAX cipher state for the RA2 message layer.
pub(crate) struct RsaAesCipher {
    out_eax: EaxCipher,
    in_eax: EaxCipher,
    out_counter: u128,
    in_counter: u128,
}

impl RsaAesCipher {
    pub(crate) fn new(out_key: &[u8], in_key: &[u8]) -> Result<Self, TransportError> {
        Ok(Self {
            out_eax: EaxCipher::new(out_key)?,
            in_eax: EaxCipher::new(in_key)?,
            out_counter: 0,
            in_counter: 0,
        })
    }

    pub(crate) fn encrypt_frame(&mut self, plain: &[u8]) -> Vec<u8> {
        assert!(plain.len() <= MAX_FRAME_PLAINTEXT);
        let header = (plain.len() as u16).to_be_bytes();
        let nonce = self.out_counter.to_le_bytes();
        self.out_counter = self.out_counter.wrapping_add(1);
        let (ct, tag) = self.out_eax.encrypt(&nonce, &header, plain);
        let mut out = Vec::with_capacity(2 + ct.len() + BLOCK_LEN);
        out.extend_from_slice(&header);
        out.extend_from_slice(&ct);
        out.extend_from_slice(&tag);
        out
    }

    pub(crate) fn decrypt_frame(
        &mut self,
        header: [u8; 2],
        ciphertext: &[u8],
        tag: &[u8; BLOCK_LEN],
    ) -> Result<Vec<u8>, io::Error> {
        let nonce = self.in_counter.to_le_bytes();
        self.in_counter = self.in_counter.wrapping_add(1);
        self.in_eax.decrypt(&nonce, &header, ciphertext, tag).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "RSA-AES: a message failed authentication (bad MAC)",
            )
        })
    }
}

enum ReadFrameState {
    Header { buf: [u8; 2], filled: usize },
    Body { header: [u8; 2], buf: Vec<u8>, filled: usize },
}

/// `AsyncRead + AsyncWrite` wrapper applying RA2 AES-EAX message framing over a `DesktopIo`.
pub(crate) struct Ra2Stream {
    inner: Box<dyn DesktopIo>,
    cipher: RsaAesCipher,
    read_plain: Vec<u8>,
    read_offset: usize,
    read_state: ReadFrameState,
    write_buf: Vec<u8>,
    write_offset: usize,
}

impl Ra2Stream {
    pub(crate) fn new(
        inner: Box<dyn DesktopIo>,
        out_key: &[u8],
        in_key: &[u8],
    ) -> Result<Self, TransportError> {
        Ok(Self {
            inner,
            cipher: RsaAesCipher::new(out_key, in_key)?,
            read_plain: Vec::new(),
            read_offset: 0,
            read_state: ReadFrameState::Header {
                buf: [0u8; 2],
                filled: 0,
            },
            write_buf: Vec::new(),
            write_offset: 0,
        })
    }

    /// Unwrap the underlying transport for `RA2ne` / `RA2ne-256`, rejecting unexpected buffered data.
    pub(crate) fn into_inner_checked(self) -> Result<Box<dyn DesktopIo>, TransportError> {
        let pending_read = self.read_offset < self.read_plain.len()
            || !matches!(self.read_state, ReadFrameState::Header { filled: 0, .. });
        let pending_write = self.write_offset < self.write_buf.len();
        if pending_read || pending_write {
            return Err(TransportError::Protocol(
                "RSA-AES: unexpected encrypted data remaining before disabling cipher".into(),
            ));
        }
        Ok(self.inner)
    }

    fn poll_flush_write_buf(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        while self.write_offset < self.write_buf.len() {
            match Pin::new(&mut *self.inner)
                .poll_write(cx, &self.write_buf[self.write_offset..])
            {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
                Poll::Ready(Ok(0)) => {
                    return Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "RA2 underlying stream closed during write",
                    )));
                }
                Poll::Ready(Ok(n)) => {
                    self.write_offset += n;
                }
            }
        }
        self.write_buf.clear();
        self.write_offset = 0;
        Poll::Ready(Ok(()))
    }
}

impl AsyncRead for Ra2Stream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        loop {
            if this.read_offset < this.read_plain.len() {
                let avail = &this.read_plain[this.read_offset..];
                let take = avail.len().min(buf.remaining());
                buf.put_slice(&avail[..take]);
                this.read_offset += take;
                if this.read_offset == this.read_plain.len() {
                    this.read_plain.clear();
                    this.read_offset = 0;
                }
                return Poll::Ready(Ok(()));
            }

            match &mut this.read_state {
                ReadFrameState::Header {
                    buf: hdr_buf,
                    filled,
                } => {
                    while *filled < 2 {
                        let mut rb = ReadBuf::new(&mut hdr_buf[*filled..]);
                        match Pin::new(&mut *this.inner).poll_read(cx, &mut rb) {
                            Poll::Pending => return Poll::Pending,
                            Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
                            Poll::Ready(Ok(())) => {
                                let n = rb.filled().len();
                                if n == 0 {
                                    if *filled == 0 {
                                        return Poll::Ready(Ok(()));
                                    }
                                    return Poll::Ready(Err(io::Error::new(
                                        io::ErrorKind::UnexpectedEof,
                                        "RA2 truncated frame header",
                                    )));
                                }
                                *filled += n;
                            }
                        }
                    }
                    let header = *hdr_buf;
                    let ct_len = u16::from_be_bytes(header) as usize;
                    this.read_state = ReadFrameState::Body {
                        header,
                        buf: vec![0u8; ct_len + BLOCK_LEN],
                        filled: 0,
                    };
                }
                ReadFrameState::Body {
                    header,
                    buf: body_buf,
                    filled,
                } => {
                    let target = body_buf.len();
                    while *filled < target {
                        let mut rb = ReadBuf::new(&mut body_buf[*filled..]);
                        match Pin::new(&mut *this.inner).poll_read(cx, &mut rb) {
                            Poll::Pending => return Poll::Pending,
                            Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
                            Poll::Ready(Ok(())) => {
                                let n = rb.filled().len();
                                if n == 0 {
                                    return Poll::Ready(Err(io::Error::new(
                                        io::ErrorKind::UnexpectedEof,
                                        "RA2 truncated frame payload",
                                    )));
                                }
                                *filled += n;
                            }
                        }
                    }
                    let hdr = *header;
                    let ct_len = target - BLOCK_LEN;
                    let tag: [u8; BLOCK_LEN] = body_buf[ct_len..].try_into().unwrap();
                    let plain = this.cipher.decrypt_frame(hdr, &body_buf[..ct_len], &tag)?;
                    this.read_state = ReadFrameState::Header {
                        buf: [0u8; 2],
                        filled: 0,
                    };
                    this.read_plain = plain;
                    this.read_offset = 0;
                }
            }
        }
    }
}

impl AsyncWrite for Ra2Stream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        if let Poll::Pending = this.poll_flush_write_buf(cx)? {
            return Poll::Pending;
        }
        if buf.is_empty() {
            return Poll::Ready(Ok(0));
        }
        let take = buf.len().min(MAX_FRAME_PLAINTEXT);
        this.write_buf = this.cipher.encrypt_frame(&buf[..take]);
        this.write_offset = 0;
        match this.poll_flush_write_buf(cx) {
            Poll::Ready(Err(e)) => Poll::Ready(Err(e)),
            Poll::Ready(Ok(())) | Poll::Pending => Poll::Ready(Ok(take)),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if let Poll::Pending = this.poll_flush_write_buf(cx)? {
            return Poll::Pending;
        }
        Pin::new(&mut *this.inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if let Poll::Pending = this.poll_flush_write_buf(cx)? {
            return Poll::Pending;
        }
        Pin::new(&mut *this.inner).poll_shutdown(cx)
    }
}

fn fill_csprng(out: &mut [u8]) -> Result<(), TransportError> {
    aws_lc_rs::rand::fill(out)
        .map_err(|_| TransportError::Protocol("CSPRNG failure during RA2 handshake".into()))
}

fn strip_leading_zeros(b: &[u8]) -> &[u8] {
    let mut i = 0;
    while i + 1 < b.len() && b[i] == 0 {
        i += 1;
    }
    &b[i..]
}

fn left_pad_be(raw: &[u8], len: usize) -> Vec<u8> {
    if raw.len() >= len {
        return raw[raw.len() - len..].to_vec();
    }
    let mut out = vec![0u8; len];
    out[len - raw.len()..].copy_from_slice(raw);
    out
}

/// Encode an RSA public key in RealVNC RA2 wire format:
/// `u32 BE bits || modulus[ceil(bits/8)] || exponent[ceil(bits/8)]`.
pub(crate) fn encode_ra2_public_key(n: &[u8], e: &[u8], bits: u32) -> Result<Vec<u8>, TransportError> {
    let size = (bits as usize).div_ceil(8);
    let nn = strip_leading_zeros(n);
    let ee = strip_leading_zeros(e);
    if nn.len() > size || ee.len() > size {
        return Err(TransportError::Protocol(
            "RA2 RSA key component exceeds declared bit length".into(),
        ));
    }
    let mut out = vec![0u8; 4 + 2 * size];
    out[..4].copy_from_slice(&bits.to_be_bytes());
    out[4 + size - nn.len()..4 + size].copy_from_slice(nn);
    out[4 + 2 * size - ee.len()..4 + 2 * size].copy_from_slice(ee);
    Ok(out)
}

/// Parse DER `RSAPublicKey ::= SEQUENCE { modulus INTEGER, publicExponent INTEGER }`.
pub(crate) fn parse_pkcs1_rsa_public_key_der(der: &[u8]) -> Result<(Vec<u8>, Vec<u8>), TransportError> {
    fn read_tlv<'a>(input: &'a [u8], expected_tag: u8) -> Result<(&'a [u8], &'a [u8]), TransportError> {
        let (&tag, rest) = input
            .split_first()
            .ok_or_else(|| TransportError::Protocol("RA2 truncated DER TLV".into()))?;
        if tag != expected_tag {
            return Err(TransportError::Protocol(format!(
                "RA2 unexpected DER tag 0x{tag:02x} (expected 0x{expected_tag:02x})"
            )));
        }
        let (&first_len, mut rest) = rest
            .split_first()
            .ok_or_else(|| TransportError::Protocol("RA2 truncated DER length".into()))?;
        let len = if first_len & 0x80 == 0 {
            first_len as usize
        } else {
            let count = (first_len & 0x7f) as usize;
            if count == 0 || count > 4 || rest.len() < count {
                return Err(TransportError::Protocol("RA2 invalid DER length".into()));
            }
            let mut l = 0usize;
            for &b in &rest[..count] {
                l = (l << 8) | (b as usize);
            }
            rest = &rest[count..];
            l
        };
        if rest.len() < len {
            return Err(TransportError::Protocol("RA2 truncated DER payload".into()));
        }
        Ok((&rest[..len], &rest[len..]))
    }

    let (seq, trailing) = read_tlv(der, 0x30)?;
    if !trailing.is_empty() {
        return Err(TransportError::Protocol("RA2 trailing bytes in RSAPublicKey DER".into()));
    }
    let (n_raw, rest) = read_tlv(seq, 0x02)?;
    let (e_raw, rest2) = read_tlv(rest, 0x02)?;
    if !rest2.is_empty() {
        return Err(TransportError::Protocol("RA2 extra fields in RSAPublicKey DER".into()));
    }
    Ok((
        strip_leading_zeros(n_raw).to_vec(),
        strip_leading_zeros(e_raw).to_vec(),
    ))
}

/// Encrypt `plaintext` under RSA `(n_be, e_be)` using EME-PKCS1-v1_5 padding (`RFC 8017 §7.2.1`).
pub(crate) fn rsa_pkcs1_v15_encrypt(
    n_be: &[u8],
    e_be: &[u8],
    key_bytes: usize,
    plaintext: &[u8],
) -> Result<Vec<u8>, TransportError> {
    if key_bytes < plaintext.len() + 11 {
        return Err(TransportError::Protocol(
            "RA2 RSA modulus too small for PKCS#1 v1.5 payload".into(),
        ));
    }
    let n = BigUint::from_bytes_be(n_be);
    let e = BigUint::from_bytes_be(e_be);
    if n <= BigUint::from(1u8) || e <= BigUint::from(1u8) {
        return Err(TransportError::Protocol("RA2 invalid server RSA key".into()));
    }
    let ps_len = key_bytes - plaintext.len() - 3;
    let mut em = Zeroizing::new(vec![0u8; key_bytes]);
    em[0] = 0x00;
    em[1] = 0x02;
    let mut ps_written = 0usize;
    let mut rand_chunk = [0u8; 64];
    while ps_written < ps_len {
        fill_csprng(&mut rand_chunk)?;
        for &b in &rand_chunk {
            if b != 0 {
                em[2 + ps_written] = b;
                ps_written += 1;
                if ps_written == ps_len {
                    break;
                }
            }
        }
    }
    em[2 + ps_len] = 0x00;
    em[3 + ps_len..].copy_from_slice(plaintext);

    let m = BigUint::from_bytes_be(&em);
    if m >= n {
        return Err(TransportError::Protocol(
            "RA2 padded message representative exceeds modulus".into(),
        ));
    }
    let c = m.modpow(&e, &n);
    Ok(left_pad_be(&c.to_bytes_be(), key_bytes))
}

fn ra2_hash(wide: bool, parts: &[&[u8]]) -> Vec<u8> {
    if wide {
        let mut h = Sha256::new();
        for p in parts {
            h.update(p);
        }
        h.finalize().to_vec()
    } else {
        let mut h = Sha1::new();
        for p in parts {
            h.update(p);
        }
        h.finalize().to_vec()
    }
}

pub(crate) const fn ra2_security_label(sec_type: u8) -> &'static str {
    match sec_type {
        SEC_RA2 => "RA2",
        SEC_RA2_NE => "RA2ne",
        SEC_RA2_256 => "RA2-256",
        SEC_RA2_NE_256 => "RA2ne-256",
        _ => "RA2",
    }
}

/// Complete RealVNC / TigerVNC RSA-AES (`5`, `6`, `129`, `130`) authentication and
/// return the post-auth stream (encrypted `Ra2Stream` for `RA2`/`RA2-256`, plaintext
/// for `RA2ne`/`RA2ne-256`) plus the negotiated security label.
pub(crate) async fn authenticate_ra2(
    mut stream: Box<dyn DesktopIo>,
    sec_type: u8,
    config: &VncConfig,
    negotiated_minor: u32,
    io_timeout: Duration,
) -> Result<(Box<dyn DesktopIo>, &'static str), TransportError> {
    let wide = matches!(sec_type, SEC_RA2_256 | SEC_RA2_NE_256);
    let random_size: usize = if wide { 32 } else { 16 };
    let hash_len: usize = if wide { 32 } else { 20 };

    // 1. Read server public key: u32 bits || n[server_size] || e[server_size]
    let mut bits_buf = [0u8; 4];
    tokio::time::timeout(io_timeout, stream.read_exact(&mut bits_buf))
        .await
        .map_err(|_| TransportError::Timeout("RA2 server key header timed out".into()))??;
    let server_bits = u32::from_be_bytes(bits_buf);
    if !(MIN_SERVER_KEY_BITS..=MAX_SERVER_KEY_BITS).contains(&server_bits) {
        return Err(TransportError::Unsupported(format!(
            "RSA-AES: server {server_bits}-bit key is outside {MIN_SERVER_KEY_BITS}..={MAX_SERVER_KEY_BITS} bits"
        )));
    }
    let server_size = (server_bits as usize).div_ceil(8);
    let mut server_key_data = vec![0u8; 2 * server_size];
    tokio::time::timeout(io_timeout, stream.read_exact(&mut server_key_data))
        .await
        .map_err(|_| TransportError::Timeout("RA2 server public key timed out".into()))??;

    let mut server_key_wire = Vec::with_capacity(4 + server_key_data.len());
    server_key_wire.extend_from_slice(&bits_buf);
    server_key_wire.extend_from_slice(&server_key_data);

    let server_n = &server_key_data[..server_size];
    let server_e = &server_key_data[server_size..];

    // 2. Generate ephemeral client RSA-2048 keypair and send public key + encrypted client_random
    let client_priv = PrivateDecryptingKey::generate(KeySize::Rsa2048)
        .map_err(|_| TransportError::Protocol("RA2 failed to generate RSA-2048 keypair".into()))?;
    let client_pub_spki = AsDer::<PublicKeyX509Der>::as_der(&client_priv.public_key())
        .map_err(|_| TransportError::Protocol("RA2 failed to export client public key".into()))?;
    let client_pub = PublicKey::from_der(client_pub_spki.as_ref())
        .map_err(|_| TransportError::Protocol("RA2 failed to parse client public key".into()))?;
    let (client_n, client_e) = parse_pkcs1_rsa_public_key_der(client_pub.as_ref())?;
    let client_key_wire = encode_ra2_public_key(&client_n, &client_e, CLIENT_KEY_BITS)?;

    let mut client_random = Zeroizing::new(vec![0u8; random_size]);
    fill_csprng(&mut client_random)?;
    let encrypted_client_random =
        rsa_pkcs1_v15_encrypt(server_n, server_e, server_size, &client_random)?;

    let mut outbound = Vec::with_capacity(client_key_wire.len() + 2 + encrypted_client_random.len());
    outbound.extend_from_slice(&client_key_wire);
    outbound.extend_from_slice(&(encrypted_client_random.len() as u16).to_be_bytes());
    outbound.extend_from_slice(&encrypted_client_random);

    tokio::time::timeout(io_timeout, async {
        stream.write_all(&outbound).await?;
        stream.flush().await
    })
    .await
    .map_err(|_| TransportError::Timeout("RA2 client key exchange write timed out".into()))??;

    // 3. Read and decrypt server_random under our ephemeral RSA-2048 private key
    let mut len_buf = [0u8; 2];
    tokio::time::timeout(io_timeout, stream.read_exact(&mut len_buf))
        .await
        .map_err(|_| TransportError::Timeout("RA2 server random length timed out".into()))??;
    let enc_len = u16::from_be_bytes(len_buf) as usize;
    if enc_len != CLIENT_KEY_BYTES {
        return Err(TransportError::Protocol(format!(
            "RSA-AES: unexpected {enc_len}-byte encrypted server random (expected {CLIENT_KEY_BYTES})"
        )));
    }
    let mut enc_server_random = vec![0u8; enc_len];
    tokio::time::timeout(io_timeout, stream.read_exact(&mut enc_server_random))
        .await
        .map_err(|_| TransportError::Timeout("RA2 server random read timed out".into()))??;

    let pkcs1_dec = Pkcs1PrivateDecryptingKey::new(client_priv)
        .map_err(|_| TransportError::Protocol("RA2 PKCS#1 decryptor init failed".into()))?;
    let mut dec_buf = Zeroizing::new(vec![0u8; pkcs1_dec.min_output_size()]);
    let server_random = pkcs1_dec
        .decrypt(&enc_server_random, &mut dec_buf)
        .map_err(|_| {
            TransportError::Protocol("RSA-AES: bad padding in the server random".into())
        })?;
    if server_random.len() != random_size {
        return Err(TransportError::Protocol(format!(
            "RSA-AES: unexpected {}-byte server random (expected {random_size})",
            server_random.len()
        )));
    }

    // 4. Derive AES-EAX session keys and wrap stream in Ra2Stream
    let client_key = Zeroizing::new(
        ra2_hash(wide, &[server_random, &client_random])[..random_size].to_vec(),
    );
    let server_key = Zeroizing::new(
        ra2_hash(wide, &[&client_random, server_random])[..random_size].to_vec(),
    );
    let mut ra2_stream = Ra2Stream::new(stream, &client_key, &server_key)?;

    // 5. Key-exchange transcript confirmation over AES-EAX
    let client_hash = ra2_hash(wide, &[&client_key_wire, &server_key_wire]);
    tokio::time::timeout(io_timeout, async {
        ra2_stream.write_all(&client_hash).await?;
        ra2_stream.flush().await
    })
    .await
    .map_err(|_| TransportError::Timeout("RA2 client hash write timed out".into()))??;

    let mut server_hash = vec![0u8; hash_len];
    tokio::time::timeout(io_timeout, ra2_stream.read_exact(&mut server_hash))
        .await
        .map_err(|_| TransportError::Timeout("RA2 server hash read timed out".into()))??;
    let expected_hash = ra2_hash(wide, &[&server_key_wire, &client_key_wire]);
    if verify_slices_are_equal(&server_hash, &expected_hash).is_err() {
        return Err(TransportError::Protocol(
            "RSA-AES: the server hash does not match its key".into(),
        ));
    }

    // 6. Credentials subtype and submission
    let mut subtype_buf = [0u8; 1];
    tokio::time::timeout(io_timeout, ra2_stream.read_exact(&mut subtype_buf))
        .await
        .map_err(|_| TransportError::Timeout("RA2 credentials subtype timed out".into()))??;
    let subtype = subtype_buf[0];
    if subtype != 1 && subtype != 2 {
        return Err(TransportError::Protocol(format!(
            "RSA-AES: unknown credentials subtype {subtype}"
        )));
    }

    let raw_user = if subtype == 1 {
        config.username.as_deref().unwrap_or("")
    } else {
        ""
    };
    let raw_pass = config.password.as_deref().unwrap_or("");
    if (subtype == 1 && config.username.is_none() && config.password.is_none())
        || (subtype == 2 && config.password.is_none())
    {
        return Err(TransportError::DesktopAuth(if subtype == 1 {
            "VNC RA2 requires username and password".into()
        } else {
            "VNC RA2 requires a password".into()
        }));
    }

    let user_bytes = &raw_user.as_bytes()[..raw_user.len().min(255)];
    let pass_bytes = &raw_pass.as_bytes()[..raw_pass.len().min(255)];
    let mut cred_pkt = Zeroizing::new(Vec::with_capacity(2 + user_bytes.len() + pass_bytes.len()));
    cred_pkt.push(user_bytes.len() as u8);
    cred_pkt.extend_from_slice(user_bytes);
    cred_pkt.push(pass_bytes.len() as u8);
    cred_pkt.extend_from_slice(pass_bytes);

    tokio::time::timeout(io_timeout, async {
        ra2_stream.write_all(&cred_pkt).await?;
        ra2_stream.flush().await
    })
    .await
    .map_err(|_| TransportError::Timeout("RA2 credentials write timed out".into()))??;

    // 7. Keep AES-EAX for RA2/RA2-256, drop back to plaintext for RA2ne/RA2ne-256
    let mut final_stream: Box<dyn DesktopIo> = if matches!(sec_type, SEC_RA2_NE | SEC_RA2_NE_256) {
        ra2_stream.into_inner_checked()?
    } else {
        Box::new(ra2_stream)
    };

    // 8. RFB SecurityResult (encrypted for RA2/RA2-256, plaintext for RA2ne/RA2ne-256)
    read_rfb_security_result(&mut final_stream, negotiated_minor, io_timeout).await?;
    Ok((final_stream, ra2_security_label(sec_type)))
}

#[cfg(test)]
#[path = "vnc_ra2_tests.rs"]
mod tests;
