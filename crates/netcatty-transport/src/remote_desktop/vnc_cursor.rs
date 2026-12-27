//! RFB cursor pseudo-rectangles use the local pointer position, not the framebuffer origin.
use crate::types::VncCursor;
use std::io::{Error, ErrorKind, Result};
use tokio::io::{AsyncRead, AsyncReadExt};

pub(super) const RICH: i32 = -239;
pub(super) const X_CURSOR: i32 = -240;
pub(super) const VMWARE: i32 = 0x574d5664;

pub(super) async fn read(
    reader: &mut (impl AsyncRead + Unpin),
    encoding: i32,
    hot_x: u32,
    hot_y: u32,
    w: u32,
    h: u32,
) -> Result<VncCursor> {
    if w.max(h) > 1024 {
        return Err(Error::new(ErrorKind::InvalidData, "oversized VNC cursor"));
    }
    let mode = if encoding == VMWARE {
        let mut header = [0; 2];
        reader.read_exact(&mut header).await?;
        if header[0] > 1 {
            return Err(Error::new(
                ErrorKind::InvalidData,
                "unknown VMware cursor type",
            ));
        }
        header[0]
    } else {
        0
    };
    if w == 0 || h == 0 {
        return Ok(VncCursor::default());
    }
    let stride = w.div_ceil(8) as usize;
    let mask_size = stride * h as usize;
    let pixels = (w * h * 4) as usize;
    let mut bytes = vec![
        0;
        match encoding {
            RICH => pixels + mask_size,
            X_CURSOR => 6 + 2 * mask_size,
            VMWARE if mode == 0 => 2 * pixels,
            VMWARE => pixels,
            _ =>
                return Err(Error::new(
                    ErrorKind::InvalidData,
                    "unknown VNC cursor encoding"
                )),
        }
    ];
    reader.read_exact(&mut bytes).await?;
    // Limit the queued shape to the same 128px display bound used by the desktop client.
    let scale = (128.0 / w.max(h) as f32).min(1.0);
    let scaled = |v: u32| (v as f32 * scale).round() as u16;
    let width = scaled(w).max(1);
    let height = scaled(h).max(1);
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for dy in 0..height {
        let y = dy as usize * h as usize / height as usize;
        for dx in 0..width {
            let x = dx as usize * w as usize / width as usize;
            let i = 4 * (y * w as usize + x);
            let bit = |offset: usize| bytes[offset + y * stride + x / 8] & (128 >> (x % 8)) != 0;
            // Our negotiated true-colour format is [red, green, blue, padding].
            let (rgb, alpha) = match encoding {
                RICH => (i, if bit(pixels) { 255 } else { 0 }),
                X_CURSOR => (
                    if bit(6) { 0 } else { 3 },
                    if bit(6 + mask_size) { 255 } else { 0 },
                ),
                _ if mode == 1 => (i, bytes[i + 3]),
                _ => {
                    let clear =
                        bytes[i..i + 3] == [255; 3] && bytes[pixels + i..pixels + i + 3] == [0; 3];
                    (pixels + i, if clear { 0 } else { 255 })
                }
            };
            rgba.extend_from_slice(&bytes[rgb..rgb + 3]);
            rgba.push(alpha);
        }
    }
    Ok(VncCursor {
        width,
        height,
        hotspot_x: scaled(hot_x).min(width - 1),
        hotspot_y: scaled(hot_y).min(height - 1),
        rgba: rgba.into(),
    })
}

#[cfg(test)]
#[path = "vnc_cursor_tests.rs"]
mod tests;
