pub(super) fn read_bookmark_image(path: &std::path::Path) -> Result<String, &'static str> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
    use std::io::{Cursor, Read};
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let (format, mime) = match ext.as_str() {
        "png" => (ImageFormat::Png, "image/png"),
        "jpg" | "jpeg" => (ImageFormat::Jpeg, "image/jpeg"),
        "gif" => (ImageFormat::Gif, "image/gif"),
        "webp" => (ImageFormat::WebP, "image/webp"),
        "ico" => (ImageFormat::Ico, "image/x-icon"),
        _ => return Err("terminal.browser.iconError.file-type"),
    };
    let decode = "terminal.browser.iconError.decode";
    let mut bytes = Vec::new();
    if !std::fs::metadata(path).map_err(|_| decode)?.is_file() {
        return Err(decode);
    }
    let file = std::fs::File::open(path).map_err(|_| decode)?;
    if !file.metadata().map_err(|_| decode)?.is_file() {
        return Err(decode);
    }
    file.take(5 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| decode)?;
    if bytes.len() > 5 * 1024 * 1024 {
        return Err("terminal.browser.iconError.file-size");
    }
    let mut reader = ImageReader::with_format(Cursor::new(&bytes), format);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(128 << 20);
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    reader.limits(limits.clone());
    let mut decoder = reader.into_decoder().map_err(|_| decode)?;
    // Keep ImageReader::decode's allocation accounting while obtaining EXIF.
    limits.reserve(decoder.total_bytes()).map_err(|_| decode)?;
    decoder.set_limits(limits).map_err(|_| decode)?;
    let orientation = decoder.orientation().map_err(|_| decode)?;
    let source = DynamicImage::from_decoder(decoder).map_err(|_| decode)?;
    if bytes.len() <= 64 * 1024 && source.width().max(source.height()) <= 128 {
        return Ok(format!("data:{mime};base64,{}", STANDARD.encode(bytes)));
    }
    let scale = (96. / f64::from(source.width().max(source.height()))).min(1.);
    let w = (f64::from(source.width()) * scale).round().max(1.) as u32;
    let h = (f64::from(source.height()) * scale).round().max(1.) as u32;
    // Canvas draws oriented pixels. Rotate only the thumbnail to avoid a
    // second allocation as large as the source photo.
    let mut resized = thumbnail(source, w, h);
    resized.apply_orientation(orientation);
    let mut output = Cursor::new(Vec::new());
    resized
        .write_to(&mut output, ImageFormat::Png)
        .map_err(|_| decode)?;
    Ok(format!(
        "data:image/png;base64,{}",
        STANDARD.encode(output.into_inner())
    ))
}

// Filter premultiplied channels like a canvas. Fully transparent RGB values
// must not tint the visible edge of a small custom icon.
fn thumbnail(source: image::DynamicImage, w: u32, h: u32) -> image::DynamicImage {
    use image::imageops::FilterType::Triangle;
    if !source.color().has_alpha() || (source.width(), source.height()) == (w, h) {
        return source.resize_exact(w, h, Triangle).into_rgba8().into();
    }
    let mut input = source.into_rgba8();
    for pixel in input.pixels_mut() {
        let alpha = u16::from(pixel[3]);
        for channel in &mut pixel.0[..3] {
            *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
        }
    }
    let mut output = image::imageops::resize(&input, w, h, Triangle);
    for pixel in output.pixels_mut() {
        let alpha = u16::from(pixel[3]);
        if alpha > 0 {
            for channel in &mut pixel.0[..3] {
                *channel = ((u16::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
    output.into()
}

#[cfg(test)]
#[path = "icon_image_tests.rs"]
mod tests;
