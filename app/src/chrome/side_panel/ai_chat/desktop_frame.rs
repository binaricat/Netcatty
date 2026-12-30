use super::*;
use crate::chrome::remote_desktop_pane::{RemoteDesktopSnipRect, SnipPixels};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use image::{
    codecs::{jpeg::JpegEncoder, png::PngEncoder},
    imageops, ImageEncoder, RgbImage,
};
use serde_json::json;

mod grid;

#[derive(Clone, Copy)]
enum Crop {
    Tool(RemoteDesktopSnipRect),
    Selection(SnipPixels),
}

/// Same native pixels, media selection and output bounds as getRemoteDesktopCaptureGeometry.
fn encode_parts(
    frame: &RenderImage,
    crop: Option<Crop>,
    grid: bool,
    high: bool,
) -> Option<(String, Vec<u8>, u32, u32, &'static str)> {
    let size = frame.size(0);
    let w = u32::try_from(size.width.0).ok()?;
    let h = u32::try_from(size.height.0).ok()?;
    if w == 0 || h == 0 {
        return None;
    }
    let (x, y, cw, ch) = match crop {
        None => (0, 0, w, h),
        Some(Crop::Selection(p)) => {
            if p.width > w.checked_sub(p.x)? || p.height > h.checked_sub(p.y)? {
                return None;
            }
            (p.x, p.y, p.width, p.height)
        }
        Some(Crop::Tool(c)) => {
            let x = (u64::from(c.x) * u64::from(w) / 1000).min(u64::from(w - 1)) as u32;
            let y = (u64::from(c.y) * u64::from(h) / 1000).min(u64::from(h - 1)) as u32;
            let width = ((u64::from(c.width) * u64::from(w) + 500) / 1000)
                .clamp(1, u64::from(w - x)) as u32;
            let height = ((u64::from(c.height) * u64::from(h) + 500) / 1000)
                .clamp(1, u64::from(h - y)) as u32;
            (x, y, width, height)
        }
    };
    let bytes = frame.as_bytes(0)?;
    if bytes.len()
        < usize::try_from(w)
            .ok()?
            .checked_mul(h as usize)?
            .checked_mul(4)?
    {
        return None;
    }
    let region = RgbImage::from_fn(cw, ch, |col, row| {
        let pos = (((row + y) as usize) * (w as usize) + (col + x) as usize) * 4;
        image::Rgb([bytes[pos + 2], bytes[pos + 1], bytes[pos]])
    });
    let limit = if high { 1920 } else { 1280 };
    let longest = cw.max(ch);
    let mut output = if longest > limit {
        let scale = f64::from(limit) / f64::from(longest);
        imageops::resize(
            &region,
            (f64::from(cw) * scale).round().max(1.) as u32,
            (f64::from(ch) * scale).round().max(1.) as u32,
            imageops::FilterType::Triangle,
        )
    } else {
        region
    };
    if grid {
        let rect = match crop {
            Some(Crop::Tool(rect)) => Some(rect),
            _ => None,
        };
        grid::draw(&mut output, rect)?;
    }
    let (width, height) = output.dimensions();
    let mut bytes = Vec::new();
    let (ext, media) = if crop.is_some() && width <= 640 && height <= 480 {
        PngEncoder::new(&mut bytes)
            .write_image(&output, width, height, image::ExtendedColorType::Rgb8)
            .ok()?;
        ("png", "image/png")
    } else {
        JpegEncoder::new_with_quality(&mut bytes, if high { 92 } else { 80 })
            .encode_image(&output)
            .ok()?;
        ("jpg", "image/jpeg")
    };
    Some((media.to_string(), bytes, width, height, ext))
}

/// Encode a live frame for the agent-facing `remote_desktop_read_screen` tool.
pub(crate) fn encode_bytes(
    frame: &RenderImage,
    crop: Option<RemoteDesktopSnipRect>,
    grid: bool,
    high: bool,
) -> Option<(String, Vec<u8>, u32, u32)> {
    // Ungridded captures retain the original full-frame / snip quality policy.
    let high = if grid { high } else { crop.is_some() };
    let (media, bytes, width, height, _) = encode_parts(frame, crop.map(Crop::Tool), grid, high)?;
    Some((media, bytes, width, height))
}

fn encode(frame: &RenderImage, protocol: &str, crop: Option<SnipPixels>) -> Option<ChatFile> {
    let (media, bytes, width, height, ext) =
        encode_parts(frame, crop.map(Crop::Selection), false, crop.is_some())?;
    let kind = if crop.is_some() { "snip" } else { "full" };
    ChatFile::from_record(
        &json!({"filename":format!("remote-screen-{protocol}-{kind}-{width}x{height}.{ext}"),"mediaType":media,"base64Data":STANDARD.encode(bytes)}),
    )
}

#[cfg(all(test, feature = "ui-tests"))]
pub(crate) fn encoded_snip(frame: &RenderImage, crop: SnipPixels) -> Vec<u8> {
    let draft = encode(frame, "rdp", Some(crop)).unwrap();
    STANDARD.decode(&draft.file.base64_data).unwrap()
}

pub(crate) fn attach(
    input_owner: gpui_kit::WindowId,
    state: &AiChatPanelState,
    protocol: &'static str,
    frame: Arc<RenderImage>,
    crop: Option<SnipPixels>,
    cx: &mut App,
) {
    let (runtime, _) = ensure_ai_runtime(input_owner, state, cx);
    let generation = runtime.lock().draft_stamp();
    let weak = Arc::downgrade(&runtime);
    let job = cx
        .background_executor()
        .spawn(async move { encode(&frame, protocol, crop) });
    cx.spawn(async move |cx| {
        let image = job.await;
        cx.update(|cx| {
            let Some(runtime) = weak.upgrade() else {
                return;
            };
            let mut panel = runtime.lock();
            if let Some(files) = panel.files_for_draft(&generation) {
                if let Some(image) = image {
                    files.push(image);
                } else if panel.owns_draft(&generation) {
                    panel.panel_command_note =
                        Some("Failed to capture remote desktop frame".into());
                }
                cx.refresh_windows();
            }
        });
    })
    .detach();
}

#[cfg(all(test, feature = "ui-tests"))]
pub(crate) fn draft_images(
    input_owner: gpui_kit::WindowId,
    state: &AiChatPanelState,
    cx: &mut App,
) -> Vec<Arc<netcatty_transport::types::AiMessageFile>> {
    let (runtime, _) = ensure_ai_runtime(input_owner, state, cx);
    let panel = runtime.lock();
    panel
        .draft_files
        .iter()
        .map(|file| file.file.clone())
        .collect()
}
