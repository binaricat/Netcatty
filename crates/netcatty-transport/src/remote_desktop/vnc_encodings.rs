//! RFC 6143 VNC fallback rectangle decoders (Hextile `5`, Zlib `6`, ZRLE `16`)
//! and QEMU Extended Key Event (`-258`) encoder.

use flate2::{Decompress, FlushDecompress, Status};
use tokio::io::{AsyncRead, AsyncReadExt};

use crate::types::TransportError;

pub const ENCODING_HEXTILE: i32 = 5;
pub const ENCODING_ZLIB: i32 = 6;
pub const ENCODING_ZRLE: i32 = 16;
pub const PSEUDO_QEMU_EXTENDED_KEY: i32 = -258;

const MAX_ZLIB_COMPRESSED_BYTES: usize = 32 * 1024 * 1024;
const MAX_DECODED_BYTES: usize = 64 * 1024 * 1024;

/// Persistent zlib streams for RFB Zlib (`6`) and ZRLE (`16`) encodings.
pub struct VncFallbackDecoders {
    zlib: Decompress,
    zrle: Decompress,
}

impl Default for VncFallbackDecoders {
    fn default() -> Self {
        Self::new()
    }
}

impl VncFallbackDecoders {
    pub fn new() -> Self {
        Self {
            zlib: Decompress::new(true),
            zrle: Decompress::new(true),
        }
    }

    pub async fn read_zlib<R: AsyncRead + Unpin>(
        &mut self,
        reader: &mut R,
        rw: u32,
        rh: u32,
    ) -> Result<Vec<u8>, TransportError> {
        let compressed = read_u32_payload(reader, MAX_ZLIB_COMPRESSED_BYTES).await?;
        let expected = (rw as usize)
            .checked_mul(rh as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or_else(|| TransportError::Protocol("VNC Zlib rectangle size overflow".into()))?;
        if expected > MAX_DECODED_BYTES {
            return Err(TransportError::Protocol(
                "VNC Zlib rectangle exceeds decode limit".into(),
            ));
        }
        let mut out = inflate_exact(&mut self.zlib, &compressed, expected)?;
        for px in out.chunks_exact_mut(4) {
            px[3] = 255;
        }
        Ok(out)
    }

    pub async fn read_zrle<R: AsyncRead + Unpin>(
        &mut self,
        reader: &mut R,
        rw: u32,
        rh: u32,
    ) -> Result<Vec<u8>, TransportError> {
        let compressed = read_u32_payload(reader, MAX_ZLIB_COMPRESSED_BYTES).await?;
        let raw = inflate_chunk(&mut self.zrle, &compressed, MAX_DECODED_BYTES)?;
        decode_zrle_rgba(&raw, rw, rh)
    }
}

/// Read an RFC 6143 Hextile (`5`) 32-bpp RGBX rectangle into an opaque RGBA buffer.
pub async fn read_hextile<R: AsyncRead + Unpin>(
    reader: &mut R,
    rw: u32,
    rh: u32,
) -> Result<Vec<u8>, TransportError> {
    let total = (rw as usize)
        .checked_mul(rh as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| TransportError::Protocol("VNC Hextile rectangle size overflow".into()))?;
    if total > MAX_DECODED_BYTES {
        return Err(TransportError::Protocol(
            "VNC Hextile rectangle exceeds decode limit".into(),
        ));
    }
    let mut out = vec![0u8; total];
    let mut bg = [0u8, 0, 0, 255];
    let mut fg = [0u8, 0, 0, 255];

    let mut ty = 0u32;
    while ty < rh {
        let th = (rh - ty).min(16);
        let mut tx = 0u32;
        while tx < rw {
            let tw = (rw - tx).min(16);
            let mut sub_enc = [0u8; 1];
            reader
                .read_exact(&mut sub_enc)
                .await
                .map_err(|e| TransportError::Protocol(format!("VNC Hextile EOF: {e}")))?;
            let flags = sub_enc[0];

            if (flags & 0x01) != 0 {
                // Raw tile
                let mut tile = vec![0u8; (tw as usize) * (th as usize) * 4];
                reader
                    .read_exact(&mut tile)
                    .await
                    .map_err(|e| TransportError::Protocol(format!("VNC Hextile raw EOF: {e}")))?;
                for row in 0..th {
                    for col in 0..tw {
                        let s = ((row * tw + col) * 4) as usize;
                        let d = (((ty + row) * rw + (tx + col)) * 4) as usize;
                        out[d] = tile[s];
                        out[d + 1] = tile[s + 1];
                        out[d + 2] = tile[s + 2];
                        out[d + 3] = 255;
                    }
                }
            } else {
                if (flags & 0x02) != 0 {
                    let mut p = [0u8; 4];
                    reader.read_exact(&mut p).await.map_err(|e| {
                        TransportError::Protocol(format!("VNC Hextile bg EOF: {e}"))
                    })?;
                    bg = [p[0], p[1], p[2], 255];
                }
                fill_rect(&mut out, rw, tx, ty, tw, th, bg);
                if (flags & 0x04) != 0 {
                    let mut p = [0u8; 4];
                    reader.read_exact(&mut p).await.map_err(|e| {
                        TransportError::Protocol(format!("VNC Hextile fg EOF: {e}"))
                    })?;
                    fg = [p[0], p[1], p[2], 255];
                }
                if (flags & 0x08) != 0 {
                    let mut count = [0u8; 1];
                    reader.read_exact(&mut count).await.map_err(|e| {
                        TransportError::Protocol(format!("VNC Hextile count EOF: {e}"))
                    })?;
                    let coloured = (flags & 0x10) != 0;
                    for _ in 0..count[0] {
                        let color = if coloured {
                            let mut p = [0u8; 4];
                            reader.read_exact(&mut p).await.map_err(|e| {
                                TransportError::Protocol(format!("VNC Hextile subrect EOF: {e}"))
                            })?;
                            [p[0], p[1], p[2], 255]
                        } else {
                            fg
                        };
                        let mut xywh = [0u8; 2];
                        reader.read_exact(&mut xywh).await.map_err(|e| {
                            TransportError::Protocol(format!("VNC Hextile xywh EOF: {e}"))
                        })?;
                        let sx = u32::from(xywh[0] >> 4);
                        let sy = u32::from(xywh[0] & 0x0F);
                        let sw = u32::from(xywh[1] >> 4) + 1;
                        let sh = u32::from(xywh[1] & 0x0F) + 1;
                        if sx + sw <= tw && sy + sh <= th {
                            fill_rect(&mut out, rw, tx + sx, ty + sy, sw, sh, color);
                        }
                    }
                }
            }
            tx += 16;
        }
        ty += 16;
    }
    Ok(out)
}

/// Encode a QEMU Extended Key Event packet (RFB message 255, submessage 0).
pub fn encode_qemu_extended_key_event(down: bool, keysym: u32, xt_keycode: u32) -> [u8; 12] {
    let mut pkt = [0u8; 12];
    pkt[0] = 255;
    pkt[1] = 0;
    pkt[2..4].copy_from_slice(&(u16::from(down)).to_be_bytes());
    pkt[4..8].copy_from_slice(&keysym.to_be_bytes());
    pkt[8..12].copy_from_slice(&xt_keycode.to_be_bytes());
    pkt
}

async fn read_u32_payload<R: AsyncRead + Unpin>(
    reader: &mut R,
    max_len: usize,
) -> Result<Vec<u8>, TransportError> {
    let mut len_buf = [0u8; 4];
    reader
        .read_exact(&mut len_buf)
        .await
        .map_err(|e| TransportError::Protocol(format!("VNC compressed length EOF: {e}")))?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len > max_len {
        return Err(TransportError::Protocol(format!(
            "VNC compressed rectangle length {len} exceeds limit"
        )));
    }
    let mut payload = vec![0u8; len];
    reader
        .read_exact(&mut payload)
        .await
        .map_err(|e| TransportError::Protocol(format!("VNC compressed payload EOF: {e}")))?;
    Ok(payload)
}

fn inflate_exact(
    dec: &mut Decompress,
    compressed: &[u8],
    expected: usize,
) -> Result<Vec<u8>, TransportError> {
    let mut out = vec![0u8; expected];
    let mut in_pos = 0usize;
    let mut out_pos = 0usize;
    while out_pos < expected {
        let before_in = dec.total_in();
        let before_out = dec.total_out();
        let status = dec
            .decompress(&compressed[in_pos..], &mut out[out_pos..], FlushDecompress::Sync)
            .map_err(|e| TransportError::Protocol(format!("VNC inflate error: {e}")))?;
        let consumed = (dec.total_in() - before_in) as usize;
        let produced = (dec.total_out() - before_out) as usize;
        in_pos += consumed;
        out_pos += produced;
        if out_pos == expected {
            break;
        }
        if consumed == 0 && produced == 0 {
            return Err(TransportError::Protocol(format!(
                "VNC Zlib stream truncated ({out_pos}/{expected}, status={status:?})"
            )));
        }
    }
    Ok(out)
}

fn inflate_chunk(
    dec: &mut Decompress,
    compressed: &[u8],
    max_bytes: usize,
) -> Result<Vec<u8>, TransportError> {
    let mut out = Vec::new();
    let mut scratch = [0u8; 16 * 1024];
    let mut in_pos = 0usize;
    loop {
        let before_in = dec.total_in();
        let before_out = dec.total_out();
        let status = dec
            .decompress(&compressed[in_pos..], &mut scratch, FlushDecompress::Sync)
            .map_err(|e| TransportError::Protocol(format!("VNC ZRLE inflate error: {e}")))?;
        let consumed = (dec.total_in() - before_in) as usize;
        let produced = (dec.total_out() - before_out) as usize;
        in_pos += consumed;
        if produced > 0 {
            if out.len() + produced > max_bytes {
                return Err(TransportError::Protocol(
                    "VNC ZRLE decompressed output exceeds limit".into(),
                ));
            }
            out.extend_from_slice(&scratch[..produced]);
        }
        if (in_pos >= compressed.len() && produced == 0)
            || matches!(status, Status::StreamEnd)
            || (consumed == 0 && produced == 0)
        {
            break;
        }
    }
    Ok(out)
}

fn decode_zrle_rgba(data: &[u8], rw: u32, rh: u32) -> Result<Vec<u8>, TransportError> {
    let total = (rw as usize)
        .checked_mul(rh as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| TransportError::Protocol("VNC ZRLE rectangle overflow".into()))?;
    let mut out = vec![0u8; total];
    let mut pos = 0usize;

    let mut ty = 0u32;
    while ty < rh {
        let th = (rh - ty).min(64);
        let mut tx = 0u32;
        while tx < rw {
            let tw = (rw - tx).min(64);
            let sub = read_u8(data, &mut pos)?;
            let pixels = (tw as usize) * (th as usize);
            match sub {
                0 => {
                    // Raw 24-bit CPIXEL (little-endian RGBX -> 3 bytes R,G,B)
                    for i in 0..pixels {
                        let px = read_cpixel(data, &mut pos)?;
                        write_tile_px(&mut out, rw, tx, ty, tw, i, px);
                    }
                }
                1 => {
                    let px = read_cpixel(data, &mut pos)?;
                    fill_rect(&mut out, rw, tx, ty, tw, th, px);
                }
                2..=16 => {
                    let pal_len = sub as usize;
                    let mut pal = [[0u8; 4]; 16];
                    for entry in pal.iter_mut().take(pal_len) {
                        *entry = read_cpixel(data, &mut pos)?;
                    }
                    let bpp = if pal_len <= 2 {
                        1
                    } else if pal_len <= 4 {
                        2
                    } else {
                        4
                    };
                    let mask = (1u8 << bpp) - 1;
                    for row in 0..th {
                        let mut bits_left = 0u8;
                        let mut cur = 0u8;
                        for col in 0..tw {
                            if bits_left == 0 {
                                cur = read_u8(data, &mut pos)?;
                                bits_left = 8;
                            }
                            bits_left -= bpp;
                            let idx = ((cur >> bits_left) & mask) as usize;
                            let px = pal.get(idx).copied().unwrap_or([0, 0, 0, 255]);
                            write_tile_px(&mut out, rw, tx, ty, tw, (row * tw + col) as usize, px);
                        }
                    }
                }
                128 => {
                    // Plain RLE
                    let mut filled = 0usize;
                    while filled < pixels {
                        let px = read_cpixel(data, &mut pos)?;
                        let run = read_rle_len(data, &mut pos)?;
                        for _ in 0..run {
                            if filled >= pixels {
                                break;
                            }
                            write_tile_px(&mut out, rw, tx, ty, tw, filled, px);
                            filled += 1;
                        }
                    }
                }
                130..=255 => {
                    // Palette RLE
                    let pal_len = (sub - 128) as usize;
                    let mut pal = Vec::with_capacity(pal_len);
                    for _ in 0..pal_len {
                        pal.push(read_cpixel(data, &mut pos)?);
                    }
                    let mut filled = 0usize;
                    while filled < pixels {
                        let b = read_u8(data, &mut pos)?;
                        let idx = (b & 0x7F) as usize;
                        let px = pal.get(idx).copied().unwrap_or([0, 0, 0, 255]);
                        let run = if (b & 0x80) != 0 {
                            read_rle_len(data, &mut pos)?
                        } else {
                            1
                        };
                        for _ in 0..run {
                            if filled >= pixels {
                                break;
                            }
                            write_tile_px(&mut out, rw, tx, ty, tw, filled, px);
                            filled += 1;
                        }
                    }
                }
                other => {
                    return Err(TransportError::Protocol(format!(
                        "unsupported ZRLE subencoding {other}"
                    )));
                }
            }
            tx += 64;
        }
        ty += 64;
    }
    Ok(out)
}

fn read_u8(data: &[u8], pos: &mut usize) -> Result<u8, TransportError> {
    let b = *data
        .get(*pos)
        .ok_or_else(|| TransportError::Protocol("VNC ZRLE unexpected EOF".into()))?;
    *pos += 1;
    Ok(b)
}

fn read_cpixel(data: &[u8], pos: &mut usize) -> Result<[u8; 4], TransportError> {
    if *pos + 3 > data.len() {
        return Err(TransportError::Protocol(
            "VNC ZRLE unexpected CPIXEL EOF".into(),
        ));
    }
    let px = [data[*pos], data[*pos + 1], data[*pos + 2], 255];
    *pos += 3;
    Ok(px)
}

fn read_rle_len(data: &[u8], pos: &mut usize) -> Result<usize, TransportError> {
    let mut len = 1usize;
    loop {
        let b = read_u8(data, pos)?;
        len += b as usize;
        if b != 255 {
            return Ok(len);
        }
    }
}

fn write_tile_px(out: &mut [u8], rw: u32, tx: u32, ty: u32, tw: u32, i: usize, px: [u8; 4]) {
    let row = (i as u32) / tw;
    let col = (i as u32) % tw;
    let d = (((ty + row) * rw + (tx + col)) * 4) as usize;
    if d + 4 <= out.len() {
        out[d..d + 4].copy_from_slice(&px);
    }
}

fn fill_rect(out: &mut [u8], rw: u32, rx: u32, ry: u32, w: u32, h: u32, px: [u8; 4]) {
    for row in 0..h {
        for col in 0..w {
            let d = (((ry + row) * rw + (rx + col)) * 4) as usize;
            if d + 4 <= out.len() {
                out[d..d + 4].copy_from_slice(&px);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compress, Compression, FlushCompress};
    use std::io::Cursor;

    fn deflate_sync(comp: &mut Compress, raw: &[u8]) -> Vec<u8> {
        let mut out = vec![0u8; raw.len() + 64];
        let before = comp.total_out();
        comp.compress(raw, &mut out, FlushCompress::Sync).unwrap();
        let written = (comp.total_out() - before) as usize;
        out.truncate(written);
        out
    }

    #[tokio::test]
    async fn hextile_decodes_background_fg_and_colored_subrects() {
        // 4x4 rect: bg=(10,20,30), fg=(40,50,60), 1 monochrome subrect at (1,1) size 2x2
        let mut wire = Vec::new();
        wire.push(0x02 | 0x04 | 0x08); // bg + fg + any_subrects
        wire.extend_from_slice(&[10, 20, 30, 0]);
        wire.extend_from_slice(&[40, 50, 60, 0]);
        wire.push(1); // 1 subrect
        wire.push((1 << 4) | 1); // x=1, y=1
        wire.push((1 << 4) | 1); // w=2, h=2
        let mut cursor = Cursor::new(wire);
        let rgba = read_hextile(&mut cursor, 4, 4).await.unwrap();
        assert_eq!(&rgba[0..4], &[10, 20, 30, 255]);
        assert_eq!(&rgba[(1 * 4 + 1) * 4..(1 * 4 + 2) * 4], &[40, 50, 60, 255]);
        assert_eq!(&rgba[(2 * 4 + 2) * 4..(2 * 4 + 3) * 4], &[40, 50, 60, 255]);
        assert_eq!(&rgba[(3 * 4 + 3) * 4..(3 * 4 + 4) * 4], &[10, 20, 30, 255]);
    }

    #[tokio::test]
    async fn zlib_and_zrle_decoders_handle_persistent_streams_and_subencodings() {
        let mut comp = Compress::new(Compression::default(), true);
        let raw_px = vec![1, 2, 3, 0, 4, 5, 6, 0];
        let z1 = deflate_sync(&mut comp, &raw_px);
        let mut wire = (z1.len() as u32).to_be_bytes().to_vec();
        wire.extend_from_slice(&z1);
        let mut dec = VncFallbackDecoders::new();
        let rgba = dec.read_zlib(&mut Cursor::new(wire), 2, 1).await.unwrap();
        assert_eq!(rgba, vec![1, 2, 3, 255, 4, 5, 6, 255]);

        // ZRLE palette RLE tile (2x2): sub=130 (2-color palette), color0=(9,8,7), color1=(1,2,3),
        // run of 2 color0, single color1, single color0
        let mut zrle_raw = vec![130, 9, 8, 7, 1, 2, 3, 0x80 | 0, 1, 1, 0];
        let mut zcomp = Compress::new(Compression::default(), true);
        let z2 = deflate_sync(&mut zcomp, &zrle_raw);
        zrle_raw.clear();
        let mut zwire = (z2.len() as u32).to_be_bytes().to_vec();
        zwire.extend_from_slice(&z2);
        let zrgba = dec.read_zrle(&mut Cursor::new(zwire), 2, 2).await.unwrap();
        assert_eq!(
            zrgba,
            vec![9, 8, 7, 255, 9, 8, 7, 255, 1, 2, 3, 255, 9, 8, 7, 255]
        );
    }

    #[test]
    fn qemu_extended_key_event_encodes_rfc_packet() {
        let pkt = encode_qemu_extended_key_event(true, 0x0061, 0x1e);
        assert_eq!(pkt, [255, 0, 0, 1, 0, 0, 0, 0x61, 0, 0, 0, 0x1e]);
    }
}
