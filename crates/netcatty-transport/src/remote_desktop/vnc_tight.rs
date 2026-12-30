//! Tight encoding, including JPEG rectangles kept as the original bytes
//! (`encodeVncJpegFrame`) and basic/fill rectangles expanded to RGBA.

use std::io::Read;

use bytes::Bytes;
use tokio::io::AsyncReadExt;
use flate2::Decompress;

use crate::types::TransportError;

const TIGHT_FILL: u8 = 0x08;
const TIGHT_JPEG: u8 = 0x09;

pub struct TightDecoder {
    streams: [Decompress; 4],
}

impl Default for TightDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl TightDecoder {
    pub fn new() -> Self {
        Self {
            streams: [
                Decompress::new(true),
                Decompress::new(true),
                Decompress::new(true),
                Decompress::new(true),
            ],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TightRectangle {
    pub rgba: Vec<u8>,
    /// Original JPEG payload when the server used Tight JPEG. The RGBA buffer is
    /// the paint copy; callers that can upload JPEG directly use this field.
    pub jpeg: Option<Bytes>,
}

pub fn read_compact_len(input: &[u8]) -> Result<(usize, usize), TransportError> {
    let mut value = 0usize;
    let mut shift = 0;
    for (index, byte) in input.iter().copied().enumerate().take(3) {
        value |= usize::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok((value, index + 1));
        }
        shift += 7;
    }
    Err(TransportError::Protocol("truncated Tight compact length".into()))
}

fn rgb_to_rgba(rgb: &[u8], pixel_count: usize) -> Result<Vec<u8>, TransportError> {
    let needed = pixel_count
        .checked_mul(3)
        .ok_or_else(|| TransportError::Protocol("Tight pixel count overflow".into()))?;
    if rgb.len() < needed {
        return Err(TransportError::Protocol("truncated Tight pixel data".into()));
    }
    let mut rgba = vec![0u8; pixel_count * 4];
    for (src, dst) in rgb[..needed].chunks_exact(3).zip(rgba.chunks_exact_mut(4)) {
        dst[0] = src[0];
        dst[1] = src[1];
        dst[2] = src[2];
        dst[3] = 255;
    }
    Ok(rgba)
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
            .decompress(&compressed[in_pos..], &mut out[out_pos..], flate2::FlushDecompress::Sync)
            .map_err(|err| TransportError::Protocol(format!("Tight zlib failed: {err}")))?;
        let consumed = (dec.total_in() - before_in) as usize;
        let produced = (dec.total_out() - before_out) as usize;
        in_pos += consumed;
        out_pos += produced;
        if out_pos == expected {
            break;
        }
        if consumed == 0 && produced == 0 {
            return Err(TransportError::Protocol(format!(
                "Tight zlib stream truncated ({out_pos}/{expected}, status={status:?})"
            )));
        }
    }
    Ok(out)
}

fn decode_jpeg(jpeg: &[u8], width: u32, height: u32) -> Result<Vec<u8>, TransportError> {
    let image = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg)
        .map_err(|err| TransportError::Protocol(format!("Tight JPEG decode failed: {err}")))?;
    let rgba = image.to_rgba8();
    if rgba.width() != width || rgba.height() != height {
        return Err(TransportError::Protocol(format!(
            "Tight JPEG size {}x{} does not match rectangle {width}x{height}",
            rgba.width(),
            rgba.height()
        )));
    }
    Ok(rgba.into_raw())
}

/// `SetDesktopSize` is legal only for 1..=8192 on a writable session whose
/// server advertised ExtendedDesktopSize.
pub fn set_desktop_size_allowed(width: u32, height: u32, view_only: bool, extended: bool) -> bool {
    extended && !view_only && (1..=8192).contains(&width) && (1..=8192).contains(&height)
}

pub fn encode_set_desktop_size(width: u16, height: u16, screen_id: u32, flags: u32) -> Vec<u8> {
    let mut packet = vec![251, 0];
    packet.extend_from_slice(&width.to_be_bytes());
    packet.extend_from_slice(&height.to_be_bytes());
    packet.extend_from_slice(&[1, 0]);
    packet.extend_from_slice(&screen_id.to_be_bytes());
    packet.extend_from_slice(&[0; 4]);
    packet.extend_from_slice(&width.to_be_bytes());
    packet.extend_from_slice(&height.to_be_bytes());
    packet.extend_from_slice(&flags.to_be_bytes());
    packet
}

impl TightDecoder {
    pub fn decode(&mut self, input: &[u8], width: u32, height: u32) -> Result<(TightRectangle, usize), TransportError> {
        if input.is_empty() || width == 0 || height == 0 {
            return Err(TransportError::Protocol("empty Tight rectangle".into()));
        }
        let control = input[0];
        let kind = control >> 4;
        let reset = control & 0x0f;
        for bit in 0..4 {
            if reset & (1 << bit) != 0 {
                self.streams[bit] = Decompress::new(true);
            }
        }
        let stream_index = (kind & 0x03) as usize;
        let has_filter = (kind & 0x04) != 0;
        let pixels = (width as usize) * (height as usize);
        match kind {
            TIGHT_FILL => {
                if input.len() < 4 {
                    return Err(TransportError::Protocol("truncated Tight fill".into()));
                }
                let rgba = rgb_to_rgba(&input[1..4], 1)?;
                let mut frame = Vec::with_capacity(pixels * 4);
                for _ in 0..pixels {
                    frame.extend_from_slice(&rgba);
                }
                Ok((
                    TightRectangle {
                        rgba: frame,
                        jpeg: None,
                    },
                    4,
                ))
            }
            TIGHT_JPEG => {
                let (len, len_size) = read_compact_len(&input[1..])?;
                let start = 1 + len_size;
                let end = start + len;
                if input.len() < end {
                    return Err(TransportError::Protocol("truncated Tight JPEG".into()));
                }
                let jpeg = Bytes::copy_from_slice(&input[start..end]);
                let rgba = decode_jpeg(&jpeg, width, height)?;
                Ok((TightRectangle { rgba, jpeg: Some(jpeg) }, end))
            }
            0..=7 => self
                .decode_basic(&input[1..], width, height, stream_index, has_filter)
                .map(|(rect, used)| (rect, used + 1)),
            other => Err(TransportError::Protocol(format!("unsupported Tight mode {other}"))),
        }
    }

    fn read_basic_payload<'a>(
        &mut self,
        data: &'a [u8],
        expected_len: usize,
        stream_index: usize,
    ) -> Result<(std::borrow::Cow<'a, [u8]>, usize), TransportError> {
        if expected_len < 12 {
            if data.len() < expected_len {
                return Err(TransportError::Protocol("truncated Tight pixel data".into()));
            }
            return Ok((std::borrow::Cow::Borrowed(&data[..expected_len]), expected_len));
        }
        let (compressed_len, len_size) = read_compact_len(data)?;
        let end = len_size + compressed_len;
        if data.len() < end {
            return Err(TransportError::Protocol("truncated Tight zlib block".into()));
        }
        let plain = inflate_exact(&mut self.streams[stream_index], &data[len_size..end], expected_len)?;
        Ok((std::borrow::Cow::Owned(plain), end))
    }

    fn decode_basic(
        &mut self,
        input: &[u8],
        width: u32,
        height: u32,
        stream_index: usize,
        has_filter: bool,
    ) -> Result<(TightRectangle, usize), TransportError> {
        let (filter, data, mut offset) = if has_filter {
            let Some(&filter) = input.first() else {
                return Err(TransportError::Protocol("truncated Tight basic rectangle".into()));
            };
            (filter, &input[1..], 1)
        } else {
            (0, input, 0)
        };
        let w = width as usize;
        let h = height as usize;
        let pixels = w
            .checked_mul(h)
            .ok_or_else(|| TransportError::Protocol("Tight rectangle overflow".into()))?;
        match filter {
            0 => {
                // CopyFilter
                let expected = pixels
                    .checked_mul(3)
                    .ok_or_else(|| TransportError::Protocol("Tight copy size overflow".into()))?;
                let (plain, used) = self.read_basic_payload(data, expected, stream_index)?;
                Ok((
                    TightRectangle {
                        rgba: rgb_to_rgba(&plain, pixels)?,
                        jpeg: None,
                    },
                    offset + used,
                ))
            }
            1 => {
                // PaletteFilter
                let Some(&count_minus_one) = data.first() else {
                    return Err(TransportError::Protocol("truncated Tight palette size".into()));
                };
                let num_colors = usize::from(count_minus_one) + 1;
                let pal_bytes = num_colors * 3;
                if data.len() < 1 + pal_bytes {
                    return Err(TransportError::Protocol("truncated Tight palette data".into()));
                }
                let palette = &data[1..1 + pal_bytes];
                offset += 1 + pal_bytes;
                let body = &data[1 + pal_bytes..];
                let expected = if num_colors == 2 {
                    w.div_ceil(8) * h
                } else {
                    pixels
                };
                let (indices, used) = self.read_basic_payload(body, expected, stream_index)?;
                let mut rgba = vec![0u8; pixels * 4];
                if num_colors == 2 {
                    let row_bytes = w.div_ceil(8);
                    let mut pal_rgba = [[0u8; 4]; 2];
                    for c in 0..num_colors {
                        pal_rgba[c] = [palette[c * 3], palette[c * 3 + 1], palette[c * 3 + 2], 255];
                    }
                    for y in 0..h {
                        let row = &indices[y * row_bytes..(y + 1) * row_bytes];
                        let dst_row = &mut rgba[y * w * 4..(y + 1) * w * 4];
                        for x in 0..w {
                            let idx = usize::from((row[x >> 3] >> (7 - (x & 7))) & 1);
                            dst_row[x * 4..x * 4 + 4].copy_from_slice(&pal_rgba[idx]);
                        }
                    }
                } else {
                    for (idx, dst) in indices.iter().copied().zip(rgba.chunks_exact_mut(4)) {
                        let i = usize::from(idx);
                        if i >= num_colors {
                            return Err(TransportError::Protocol("Tight palette index out of bounds".into()));
                        }
                        dst[0] = palette[i * 3];
                        dst[1] = palette[i * 3 + 1];
                        dst[2] = palette[i * 3 + 2];
                        dst[3] = 255;
                    }
                }
                Ok((
                    TightRectangle { rgba, jpeg: None },
                    offset + used,
                ))
            }
            2 => {
                // GradientFilter (24-bit per-channel predictor)
                let expected = pixels
                    .checked_mul(3)
                    .ok_or_else(|| TransportError::Protocol("Tight gradient size overflow".into()))?;
                let (deltas, used) = self.read_basic_payload(data, expected, stream_index)?;
                let mut rgba = vec![0u8; pixels * 4];
                let mut prev_row = vec![0u8; w * 3];
                let mut cur_row = vec![0u8; w * 3];
                for y in 0..h {
                    let delta_row = &deltas[y * w * 3..(y + 1) * w * 3];
                    let dst_row = &mut rgba[y * w * 4..(y + 1) * w * 4];
                    for x in 0..w {
                        let p = x * 3;
                        for c in 0..3 {
                            let left = if x > 0 { i32::from(cur_row[p - 3 + c]) } else { 0 };
                            let top = if y > 0 { i32::from(prev_row[p + c]) } else { 0 };
                            let top_left = if x > 0 && y > 0 { i32::from(prev_row[p - 3 + c]) } else { 0 };
                            let est = (left + top - top_left).clamp(0, 255) as u8;
                            cur_row[p + c] = est.wrapping_add(delta_row[p + c]);
                        }
                        let d = x * 4;
                        dst_row[d] = cur_row[p];
                        dst_row[d + 1] = cur_row[p + 1];
                        dst_row[d + 2] = cur_row[p + 2];
                        dst_row[d + 3] = 255;
                    }
                    std::mem::swap(&mut prev_row, &mut cur_row);
                }
                Ok((
                    TightRectangle { rgba, jpeg: None },
                    offset + used,
                ))
            }
            other => Err(TransportError::Protocol(format!("unsupported Tight filter {other}"))),
        }
    }
}

async fn read_compact_len_from<R: tokio::io::AsyncRead + Unpin>(reader: &mut R, raw: &mut Vec<u8>) -> Result<usize, TransportError> {
    let mut value = 0usize;
    let mut shift = 0;
    for _ in 0..3 {
        let mut byte = [0u8; 1];
        reader
            .read_exact(&mut byte)
            .await
            .map_err(|err| TransportError::Protocol(format!("Tight length read failed: {err}")))?;
        raw.push(byte[0]);
        value |= usize::from(byte[0] & 0x7f) << shift;
        if byte[0] & 0x80 == 0 {
            return Ok(value);
        }
        shift += 7;
    }
    Err(TransportError::Protocol("truncated Tight compact length".into()))
}

async fn read_n<R: tokio::io::AsyncRead + Unpin>(reader: &mut R, raw: &mut Vec<u8>, len: usize) -> Result<(), TransportError> {
    let start = raw.len();
    raw.resize(start + len, 0);
    reader
        .read_exact(&mut raw[start..])
        .await
        .map_err(|err| TransportError::Protocol(format!("Tight read failed: {err}")))?;
    Ok(())
}

/// Read one Tight rectangle and decode it, keeping JPEG bytes when present.
pub async fn read_rectangle<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut R,
    decoder: &mut TightDecoder,
    width: u32,
    height: u32,
) -> Result<TightRectangle, TransportError> {
    let mut raw = Vec::new();
    let mut control = [0u8; 1];
    reader
        .read_exact(&mut control)
        .await
        .map_err(|err| TransportError::Protocol(format!("Tight control read failed: {err}")))?;
    raw.push(control[0]);
    let kind = control[0] >> 4;
    let w = width as usize;
    let h = height as usize;
    let pixels = w.saturating_mul(h);
    match kind {
        TIGHT_FILL => read_n(reader, &mut raw, 3).await?,
        TIGHT_JPEG => {
            let len = read_compact_len_from(reader, &mut raw).await?;
            read_n(reader, &mut raw, len).await?;
        }
        0..=7 => {
            let filter = if (kind & 0x04) != 0 {
                read_n(reader, &mut raw, 1).await?;
                *raw.last().unwrap()
            } else {
                0
            };
            let uncompressed_len = match filter {
                0 | 2 => pixels.saturating_mul(3),
                1 => {
                    read_n(reader, &mut raw, 1).await?;
                    let num_colors = usize::from(*raw.last().unwrap()) + 1;
                    read_n(reader, &mut raw, num_colors * 3).await?;
                    if num_colors == 2 {
                        w.div_ceil(8).saturating_mul(h)
                    } else {
                        pixels
                    }
                }
                other => return Err(TransportError::Protocol(format!("unsupported Tight filter {other}"))),
            };
            if uncompressed_len < 12 {
                read_n(reader, &mut raw, uncompressed_len).await?;
            } else {
                let len = read_compact_len_from(reader, &mut raw).await?;
                read_n(reader, &mut raw, len).await?;
            }
        }
        other => return Err(TransportError::Protocol(format!("unsupported Tight mode {other}"))),
    }
    let (rect, used) = decoder.decode(&raw, width, height)?;
    if used != raw.len() {
        return Err(TransportError::Protocol("Tight rectangle length mismatch".into()));
    }
    Ok(rect)
}

pub fn read_exact_slice(input: &mut impl Read, len: usize) -> Result<Vec<u8>, TransportError> {
    let mut buf = vec![0u8; len];
    input
        .read_exact(&mut buf)
        .map_err(|err| TransportError::Protocol(format!("Tight read failed: {err}")))?;
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_desktop_size_is_gated_and_jpeg_bytes_pass_through() {
        assert!(set_desktop_size_allowed(1280, 800, false, true));
        assert!(!set_desktop_size_allowed(1280, 800, true, true));
        assert!(!set_desktop_size_allowed(0, 800, false, true));
        assert!(!set_desktop_size_allowed(9000, 800, false, true));
        assert!(!set_desktop_size_allowed(1280, 800, false, false));
        let packet = encode_set_desktop_size(640, 480, 7, 0);
        assert_eq!(packet[0], 251);
        assert_eq!(u16::from_be_bytes([packet[2], packet[3]]), 640);
        assert_eq!(u16::from_be_bytes([packet[4], packet[5]]), 480);

        let jpeg = {
            let image = image::RgbImage::from_pixel(8, 8, image::Rgb([10, 20, 30]));
            let mut bytes = Vec::new();
            let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 90);
            image::ImageEncoder::write_image(
                encoder,
                image.as_raw(),
                8,
                8,
                image::ExtendedColorType::Rgb8,
            )
            .unwrap();
            bytes
        };
        let mut payload = vec![TIGHT_JPEG << 4];
        let mut len = jpeg.len();
        loop {
            let mut byte = (len & 0x7f) as u8;
            len >>= 7;
            if len != 0 {
                byte |= 0x80;
            }
            payload.push(byte);
            if len == 0 {
                break;
            }
        }
        payload.extend_from_slice(&jpeg);
        let mut decoder = TightDecoder::new();
        let (rect, used) = decoder.decode(&payload, 8, 8).unwrap();
        assert_eq!(used, payload.len());
        assert_eq!(rect.jpeg.unwrap().as_ref(), jpeg.as_slice());
        assert_eq!(rect.rgba.len(), 8 * 8 * 4);
        assert_eq!(rect.rgba[3], 255);

        let fill = [TIGHT_FILL << 4, 1, 2, 3];
        let (filled, used) = decoder.decode(&fill, 2, 1).unwrap();
        assert_eq!(used, 4);
        assert!(filled.jpeg.is_none());
        assert_eq!(&filled.rgba[..4], &[1, 2, 3, 255]);
        assert_eq!(&filled.rgba[4..8], &[1, 2, 3, 255]);
    }

    #[tokio::test]
    async fn basic_streams_parse_implicit_and_explicit_copy_filter() {
        use flate2::{Compress, Compression, FlushCompress};

        fn encode_compact_len(mut len: usize, out: &mut Vec<u8>) {
            loop {
                let mut byte = (len & 0x7f) as u8;
                len >>= 7;
                if len != 0 {
                    byte |= 0x80;
                }
                out.push(byte);
                if len == 0 {
                    break;
                }
            }
        }

        let rgb: Vec<u8> = [11u8, 22, 33].repeat(4); // 2x2 = 12 bytes (zlib path)
        let mut comp = Compress::new(Compression::default(), true);
        let mut zbuf = vec![0u8; 128];
        comp.compress(&rgb, &mut zbuf, FlushCompress::Sync).unwrap();
        zbuf.truncate(comp.total_out() as usize);

        // Stream 2 (control = 0x20), implicit copy filter (no filter byte).
        let mut implicit = vec![0x20 | 0x04]; // reset stream 2
        encode_compact_len(zbuf.len(), &mut implicit);
        implicit.extend_from_slice(&zbuf);
        let mut decoder = TightDecoder::new();
        let mut cursor = std::io::Cursor::new(implicit);
        let rect = read_rectangle(&mut cursor, &mut decoder, 2, 2).await.unwrap();
        assert_eq!(&rect.rgba[..4], &[11, 22, 33, 255]);
        assert_eq!(&rect.rgba[12..16], &[11, 22, 33, 255]);

        // Stream 1 with explicit filter-id bit set (control = 0x50), filter byte = 0 (copy).
        let mut comp2 = Compress::new(Compression::default(), true);
        let mut zbuf2 = vec![0u8; 128];
        comp2.compress(&rgb, &mut zbuf2, FlushCompress::Sync).unwrap();
        zbuf2.truncate(comp2.total_out() as usize);
        let mut explicit = vec![0x50 | 0x02, 0x00]; // stream 1 + read-filter-id + reset stream 1 + copy filter
        encode_compact_len(zbuf2.len(), &mut explicit);
        explicit.extend_from_slice(&zbuf2);
        let mut cursor2 = std::io::Cursor::new(explicit);
        let rect2 = read_rectangle(&mut cursor2, &mut decoder, 2, 2).await.unwrap();
        assert_eq!(&rect2.rgba[..4], &[11, 22, 33, 255]);
        assert_eq!(&rect2.rgba[12..16], &[11, 22, 33, 255]);
    }

    #[tokio::test]
    async fn palette_and_gradient_filters_decode_raw_and_zlib_payloads() {
        use flate2::{Compress, Compression, FlushCompress};

        fn encode_compact_len(mut len: usize, out: &mut Vec<u8>) {
            loop {
                let mut byte = (len & 0x7f) as u8;
                len >>= 7;
                if len != 0 {
                    byte |= 0x80;
                }
                out.push(byte);
                if len == 0 {
                    break;
                }
            }
        }

        let mut decoder = TightDecoder::new();

        // A one-entry palette still uses a byte per pixel. The next fill must stay aligned.
        let mut wire = &[0x40, 1, 0, 10, 20, 30, 0, 0, 0, 0x80, 7, 8, 9][..];
        let single = read_rectangle(&mut wire, &mut decoder, 3, 1).await.unwrap();
        assert_eq!(single.rgba, [10, 20, 30, 255].repeat(3));
        let fill = read_rectangle(&mut wire, &mut decoder, 1, 1).await.unwrap();
        assert_eq!(fill.rgba, [7, 8, 9, 255]);

        // 1. 2-color 1bpp PaletteFilter (3x2, raw < 12 bytes): row0 = [0,1,0] -> 0b0100_0000, row1 = [1,0,1] -> 0b1010_0000
        let pal2 = vec![
            0x40, // stream 0 + read-filter-id
            1,    // PaletteFilter
            1,    // 2 colors (count - 1)
            10, 20, 30, // color 0
            40, 50, 60, // color 1
            0b0100_0000,
            0b1010_0000,
        ];
        let r2 = read_rectangle(&mut std::io::Cursor::new(pal2), &mut decoder, 3, 2).await.unwrap();
        assert_eq!(
            r2.rgba,
            vec![
                10, 20, 30, 255, 40, 50, 60, 255, 10, 20, 30, 255,
                40, 50, 60, 255, 10, 20, 30, 255, 40, 50, 60, 255,
            ]
        );

        // 2. 3-color 8bpp PaletteFilter (4x3 = 12 bytes -> zlib compressed on stream 3)
        let indices = vec![0u8, 1, 2, 0, 1, 2, 0, 1, 2, 0, 1, 2];
        let mut comp = Compress::new(Compression::default(), true);
        let mut zbuf = vec![0u8; 128];
        comp.compress(&indices, &mut zbuf, FlushCompress::Sync).unwrap();
        zbuf.truncate(comp.total_out() as usize);
        let mut pal3 = vec![
            0x70 | 0x08, // stream 3 + read-filter-id + reset stream 3
            1,           // PaletteFilter
            2,           // 3 colors (count - 1)
            1, 2, 3,
            4, 5, 6,
            7, 8, 9,
        ];
        encode_compact_len(zbuf.len(), &mut pal3);
        pal3.extend_from_slice(&zbuf);
        let r3 = read_rectangle(&mut std::io::Cursor::new(pal3), &mut decoder, 4, 3).await.unwrap();
        assert_eq!(&r3.rgba[0..12], &[1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255]);
        assert_eq!(&r3.rgba[44..48], &[7, 8, 9, 255]);

        // 3. GradientFilter (2x2 = 12 bytes -> zlib compressed on stream 0)
        // Target pixels: (0,0)=(10,20,30), (1,0)=(15,25,35), (0,1)=(20,30,40), (1,1)=(25,35,45)
        // Predictors: (0,0)=0, (1,0)=left=(10,20,30) delta=(5,5,5), (0,1)=top=(10,20,30) delta=(10,10,10),
        // (1,1)=left+top-tl=(25,35,45) delta=(0,0,0).
        let deltas = vec![10u8, 20, 30, 5, 5, 5, 10, 10, 10, 0, 0, 0];
        let mut gcomp = Compress::new(Compression::default(), true);
        let mut gz = vec![0u8; 128];
        gcomp.compress(&deltas, &mut gz, FlushCompress::Sync).unwrap();
        gz.truncate(gcomp.total_out() as usize);
        let mut grad = vec![0x40 | 0x01, 2]; // stream 0 + read-filter-id + reset 0, GradientFilter
        encode_compact_len(gz.len(), &mut grad);
        grad.extend_from_slice(&gz);
        let rg = read_rectangle(&mut std::io::Cursor::new(grad), &mut decoder, 2, 2).await.unwrap();
        assert_eq!(
            rg.rgba,
            vec![
                10, 20, 30, 255, 15, 25, 35, 255,
                20, 30, 40, 255, 25, 35, 45, 255,
            ]
        );
    }
}
