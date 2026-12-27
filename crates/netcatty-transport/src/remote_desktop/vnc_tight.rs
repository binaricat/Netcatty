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
    if rgb.len() < pixel_count * 3 {
        return Err(TransportError::Protocol("truncated Tight pixel data".into()));
    }
    let mut rgba = vec![0u8; pixel_count * 4];
    for index in 0..pixel_count {
        rgba[index * 4] = rgb[index * 3];
        rgba[index * 4 + 1] = rgb[index * 3 + 1];
        rgba[index * 4 + 2] = rgb[index * 3 + 2];
        rgba[index * 4 + 3] = 255;
    }
    Ok(rgba)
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
        let stream_index = (0..4).find(|bit| reset & (1 << bit) != 0).unwrap_or(0);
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
            0 => self.decode_basic(&input[1..], pixels, stream_index).map(|(rect, used)| (rect, used + 1)),
            other => Err(TransportError::Protocol(format!("unsupported Tight mode {other}"))),
        }
    }

    fn decode_basic(
        &mut self,
        input: &[u8],
        pixels: usize,
        stream_index: usize,
    ) -> Result<(TightRectangle, usize), TransportError> {
        if pixels * 3 < 12 {
            let rgba = rgb_to_rgba(input, pixels)?;
            return Ok((
                TightRectangle {
                    rgba,
                    jpeg: None,
                },
                pixels * 3,
            ));
        }
        if input.is_empty() {
            return Err(TransportError::Protocol("truncated Tight basic rectangle".into()));
        }
        let filter = input[0];
        let (compressed_len, len_size) = read_compact_len(&input[1..])?;
        let start = 1 + len_size;
        let end = start + compressed_len;
        if input.len() < end {
            return Err(TransportError::Protocol("truncated Tight zlib block".into()));
        }
        let mut plain = vec![0u8; pixels * 3 + 64];
        let before = self.streams[stream_index].total_out();
        self.streams[stream_index]
            .decompress(&input[start..end], &mut plain, flate2::FlushDecompress::Sync)
            .map_err(|err| TransportError::Protocol(format!("Tight zlib failed: {err}")))?;
        let produced = (self.streams[stream_index].total_out() - before) as usize;
        let rgb = match filter {
            0 => {
                if produced < pixels * 3 {
                    return Err(TransportError::Protocol("Tight copy filter is short".into()));
                }
                plain[..pixels * 3].to_vec()
            }
            _ => {
                return Err(TransportError::Protocol(format!("unsupported Tight filter {filter}")));
            }
        };
        Ok((
            TightRectangle {
                rgba: rgb_to_rgba(&rgb, pixels)?,
                jpeg: None,
            },
            end,
        ))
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
    let mut buf = vec![0u8; len];
    reader
        .read_exact(&mut buf)
        .await
        .map_err(|err| TransportError::Protocol(format!("Tight read failed: {err}")))?;
    raw.extend_from_slice(&buf);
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
    let pixels = (width as usize).saturating_mul(height as usize);
    match kind {
        TIGHT_FILL => read_n(reader, &mut raw, 3).await?,
        TIGHT_JPEG => {
            let len = read_compact_len_from(reader, &mut raw).await?;
            read_n(reader, &mut raw, len).await?;
        }
        0 if pixels * 3 < 12 => read_n(reader, &mut raw, pixels * 3).await?,
        0 => {
            read_n(reader, &mut raw, 1).await?;
            let len = read_compact_len_from(reader, &mut raw).await?;
            read_n(reader, &mut raw, len).await?;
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
}
