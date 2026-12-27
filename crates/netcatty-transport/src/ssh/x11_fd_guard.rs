//! X11 forwarding FD-passing guard (`electron/bridges/x11FdGuard.cjs`).
//!
//! `SCM_RIGHTS` file descriptors cannot travel over an SSH byte stream.
//! Intercepting `QueryExtension` (opcode 98) requests and rewriting matching
//! server replies (`present = 0`) hides `DRI3` and `MIT-SHM` so remote GUI
//! applications fall back to a supported rendering path instead of hanging
//! or crashing.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use parking_lot::Mutex;

/// Extensions hidden by default because they rely on Unix-domain FD passing.
pub const DEFAULT_HIDDEN_EXTENSIONS: &[&str] = &["DRI3", "MIT-SHM"];

fn read_u16(buf: &[u8], offset: usize, little_endian: bool) -> u16 {
    let bytes = [buf[offset], buf[offset + 1]];
    if little_endian {
        u16::from_le_bytes(bytes)
    } else {
        u16::from_be_bytes(bytes)
    }
}

fn read_u32(buf: &[u8], offset: usize, little_endian: bool) -> u32 {
    let bytes = [
        buf[offset],
        buf[offset + 1],
        buf[offset + 2],
        buf[offset + 3],
    ];
    if little_endian {
        u32::from_le_bytes(bytes)
    } else {
        u32::from_be_bytes(bytes)
    }
}

fn pad4(len: usize) -> usize {
    (len + 3) & !3
}

/// Retain only the header bytes we need; large request/reply bodies stream through.
fn collect_header(header: &mut Vec<u8>, target_len: usize, chunk: &[u8], offset: usize) -> usize {
    let need = target_len.saturating_sub(header.len());
    let count = need.min(chunk.len().saturating_sub(offset));
    if count > 0 {
        header.extend_from_slice(&chunk[offset..offset + count]);
    }
    offset + count
}

struct SharedState {
    enabled: bool,
    hidden: HashSet<String>,
    max_name_length: usize,
    little_endian: bool,
    pending: HashMap<u16, String>,
    warned: bool,
}

/// Tracks client -> X11 server requests to record `QueryExtension` sequence numbers
/// for hidden extensions. Never mutates the client -> server byte stream.
pub struct X11RequestTracker {
    shared: Arc<Mutex<SharedState>>,
    setup: bool,
    header: Vec<u8>,
    remaining: usize,
    sequence: u16,
}

impl X11RequestTracker {
    /// Observe a chunk of bytes sent from the remote X11 client to the local X11 server.
    pub fn observe(&mut self, chunk: &[u8]) {
        let mut shared = self.shared.lock();
        let mut offset = 0usize;
        while offset < chunk.len() && shared.enabled {
            if self.remaining > 0 {
                let count = self.remaining.min(chunk.len() - offset);
                offset += count;
                self.remaining -= count;
                continue;
            }

            if self.setup {
                offset = collect_header(&mut self.header, 1, chunk, offset);
                if self.header.is_empty() {
                    break;
                }
                if self.header[0] != 0x6c && self.header[0] != 0x42 {
                    shared.enabled = false;
                    break;
                }
                shared.little_endian = self.header[0] == 0x6c;
                offset = collect_header(&mut self.header, 12, chunk, offset);
                if self.header.len() < 12 {
                    break;
                }
                let proto_len = read_u16(&self.header, 6, shared.little_endian) as usize;
                let data_len = read_u16(&self.header, 8, shared.little_endian) as usize;
                self.remaining = pad4(proto_len) + pad4(data_len);
                self.header.clear();
                self.setup = false;
                continue;
            }

            offset = collect_header(&mut self.header, 4, chunk, offset);
            if self.header.len() < 4 {
                break;
            }
            let mut words = read_u16(&self.header, 2, shared.little_endian) as usize;
            let header_len = if words == 0 { 8 } else { 4 };
            if header_len == 8 {
                offset = collect_header(&mut self.header, 8, chunk, offset);
                if self.header.len() < 8 {
                    break;
                }
                words = read_u32(&self.header, 4, shared.little_endian) as usize;
            }
            let total = words.saturating_mul(4);
            if total < header_len {
                shared.enabled = false;
                break;
            }

            let mut hidden_name: Option<String> = None;
            let name_offset = header_len + 4;
            if self.header[0] == 98 && total >= name_offset {
                // Opcode 98 = QueryExtension
                offset = collect_header(&mut self.header, name_offset, chunk, offset);
                if self.header.len() < name_offset {
                    break;
                }
                let name_len = read_u16(&self.header, header_len, shared.little_endian) as usize;
                if name_len <= shared.max_name_length && name_offset + pad4(name_len) <= total {
                    offset = collect_header(&mut self.header, name_offset + name_len, chunk, offset);
                    if self.header.len() < name_offset + name_len {
                        break;
                    }
                    let name: String = self.header[name_offset..name_offset + name_len]
                        .iter()
                        .map(|&b| b as char)
                        .collect();
                    if shared.hidden.contains(&name) {
                        hidden_name = Some(name);
                    }
                }
            }

            self.sequence = self.sequence.wrapping_add(1);
            // Do not let an unanswered query affect an unrelated request after wrap.
            shared.pending.remove(&self.sequence);
            if let Some(name) = hidden_name {
                shared.pending.insert(self.sequence, name);
            }
            self.remaining = total - self.header.len();
            self.header.clear();
        }
    }
}

/// Filters X11 server -> remote client replies, rewriting `QueryExtension.present`
/// to `0` (`False`) for hidden extensions.
pub struct X11ReplyFilter {
    shared: Arc<Mutex<SharedState>>,
    setup: bool,
    header: Vec<u8>,
    remaining: usize,
}

impl X11ReplyFilter {
    /// Filter a chunk of bytes from the local X11 server to the remote X11 client.
    pub fn filter(&mut self, chunk: &[u8]) -> Vec<u8> {
        let mut shared = self.shared.lock();
        let mut out = Vec::with_capacity(chunk.len() + self.header.len());
        let mut offset = 0usize;

        while offset < chunk.len() {
            if !shared.enabled {
                if !self.header.is_empty() {
                    out.extend_from_slice(&self.header);
                    self.header.clear();
                }
                out.extend_from_slice(&chunk[offset..]);
                break;
            }
            if self.remaining > 0 {
                let count = self.remaining.min(chunk.len() - offset);
                out.extend_from_slice(&chunk[offset..offset + count]);
                offset += count;
                self.remaining -= count;
                continue;
            }

            let target = if self.setup { 8 } else { 4 };
            offset = collect_header(&mut self.header, target, chunk, offset);
            if self.header.len() < target {
                break;
            }

            if self.setup {
                self.remaining =
                    (read_u16(&self.header, 6, shared.little_endian) as usize) * 4;
                self.setup = false;
            } else {
                let msg_type = self.header[0];
                let mut total = 32usize; // Errors and ordinary events are fixed size.
                if msg_type == 1 || (msg_type & 0x7f) == 35 {
                    // Reply (1) or GenericEvent (35)
                    offset = collect_header(&mut self.header, 8, chunk, offset);
                    if self.header.len() < 8 {
                        break;
                    }
                    total = total.saturating_add(
                        (read_u32(&self.header, 4, shared.little_endian) as usize)
                            .saturating_mul(4),
                    );
                }
                if msg_type == 0 || msg_type == 1 {
                    let sequence = read_u16(&self.header, 2, shared.little_endian);
                    if let Some(name) = shared.pending.get(&sequence).cloned() {
                        if msg_type == 1 {
                            offset = collect_header(&mut self.header, 9, chunk, offset);
                            if self.header.len() < 9 {
                                break;
                            }
                            if self.header[8] != 0 {
                                self.header[8] = 0; // QueryExtension.present = False
                                if !shared.warned {
                                    shared.warned = true;
                                    tracing::warn!(
                                        "[X11] hiding {}: forwarding cannot carry file descriptors",
                                        name
                                    );
                                }
                            }
                        }
                        shared.pending.remove(&sequence);
                    }
                }
                self.remaining = total.saturating_sub(self.header.len());
            }

            out.extend_from_slice(&self.header);
            self.header.clear();
        }

        out
    }

    /// Flush any buffered trailing header bytes on EOF.
    pub fn flush(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.header)
    }
}

/// Create a paired `(X11RequestTracker, X11ReplyFilter)` hiding `DRI3` and `MIT-SHM`.
pub fn create_x11_fd_guard(
    hidden_extensions: Option<&[&str]>,
) -> (X11RequestTracker, X11ReplyFilter) {
    let list = hidden_extensions.unwrap_or(DEFAULT_HIDDEN_EXTENSIONS);
    let hidden: HashSet<String> = list.iter().map(|s| (*s).to_string()).collect();
    let max_name_length = hidden.iter().map(String::len).max().unwrap_or(0);
    let shared = Arc::new(Mutex::new(SharedState {
        enabled: !hidden.is_empty(),
        hidden,
        max_name_length,
        little_endian: true,
        pending: HashMap::new(),
        warned: false,
    }));
    (
        X11RequestTracker {
            shared: Arc::clone(&shared),
            setup: true,
            header: Vec::new(),
            remaining: 0,
            sequence: 0,
        },
        X11ReplyFilter {
            shared,
            setup: true,
            header: Vec::new(),
            remaining: 0,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_u16(buf: &mut [u8], offset: usize, val: u16, le: bool) {
        let bytes = if le { val.to_le_bytes() } else { val.to_be_bytes() };
        buf[offset..offset + 2].copy_from_slice(&bytes);
    }

    fn write_u32(buf: &mut [u8], offset: usize, val: u32, le: bool) {
        let bytes = if le { val.to_le_bytes() } else { val.to_be_bytes() };
        buf[offset..offset + 4].copy_from_slice(&bytes);
    }

    fn build_client_setup(le: bool) -> Vec<u8> {
        let mut pkt = vec![0u8; 12];
        pkt[0] = if le { b'l' } else { b'B' };
        write_u16(&mut pkt, 2, 11, le);
        pkt
    }

    fn build_server_setup_reply(le: bool) -> Vec<u8> {
        let mut pkt = vec![0u8; 12];
        pkt[0] = 1; // Success
        write_u16(&mut pkt, 6, 1, le); // 1 extra 4-byte word
        pkt
    }

    fn build_query_extension(name: &str, le: bool) -> Vec<u8> {
        let padded = pad4(name.len());
        let total = 8 + padded;
        let words = (total / 4) as u16;
        let mut pkt = vec![0u8; total];
        pkt[0] = 98; // QueryExtension
        write_u16(&mut pkt, 2, words, le);
        write_u16(&mut pkt, 4, name.len() as u16, le);
        pkt[8..8 + name.len()].copy_from_slice(name.as_bytes());
        pkt
    }

    fn build_query_extension_reply(seq: u16, present: u8, major_opcode: u8, le: bool) -> Vec<u8> {
        let mut pkt = vec![0u8; 32];
        pkt[0] = 1; // Reply
        write_u16(&mut pkt, 2, seq, le);
        write_u32(&mut pkt, 4, 0, le); // 0 extra words
        pkt[8] = present;
        pkt[9] = major_opcode;
        pkt
    }

    #[test]
    fn hides_dri3_and_mit_shm_in_little_endian_and_preserves_other_extensions() {
        let (mut to_server, mut to_client) = create_x11_fd_guard(None);
        to_server.observe(&build_client_setup(true));
        to_server.observe(&build_query_extension("DRI3", true)); // seq 1
        to_server.observe(&build_query_extension("RENDER", true)); // seq 2
        to_server.observe(&build_query_extension("MIT-SHM", true)); // seq 3

        let mut server_stream = Vec::new();
        server_stream.extend_from_slice(&build_server_setup_reply(true));
        server_stream.extend_from_slice(&build_query_extension_reply(1, 1, 148, true));
        server_stream.extend_from_slice(&build_query_extension_reply(2, 1, 139, true));
        server_stream.extend_from_slice(&build_query_extension_reply(3, 1, 130, true));

        // Feed byte-by-byte to exercise split-header buffering across boundaries.
        let mut filtered = Vec::new();
        for b in &server_stream {
            filtered.extend_from_slice(&to_client.filter(&[*b]));
        }
        filtered.extend_from_slice(&to_client.flush());

        assert_eq!(filtered.len(), server_stream.len());
        let r1 = &filtered[12..44];
        let r2 = &filtered[44..76];
        let r3 = &filtered[76..108];
        assert_eq!(r1[8], 0, "DRI3 present must be rewritten to 0");
        assert_eq!(r2[8], 1, "RENDER present must remain 1");
        assert_eq!(r3[8], 0, "MIT-SHM present must be rewritten to 0");
    }

    #[test]
    fn hides_dri3_in_big_endian_stream() {
        let (mut to_server, mut to_client) = create_x11_fd_guard(None);
        to_server.observe(&build_client_setup(false));
        to_server.observe(&build_query_extension("DRI3", false)); // seq 1
        to_server.observe(&build_query_extension("RANDR", false)); // seq 2

        let mut server_stream = Vec::new();
        server_stream.extend_from_slice(&build_server_setup_reply(false));
        server_stream.extend_from_slice(&build_query_extension_reply(1, 1, 148, false));
        server_stream.extend_from_slice(&build_query_extension_reply(2, 1, 140, false));

        let mut filtered = to_client.filter(&server_stream);
        filtered.extend_from_slice(&to_client.flush());

        assert_eq!(filtered[12 + 8], 0, "BE DRI3 present must be rewritten to 0");
        assert_eq!(filtered[44 + 8], 1, "BE RANDR present must remain 1");
    }

    #[test]
    fn invalid_setup_byte_disables_guard_and_passes_through() {
        let (mut to_server, mut to_client) = create_x11_fd_guard(None);
        to_server.observe(b"INVALID");
        let payload = b"raw-passthrough-bytes";
        let out = to_client.filter(payload);
        assert_eq!(out, payload);
    }
}
