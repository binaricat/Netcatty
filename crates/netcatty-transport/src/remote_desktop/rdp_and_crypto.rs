use super::*;

pub(super) fn valid_rfb_size(width: u32,height: u32) -> bool {
    width > 0 && height > 0 && width <= u32::from(u16::MAX) && height <= u32::from(u16::MAX) && u64::from(width)*u64::from(height) <= 64*1024*1024
}

pub(super) async fn read_rfb_string(stream: &mut (impl tokio::io::AsyncRead + Unpin)) -> Result<String, TransportError> {
    let mut len_buf = [0u8; 4];
    stream.read_exact(&mut len_buf).await?;
    let len = u32::from_be_bytes(len_buf).min(4096) as usize;
    let mut buf = vec![0u8; len];
    stream.read_exact(&mut buf).await?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

pub(super) fn encode_fb_update_request(incremental: bool, x: u16, y: u16, w: u16, h: u16) -> Vec<u8> {
    let mut req = vec![3u8, if incremental { 1 } else { 0 }];
    req.extend_from_slice(&x.to_be_bytes());
    req.extend_from_slice(&y.to_be_bytes());
    req.extend_from_slice(&w.to_be_bytes());
    req.extend_from_slice(&h.to_be_bytes());
    req
}

pub(super) fn blit_rgba(fb: &mut [u8], fb_w: u32, fb_h: u32, rx: u32, ry: u32, rw: u32, rh: u32, src: &[u8]) {
    let row_bytes = (rw as usize) * 4;
    for y in 0..rh {
        let dy = ry + y;
        if dy >= fb_h {
            break;
        }
        let max_w = rw.min(fb_w.saturating_sub(rx)) as usize;
        let dst_off = ((dy as usize) * (fb_w as usize) + (rx as usize)) * 4;
        let src_off = (y as usize) * row_bytes;
        let copy_len = max_w * 4;
        if dst_off + copy_len <= fb.len() && src_off + copy_len <= src.len() {
            fb[dst_off..dst_off + copy_len].copy_from_slice(&src[src_off..src_off + copy_len]);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn copy_rgba_rect(
    fb: &mut [u8],
    fb_w: u32,
    fb_h: u32,
    sx: u32,
    sy: u32,
    dx: u32,
    dy: u32,
    rw: u32,
    rh: u32,
) -> Vec<u8> {
    let mut tmp = vec![0u8; (rw as usize) * (rh as usize) * 4];
    for y in 0..rh {
        if sy + y >= fb_h {
            break;
        }
        let max_w = rw.min(fb_w.saturating_sub(sx)) as usize;
        let src_off = (((sy + y) as usize) * (fb_w as usize) + (sx as usize)) * 4;
        let tmp_off = (y as usize) * (rw as usize) * 4;
        let copy_len = max_w * 4;
        if src_off + copy_len <= fb.len() && tmp_off + copy_len <= tmp.len() {
            tmp[tmp_off..tmp_off + copy_len].copy_from_slice(&fb[src_off..src_off + copy_len]);
        }
    }
    blit_rgba(fb, fb_w, fb_h, dx, dy, rw, rh, &tmp);
    tmp
}

pub(super) fn char_to_x11_keysym(c: char) -> u32 {
    match c {
        '\n' | '\r' => 0xFF0D,
        '\t' => 0xFF09,
        '\x08' => 0xFF08,
        '\x1b' => 0xFF1B,
        c if (c as u32) <= 0x00FF => c as u32,
        c => 0x0100_0000 | (c as u32),
    }
}

// ---------------------------------------------------------------------------
// Standard RFB VncAuth DES Challenge Encryption (Pure Rust)
// ---------------------------------------------------------------------------

/// Encrypt a 16-byte RFB VncAuth challenge using DES-ECB with bit-reversed key bytes
/// (per RFC 6143 Section 7.2.2).
pub fn vnc_des_encrypt_challenge(password: &[u8], challenge: &[u8; 16]) -> [u8; 16] {
    let mut key = [0u8; 8];
    for (i, slot) in key.iter_mut().enumerate() {
        let b = password.get(i).copied().unwrap_or(0);
        *slot = b.reverse_bits();
    }
    let subkeys = des_key_schedule(&key);
    let mut out = [0u8; 16];
    let b0 = des_encrypt_block(challenge[0..8].try_into().unwrap(), &subkeys);
    let b1 = des_encrypt_block(challenge[8..16].try_into().unwrap(), &subkeys);
    out[0..8].copy_from_slice(&b0);
    out[8..16].copy_from_slice(&b1);
    out
}

pub(super) const DES_PC1: [u8; 56] = [
    57, 49, 41, 33, 25, 17, 9, 1, 58, 50, 42, 34, 26, 18, 10, 2, 59, 51, 43, 35, 27, 19, 11, 3,
    60, 52, 44, 36, 63, 55, 47, 39, 31, 23, 15, 7, 62, 54, 46, 38, 30, 22, 14, 6, 61, 53, 45, 37,
    29, 21, 13, 5, 28, 20, 12, 4,
];
pub(super) const DES_PC2: [u8; 48] = [
    14, 17, 11, 24, 1, 5, 3, 28, 15, 6, 21, 10, 23, 19, 12, 4, 26, 8, 16, 7, 27, 20, 13, 2, 41,
    52, 31, 37, 47, 55, 30, 40, 51, 45, 33, 48, 44, 49, 39, 56, 34, 53, 46, 42, 50, 36, 29, 32,
];
pub(super) const DES_SHIFTS: [u8; 16] = [1, 1, 2, 2, 2, 2, 2, 2, 1, 2, 2, 2, 2, 2, 2, 1];
pub(super) const DES_IP: [u8; 64] = [
    58, 50, 42, 34, 26, 18, 10, 2, 60, 52, 44, 36, 28, 20, 12, 4, 62, 54, 46, 38, 30, 22, 14, 6,
    64, 56, 48, 40, 32, 24, 16, 8, 57, 49, 41, 33, 25, 17, 9, 1, 59, 51, 43, 35, 27, 19, 11, 3,
    61, 53, 45, 37, 29, 21, 13, 5, 63, 55, 47, 39, 31, 23, 15, 7,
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
pub(super) const DES_S: [[[u8; 16]; 4]; 8] = [
    [
        [14, 4, 13, 1, 2, 15, 11, 8, 3, 10, 6, 12, 5, 9, 0, 7],
        [0, 15, 7, 4, 14, 2, 13, 1, 10, 6, 12, 11, 9, 5, 3, 8],
        [4, 1, 14, 8, 13, 6, 2, 11, 15, 12, 9, 7, 3, 10, 5, 0],
        [15, 12, 8, 2, 4, 9, 1, 7, 5, 11, 3, 14, 10, 0, 6, 13],
    ],
    [
        [15, 1, 8, 14, 6, 11, 3, 4, 9, 7, 2, 13, 12, 0, 5, 10],
        [3, 13, 4, 7, 15, 2, 8, 14, 12, 0, 1, 10, 6, 9, 11, 5],
        [0, 14, 7, 11, 10, 4, 13, 1, 5, 8, 12, 6, 9, 3, 2, 15],
        [13, 8, 10, 1, 3, 15, 4, 2, 11, 6, 7, 12, 0, 5, 14, 9],
    ],
    [
        [10, 0, 9, 14, 6, 3, 15, 5, 1, 13, 12, 7, 11, 4, 2, 8],
        [13, 7, 0, 9, 3, 4, 6, 10, 2, 8, 5, 14, 12, 11, 15, 1],
        [13, 6, 4, 9, 8, 15, 3, 0, 11, 1, 2, 12, 5, 10, 14, 7],
        [1, 10, 13, 0, 6, 9, 8, 7, 4, 15, 14, 3, 11, 5, 2, 12],
    ],
    [
        [7, 13, 14, 3, 0, 6, 9, 10, 1, 2, 8, 5, 11, 12, 4, 15],
        [13, 8, 11, 5, 6, 15, 0, 3, 4, 7, 2, 12, 1, 10, 14, 9],
        [10, 6, 9, 0, 12, 11, 7, 13, 15, 1, 3, 14, 5, 2, 8, 4],
        [3, 15, 0, 6, 10, 1, 13, 8, 9, 4, 5, 11, 12, 7, 2, 14],
    ],
    [
        [2, 12, 4, 1, 7, 10, 11, 6, 8, 5, 3, 15, 13, 0, 14, 9],
        [14, 11, 2, 12, 4, 7, 13, 1, 5, 0, 15, 10, 3, 9, 8, 6],
        [4, 2, 1, 11, 10, 13, 7, 8, 15, 9, 12, 5, 6, 3, 0, 14],
        [11, 8, 12, 7, 1, 14, 2, 13, 6, 15, 0, 9, 10, 4, 5, 3],
    ],
    [
        [12, 1, 10, 15, 9, 2, 6, 8, 0, 13, 3, 4, 14, 7, 5, 11],
        [10, 15, 4, 2, 7, 12, 9, 5, 6, 1, 13, 14, 0, 11, 3, 8],
        [9, 14, 15, 5, 2, 8, 12, 3, 7, 0, 4, 10, 1, 13, 11, 6],
        [4, 3, 2, 12, 9, 5, 15, 10, 11, 14, 1, 7, 6, 0, 8, 13],
    ],
    [
        [4, 11, 2, 14, 15, 0, 8, 13, 3, 12, 9, 7, 5, 10, 6, 1],
        [13, 0, 11, 7, 4, 9, 1, 10, 14, 3, 5, 12, 2, 15, 8, 6],
        [1, 4, 11, 13, 12, 3, 7, 14, 10, 15, 6, 8, 0, 5, 9, 2],
        [6, 11, 13, 8, 1, 4, 10, 7, 9, 5, 0, 15, 14, 2, 3, 12],
    ],
    [
        [13, 2, 8, 4, 6, 15, 11, 1, 10, 9, 3, 14, 5, 0, 12, 7],
        [1, 15, 13, 8, 10, 3, 7, 4, 12, 5, 6, 11, 0, 14, 9, 2],
        [7, 11, 4, 1, 9, 12, 14, 2, 0, 6, 10, 13, 15, 3, 5, 8],
        [2, 1, 14, 7, 4, 10, 8, 13, 15, 12, 9, 0, 3, 5, 6, 11],
    ],
];

pub(super) fn permute(input: u64, in_bits: usize, table: &[u8]) -> u64 {
    let mut out = 0u64;
    for &pos in table {
        let bit = (input >> (in_bits - pos as usize)) & 1;
        out = (out << 1) | bit;
    }
    out
}

pub(super) fn des_key_schedule(key: &[u8; 8]) -> [u64; 16] {
    let k64 = u64::from_be_bytes(*key);
    let k56 = permute(k64, 64, &DES_PC1);
    let mut c = (k56 >> 28) & 0x0FFF_FFFF;
    let mut d = k56 & 0x0FFF_FFFF;
    let mut subkeys = [0u64; 16];
    for (i, &shift) in DES_SHIFTS.iter().enumerate() {
        c = ((c << shift) | (c >> (28 - shift))) & 0x0FFF_FFFF;
        d = ((d << shift) | (d >> (28 - shift))) & 0x0FFF_FFFF;
        subkeys[i] = permute((c << 28) | d, 56, &DES_PC2);
    }
    subkeys
}

pub(super) fn des_encrypt_block(block: [u8; 8], subkeys: &[u64; 16]) -> [u8; 8] {
    let b64 = u64::from_be_bytes(block);
    let ip = permute(b64, 64, &DES_IP);
    let mut l = (ip >> 32) as u32;
    let mut r = ip as u32;
    for &sk in subkeys {
        let exp = permute(u64::from(r), 32, &DES_E) ^ sk;
        let mut s_out = 0u32;
        for (i, sbox) in DES_S.iter().enumerate() {
            let chunk = ((exp >> (42 - i * 6)) & 0x3F) as usize;
            let row = ((chunk & 0x20) >> 4) | (chunk & 0x01);
            let col = (chunk >> 1) & 0x0F;
            s_out = (s_out << 4) | u32::from(sbox[row][col]);
        }
        let f = permute(u64::from(s_out), 32, &DES_P) as u32;
        let next_r = l ^ f;
        l = r;
        r = next_r;
    }
    let pre = (u64::from(r) << 32) | u64::from(l);
    permute(pre, 64, &DES_FP).to_be_bytes()
}

// ===========================================================================
// 2. RDP Client: NLA / TLS or explicit Standard RDP, Cert Callback,
//    Late FontMap Tolerance, and Recovering CLIPRDR State Machine (#15 #13)
// ===========================================================================

pub const RDP_PROTO_STANDARD: u32 = 0x0000_0000;
pub const RDP_PROTO_TLS: u32 = 0x0000_0001;
pub const RDP_PROTO_HYBRID_NLA: u32 = 0x0000_0002;

/// Ordered security negotiation fallback planner (#15 #4482, #4604).
pub fn rdp_security_fallback_order(mode: RdpSecurityMode) -> Vec<u32> {
    match mode {
        RdpSecurityMode::Auto => vec![
            RDP_PROTO_HYBRID_NLA | RDP_PROTO_TLS,
            RDP_PROTO_TLS,
            RDP_PROTO_STANDARD,
        ],
        RdpSecurityMode::Nla => vec![RDP_PROTO_HYBRID_NLA],
        RdpSecurityMode::Tls => vec![RDP_PROTO_TLS],
        RdpSecurityMode::StandardRdp => vec![RDP_PROTO_STANDARD],
    }
}

pub(super) fn rdp_connection_modes(
    mode: RdpSecurityMode,
    windows_tls: bool,
) -> Result<Vec<u32>, TransportError> {
    if !windows_tls {
        return Ok(rdp_security_fallback_order(mode));
    }
    if !cfg!(windows) {
        return Err(TransportError::Protocol("Windows TLS is unavailable".into()));
    }
    // Only advertise CredSSP. IronRDP adds HYBRID_EX. No TLS-only or Standard retry.
    match mode {
        RdpSecurityMode::Auto | RdpSecurityMode::Nla => Ok(vec![RDP_PROTO_HYBRID_NLA]),
        _ => Err(TransportError::Protocol("Windows TLS requires NLA".into())),
    }
}

pub(super) fn check_windows_tls_selection(enabled: bool, selected: u32) -> Result<(), TransportError> {
    const HYBRID_EX: u32 = 8;
    if enabled && !matches!(selected, RDP_PROTO_HYBRID_NLA | HYBRID_EX) {
        return Err(TransportError::Protocol("Windows TLS requires NLA".into()));
    }
    Ok(())
}

pub(super) const WINDOWS_TLS_RETRY_STAGE: &str = "Retrying NLA with Windows TLS";

// Older NLA servers can reject a ClientHello without a common suite with
// a fatal alert or a TCP reset. Never classify certificate errors by text.
pub(super) fn retry_windows_tls(selected: u32, err: &std::io::Error, saw_cert: bool) -> bool {
    cfg!(windows)
        && !saw_cert
        && check_windows_tls_selection(true, selected).is_ok()
        && (err.kind() == std::io::ErrorKind::ConnectionReset
            || matches!(
                err.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>()),
                Some(rustls::Error::AlertReceived(rustls::AlertDescription::HandshakeFailure))
            ))
}

/// Build an X.224 Connection Request TPKT PDU carrying an `RDP_NEG_REQ`.
pub fn build_x224_connection_request(requested_protocols: u32, cookie_user: &str) -> Vec<u8> {
    let cookie = if cookie_user.is_empty() {
        String::new()
    } else {
        let short: String = cookie_user.chars().take(9).collect();
        format!("Cookie: mstshash={short}\r\n")
    };
    let neg_req: [u8; 8] = [
        0x01, // TYPE_RDP_NEG_REQ
        0x00, // flags
        0x08, 0x00, // length = 8
        (requested_protocols & 0xff) as u8,
        ((requested_protocols >> 8) & 0xff) as u8,
        ((requested_protocols >> 16) & 0xff) as u8,
        ((requested_protocols >> 24) & 0xff) as u8,
    ];
    let cotp_len = 6 + cookie.len() + neg_req.len();
    let total_len = 4 + 1 + cotp_len;

    let mut pdu = Vec::with_capacity(total_len);
    // TPKT header
    pdu.push(0x03);
    pdu.push(0x00);
    pdu.extend_from_slice(&(total_len as u16).to_be_bytes());
    // COTP CR
    pdu.push(cotp_len as u8);
    pdu.push(0xE0); // CR-TPDU
    pdu.extend_from_slice(&[0x00, 0x00, 0x00, 0x00, 0x00]);
    pdu.extend_from_slice(cookie.as_bytes());
    pdu.extend_from_slice(&neg_req);
    pdu
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum X224NegotiationOutcome {
    SelectedProtocol(u32),
    FailureCode(u32),
    StandardRdpImplicit,
}

/// Parse an X.224 Connection Confirm PDU (`RDP_NEG_RSP` / `RDP_NEG_FAILURE`).
pub fn parse_x224_connection_confirm(pkt: &[u8]) -> Result<X224NegotiationOutcome, TransportError> {
    if pkt.len() < 11 || pkt[0] != 0x03 || pkt[5] != 0xD0 {
        return Err(TransportError::Protocol(
            "invalid X.224 Connection Confirm PDU".into(),
        ));
    }
    if pkt.len() >= 19 {
        let neg_type = pkt[11];
        let val = u32::from_le_bytes([pkt[15], pkt[16], pkt[17], pkt[18]]);
        return match neg_type {
            0x02 => Ok(X224NegotiationOutcome::SelectedProtocol(val)),
            0x03 => Ok(X224NegotiationOutcome::FailureCode(val)),
            _ => Ok(X224NegotiationOutcome::StandardRdpImplicit),
        };
    }
    Ok(X224NegotiationOutcome::StandardRdpImplicit)
}

/// Tracks post-activation RDP PDUs so late `FontMap` PDUs (type `0x28`) sent by legacy
/// Windows/xrdp servers after connection activation are tolerated instead of failing (#15 #4604).
#[derive(Debug, Default)]
pub struct RdpActivationState {
    pub activated: bool,
    pub font_map_received: bool,
}

impl RdpActivationState {
    pub fn on_pdu_type2(&mut self, pdu_type2: u8) -> Result<(), TransportError> {
        match pdu_type2 {
            0x1F | 0x14 => Ok(()), // Synchronize / Control
            0x28 => {
                // PDUTYPE2_FONTMAP: tolerate both during and AFTER activation!
                self.font_map_received = true;
                self.activated = true;
                Ok(())
            }
            0x02 | 0x29 => Ok(()), // Update / Pointer
            _ => Ok(()),
        }
    }
}

#[path = "rdp_clipboard.rs"]
pub mod rdp_clipboard;
pub use rdp_clipboard::{
    fingerprint_rdp_clipboard_png, next_rdp_clipboard_guard_state, select_rdp_clipboard_data,
    should_push_local_clipboard_to_rdp, RdpClipboardGuardState, SelectedRdpClipboardData,
};

/// CLIPRDR clipboard virtual-channel state machine (#15 #4571, #4572, `10e2-044..046`):
/// - Resets cleanly on transfer error so future clipboard offers are never wedged.
/// - Retains staged local clipboard files until transfer finishes or ownership changes.
/// - Tracks `(last_text, last_png_fingerprint)` echo guard and `view_only` / staged-file gating.
#[derive(Debug, Default)]
pub struct CliprdrStateMachine {
    pub owner_is_local: bool,
    pub active_offer_id: Option<u64>,
    pub staged_files: Vec<String>,
    pub last_text: Option<String>,
    pub guard: RdpClipboardGuardState,
    pub transfer_in_flight: bool,
}

impl CliprdrStateMachine {
    pub fn offer_local_files(&mut self, offer_id: u64, files: Vec<String>) {
        self.owner_is_local = true;
        self.active_offer_id = Some(offer_id);
        self.staged_files = files;
        self.transfer_in_flight = false;
    }

    pub fn begin_file_contents_transfer(&mut self) {
        self.transfer_in_flight = true;
    }

    pub fn complete_file_contents_transfer(&mut self) {
        self.transfer_in_flight = false;
    }

    /// Regression guard #15 (#4571): reset offer error state without wedging future sync.
    pub fn on_transfer_error(&mut self) {
        self.transfer_in_flight = false;
        self.active_offer_id = None;
    }

    /// Regression guard #15 (#4572): staged local files remain retained while local owns clipboard.
    pub fn on_remote_clipboard_owner(&mut self, remote_text: Option<String>) {
        self.on_remote_clipboard_owner_snapshot(remote_text, None);
    }

    /// Record remote clipboard ownership including optional PNG image bytes for echo suppression (`10e2-044`).
    pub fn on_remote_clipboard_owner_snapshot(
        &mut self,
        remote_text: Option<String>,
        remote_png: Option<&[u8]>,
    ) {
        self.owner_is_local = false;
        self.active_offer_id = None;
        self.transfer_in_flight = false;
        self.staged_files.clear();
        self.guard = next_rdp_clipboard_guard_state(remote_text.as_deref(), remote_png);
        self.last_text = remote_text;
    }

    /// Check whether a local clipboard push is permitted given `clipboard_sync_enabled`,
    /// `view_only`, `force`, and currently staged local files (`10e2-045`).
    pub fn should_push_local_clipboard(
        &self,
        clipboard_sync_enabled: bool,
        view_only: bool,
        force: bool,
    ) -> bool {
        should_push_local_clipboard_to_rdp(
            clipboard_sync_enabled,
            view_only,
            force,
            self.staged_files.len(),
        )
    }

    /// Gate and select local clipboard data for push, updating the echo guard when accepted
    /// (`10e2-044`, `10e2-045`, `10e2-046`).
    pub fn prepare_local_clipboard_push<'a>(
        &mut self,
        text: Option<&str>,
        png_bytes: Option<&'a [u8]>,
        clipboard_sync_enabled: bool,
        view_only: bool,
        force: bool,
    ) -> Option<SelectedRdpClipboardData<'a>> {
        if !self.should_push_local_clipboard(clipboard_sync_enabled, view_only, force) {
            return None;
        }
        let selected = select_rdp_clipboard_data(text, png_bytes, &self.guard, force);
        if selected.is_empty() {
            return None;
        }
        self.guard = RdpClipboardGuardState {
            last_text: selected.text.clone().unwrap_or_default(),
            last_png_fingerprint: selected.png_fingerprint.clone(),
        };
        self.last_text = selected.text.clone();
        self.owner_is_local = true;
        Some(selected)
    }
}

/// Custom `rustls` server certificate verifier capturing SHA-256 fingerprint for interactive
/// `RemoteDesktopEvent::CertificatePrompt` approval (supporting self-signed/non-standard
/// key-usage RDP certificates per #15 #4482).
#[derive(Debug)]
pub(super) struct RdpFingerprintVerifier {
    pub(super) captured_sha256: Arc<Mutex<Option<(String, String)>>>,
}

impl ServerCertVerifier for RdpFingerprintVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let digest = Sha256::digest(end_entity.as_ref());
        let fp = format!(
            "SHA256:{}",
            digest
                .iter()
                .map(|b| format!("{b:02X}"))
                .collect::<Vec<_>>()
                .join(":")
        );
        *self.captured_sha256.lock() = Some((server_name.to_str().into_owned(), fp));
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(&self,message:&[u8],cert:&CertificateDer<'_>,dss:&DigitallySignedStruct)->Result<HandshakeSignatureValid,rustls::Error>{
        rustls::crypto::verify_tls12_signature(message,cert,dss,&rustls::crypto::aws_lc_rs::default_provider().signature_verification_algorithms)
    }

    fn verify_tls13_signature(&self,message:&[u8],cert:&CertificateDer<'_>,dss:&DigitallySignedStruct)->Result<HandshakeSignatureValid,rustls::Error>{
        rustls::crypto::verify_tls13_signature(message,cert,dss,&rustls::crypto::aws_lc_rs::default_provider().signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![
            SignatureScheme::RSA_PKCS1_SHA256,
            SignatureScheme::RSA_PKCS1_SHA384,
            SignatureScheme::RSA_PKCS1_SHA512,
            SignatureScheme::ECDSA_NISTP256_SHA256,
            SignatureScheme::ECDSA_NISTP384_SHA384,
            SignatureScheme::RSA_PSS_SHA256,
            SignatureScheme::RSA_PSS_SHA384,
            SignatureScheme::RSA_PSS_SHA512,
            SignatureScheme::ED25519,
        ]
    }
}


pub(super) enum RdpCmd {
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    Drive(u32, Option<String>),
    Pointer { x: u16, y: u16, buttons: u8, wheel: i16 },
    Key { scancode: u32, pressed: bool, unicode: Option<char> },
    Synchronize(ironrdp_pdu::input::fast_path::SynchronizeFlags),
    Text {
        events: Vec<ironrdp_pdu::input::fast_path::FastPathInputEvent>,
        written: tokio::sync::oneshot::Sender<()>,
    },
    Clipboard(String),
    StageClipboardFiles(Vec<String>, tokio::sync::oneshot::Sender<()>),
    ClipboardRange {
        generation: u64, index: usize, offset: u64, length: u32,
        respond: tokio::sync::oneshot::Sender<Vec<u8>>,
    },
    Layout(Vec<crate::types::DesktopMonitor>),
}

/// Real RDP session client with NLA, TLS or explicit Standard RDP, TLS cert prompt
/// verification, late FontMap tolerance, and CLIPRDR clipboard recovery.
pub struct RdpSession {
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    pub(super) drive_control: Option<DriveControl>,
    pub(super) events_rx: async_channel::Receiver<RemoteDesktopEvent>,
    pub(super) closing: CancellationToken,
    pub(super) finished: CancellationToken,
    pub(super) cmd_tx: mpsc::Sender<RdpCmd>,
    pub(super) negotiated: Arc<Mutex<(u32, Option<&'static str>)>>,
    pub(super) cliprdr: Arc<Mutex<CliprdrStateMachine>>,
    pub(super) cancel: CancellationToken,
}

impl RdpSession {
    pub async fn connect(config: RdpConfig) -> Result<Self, TransportError> {
        let (events_tx, events_rx) = async_channel::bounded(64);
        Self::connect_with_events(config, events_tx, events_rx).await
    }

    /// Connect with caller-owned event channels so interactive `CertificatePrompt`
    /// events can be answered live by the UI during TLS handshake.
    pub async fn connect_with_events(
        config: RdpConfig,
        events_tx: async_channel::Sender<RemoteDesktopEvent>,
        events_rx: async_channel::Receiver<RemoteDesktopEvent>,
    ) -> Result<Self, TransportError> {
        let prompts = events_tx.clone();
        let interactive = events_tx.receiver_count() > 1;
        native_rdp::connect(config,events_tx,events_rx,prompts,interactive,DesktopRoute::Direct).await
    }

    pub async fn connect_with_handshake_events(config:RdpConfig, prompts:async_channel::Sender<RemoteDesktopEvent>) -> Result<Self,TransportError> {
        Self::connect_over(config,prompts,DesktopRoute::Direct).await
    }

    pub async fn connect_over(config:RdpConfig, prompts:async_channel::Sender<RemoteDesktopEvent>, route: DesktopRoute) -> Result<Self,TransportError> {
        let (events,receiver) = async_channel::bounded(64);
        native_rdp::connect(config,events,receiver,prompts,true,route).await
    }

    pub fn negotiated_protocol(&self) -> u32 {
        self.negotiated.lock().0
    }

    pub fn cliprdr_state(&self) -> Arc<Mutex<CliprdrStateMachine>> {
        Arc::clone(&self.cliprdr)
    }

    pub async fn stage_clipboard_files(&self, paths: Vec<String>) -> Result<(), TransportError> {
        let (respond, wait) = tokio::sync::oneshot::channel();
        tokio::time::timeout(Duration::from_secs(15), async {
            self.cmd_tx.send(RdpCmd::StageClipboardFiles(paths, respond)).await
                .map_err(|_| TransportError::Io("RDP session closed".into()))?;
            wait.await.map_err(|_| TransportError::Io("Cannot offer clipboard files".into()))
        }).await.map_err(|_| TransportError::Timeout("RDP clipboard offer".into()))?
    }
}

#[async_trait]
impl RemoteDesktopSession for RdpSession {
    fn supports_dynamic_resize(&self) -> bool { true }

    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    fn drive_control(&self) -> Option<DriveControl> { self.drive_control.clone() }
    fn security_label(&self) -> Option<&'static str> { self.negotiated.lock().1 }
    fn events(&self) -> async_channel::Receiver<RemoteDesktopEvent> {
        self.events_rx.clone()
    }

    async fn send_pointer(
        &self,
        x: u16,
        y: u16,
        buttons: u8,
        wheel_delta: i16,
    ) -> Result<(), TransportError> {
        self.cmd_tx
            .send(RdpCmd::Pointer {
                x,
                y,
                buttons,
                wheel: wheel_delta,
            })
            .await
            .map_err(|_| TransportError::Io("RDP session closed".into()))
    }

    async fn send_key(
        &self,
        scancode: u32,
        pressed: bool,
        unicode: Option<char>,
    ) -> Result<(), TransportError> {
        self.cmd_tx
            .send(RdpCmd::Key {
                scancode,
                pressed,
                unicode,
            })
            .await
            .map_err(|_| TransportError::Io("RDP session closed".into()))
    }

    async fn synchronize_lock_keys(&self, caps: bool, num: bool, scroll: bool) -> Result<(), TransportError> {
        use ironrdp_pdu::input::fast_path::SynchronizeFlags;
        let mut flags = SynchronizeFlags::empty();
        flags.set(SynchronizeFlags::CAPS_LOCK, caps);
        flags.set(SynchronizeFlags::NUM_LOCK, num);
        flags.set(SynchronizeFlags::SCROLL_LOCK, scroll);
        self.cmd_tx.send(RdpCmd::Synchronize(flags)).await
            .map_err(|_| TransportError::Io("RDP session closed".into()))
    }

    async fn send_text(
        &self,
        text: &str,
        check: &(dyn Fn() -> Result<(), TransportError> + Sync),
    ) -> Result<(), TransportError> {
        native_rdp::send_text(&self.cmd_tx, text, check).await
    }

    async fn send_clipboard(&self, text: String) -> Result<(), TransportError> {
        self.cmd_tx
            .send(RdpCmd::Clipboard(text))
            .await
            .map_err(|_| TransportError::Io("RDP session closed".into()))
    }

    async fn clipboard_file_range(
        &self, generation: u64, index: usize, offset: u64, length: u32,
    ) -> Result<Vec<u8>, TransportError> {
        let (respond, wait) = tokio::sync::oneshot::channel();
        tokio::time::timeout(Duration::from_secs(30), async {
            self.cmd_tx.send(RdpCmd::ClipboardRange { generation, index, offset, length, respond }).await
                .map_err(|_| TransportError::Io("RDP session closed".into()))?;
            wait.await.map_err(|_| TransportError::Io("Clipboard offer expired or unavailable".into()))
        }).await.map_err(|_| TransportError::Timeout("RDP clipboard range".into()))?
    }

    async fn stage_clipboard_files(&self, paths: Vec<String>) -> Result<(), TransportError> {
        Self::stage_clipboard_files(self, paths).await
    }

    async fn request_resize(&self, width: u32, height: u32) -> Result<(), TransportError> {
        self.request_monitor_layout(vec![crate::types::DesktopMonitor {
            left:0,top:0,width,height,is_primary:true,scale_factor:100,
        }]).await
    }

    async fn request_monitor_layout(&self, monitors:Vec<crate::types::DesktopMonitor>)->Result<(),TransportError>{
        self.cmd_tx
            .send(RdpCmd::Layout(monitors))
            .await
            .map_err(|_| TransportError::Io("RDP session closed".into()))
    }

    async fn close(&self) -> Result<(), TransportError> {
        self.closing.cancel();
        self.finished.cancelled().await;
        Ok(())
    }
}

impl Drop for RdpSession {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

pub use netcatty_rdp_core::{ScalingMode, map_viewport_to_framebuffer};
