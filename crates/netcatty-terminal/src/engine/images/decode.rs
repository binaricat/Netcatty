use super::*;
use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD},
};
use image::{ImageFormat, ImageReader, Limits, RgbaImage};
use std::io::Cursor;

pub(super) fn raster(bytes: &[u8], limit: usize, png_only: bool) -> Option<RgbaImage> {
    let format = image::guess_format(bytes).ok()?;
    if format != ImageFormat::Png
        && (png_only
            || !matches!(
                format,
                ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::Qoi
            ))
    {
        return None;
    }
    let reader = || {
        let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
        let mut limits = Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        limits.max_alloc = Some((limit * 8) as u64);
        reader.limits(limits);
        reader
    };
    let (w, h) = reader().into_dimensions().ok()?;
    if w == 0 || h == 0 || w > 8192 || h > 8192 || (w as usize) * (h as usize) > limit {
        return None;
    }
    Some(reader().decode().ok()?.into_rgba8())
}

pub(super) fn base64(data: &[u8]) -> Option<Vec<u8>> {
    STANDARD
        .decode(data)
        .or_else(|_| STANDARD_NO_PAD.decode(data))
        .ok()
}

#[derive(Default)]
pub(super) struct Request {
    pub id: Option<u32>,
    pub placement: Option<placement::Placement>,
    pub cols: Option<usize>,
    pub rows: Option<usize>,
    pub no_move: bool,
    pub sixel: bool,
    pub display_mode: bool,
    pub store_only: bool,
    pub delete: bool,
    pub reply: Option<kitty::Reply>,
    pub status: Option<&'static str>,
    pub pixels: Option<RgbaImage>,
}

#[derive(Default)]
pub(super) struct Decoder {
    pub(super) sixel: sixel::Palette,
    iip: iip::Transfer,
    kitty: kitty::Transfers,
}

impl Decoder {
    pub fn discard(&mut self, kind: Protocol) {
        match kind {
            Protocol::Kitty => self.kitty = Default::default(),
            Protocol::Iip(_) => self.iip = Default::default(),
            Protocol::Sixel { .. } | Protocol::ReportCellSize => {}
        }
    }

    pub fn decode(
        &mut self,
        kind: Protocol,
        data: &[u8],
        options: ImageOptions,
        grid: (usize, usize),
        cell: (usize, usize),
        background: image::Rgba<u8>,
    ) -> Option<Request> {
        let limit = options
            .megapixels
            .clamp(1, 64)
            .min(options.cache_mb.clamp(8, 512) / 4)
            * 1024
            * 1024;
        let mut req = Request::default();
        match kind {
            Protocol::ReportCellSize => return None,
            Protocol::Sixel { .. } => {
                req.sixel = true;
                req.pixels = Some(self.sixel.decode(data, limit, background)?);
            }
            Protocol::Iip(kind) => return self.iip.decode(kind, data, options, limit, grid, cell),
            Protocol::Kitty => return self.kitty.decode(data, options, limit),
        }
        Some(req)
    }
}
