//! OSC 1337 image transfer. Keep only inline image data and dimensions.
//! A transfer belongs to a single terminal, with one cumulative byte budget.
use super::{
    ImageOptions,
    decode::{Request, base64, raster},
    scan::IipKind,
};

#[derive(Default)]
pub(super) struct Transfer {
    pending: Option<(Dimensions, Vec<u8>)>,
}

#[derive(Default, Clone, Copy)]
struct Dimensions {
    width: Length,
    height: Length,
    stretch: bool,
}

#[derive(Default, Clone, Copy)]
enum Length {
    #[default]
    Auto,
    Pixels(usize),
    Cells(usize),
    Percent(usize),
}

impl Length {
    fn parse(value: &str) -> Option<Self> {
        let number = |v: &str| {
            v.bytes()
                .all(|b| b.is_ascii_digit())
                .then(|| v.parse::<u32>().ok().map(|n| n as usize))
                .flatten()
        };
        Some(if value == "auto" {
            Self::Auto
        } else if let Some(v) = value.strip_suffix("px") {
            Self::Pixels(number(v)?)
        } else if let Some(v) = value.strip_suffix('%') {
            Self::Percent(number(v)?)
        } else {
            Self::Cells(number(value)?)
        })
    }

    fn pixels(self, cell: usize, size: usize) -> Option<usize> {
        match self {
            Self::Auto => Some(0),
            Self::Pixels(n) => Some(n),
            Self::Cells(n) => cell.checked_mul(n),
            Self::Percent(n) => Some(cell.checked_mul(size)?.checked_mul(n)? / 100),
        }
    }
}

fn header(raw: &[u8]) -> Option<Dimensions> {
    if raw.len() > 8192 || raw.contains(&b':') {
        return None;
    }
    let mut inline = false;
    let mut dim = Dimensions::default();
    for field in std::str::from_utf8(raw).ok()?.split(';') {
        let (key, value) = field.split_once('=')?;
        if key.is_empty() || key.len() > 1024 || value.len() > 1024 {
            return None;
        }
        match key {
            "inline" if !inline && value == "1" => inline = true,
            "inline" => return None,
            "width" => dim.width = Length::parse(value)?,
            "height" => dim.height = Length::parse(value)?,
            "preserveAspectRatio" => dim.stretch = value.parse::<u32>().ok()? == 0,
            "size" if !value.bytes().all(|b| b.is_ascii_digit()) => return None,
            _ => {}
        }
    }
    inline.then_some(dim)
}

impl Transfer {
    pub(super) fn decode(
        &mut self,
        kind: IipKind,
        data: &[u8],
        options: ImageOptions,
        limit: usize,
        grid: (usize, usize),
        cell: (usize, usize),
    ) -> Option<Request> {
        let pending = self.pending.take();
        let (meta, bytes) = match kind {
            IipKind::File => {
                let split = data.iter().take(8193).position(|&b| b == b':')?;
                (header(&data[..split])?, &data[split + 1..])
            }
            IipKind::Start => {
                self.pending = Some((header(data)?, Vec::new()));
                return None;
            }
            IipKind::Chunk => {
                let (fields, mut encoded) = pending?;
                let maximum = options.sequence_mb.clamp(1, 64) * 1024 * 1024;
                if encoded.len().checked_add(data.len())? > maximum
                    || !data
                        .iter()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(*c, b'+' | b'/' | b'='))
                {
                    return None;
                }
                encoded.extend_from_slice(data);
                self.pending = Some((fields, encoded));
                return None;
            }
            IipKind::End => {
                if !data.is_empty() {
                    return None;
                }
                let (fields, encoded) = pending.as_ref()?;
                (*fields, encoded.as_slice())
            }
        };
        let pixels = raster(&base64(bytes)?, limit, false)?;
        let width = meta.width.pixels(cell.0, grid.0)?;
        let height = meta.height.pixels(cell.1, grid.1)?;
        let (w, h) = (pixels.width() as usize, pixels.height() as usize);
        let (width, height) = match (width, height) {
            (0, 0) => {
                let scale = 1_f64
                    .min((grid.0 * cell.0) as f64 / w as f64)
                    .min((grid.1.saturating_sub(1) * cell.1) as f64 / h as f64);
                ((w as f64 * scale) as usize, (h as f64 * scale) as usize)
            }
            (0, y) => (w.checked_mul(y)? / h, y),
            (x, y) if y == 0 || !meta.stretch => (x, h.checked_mul(x)? / w),
            size => size,
        };
        if width == 0 || height == 0 || width.checked_mul(height)? >= limit {
            return None;
        }
        Some(Request {
            pixels: Some(pixels),
            cols: Some(width.div_ceil(cell.0)),
            rows: Some(height.div_ceil(cell.1)),
            ..Default::default()
        })
    }
}

pub(super) fn fit_display(req: &mut Request, cell: (f32, f32), scale: f32) {
    let (Some(cols), Some(rows), Some(pixels)) = (req.cols, req.rows, req.pixels.as_ref()) else {
        return;
    };
    // Include the last partial cell and headroom for zoom or moving to Retina.
    let minimum = |cells: usize, units: f32| {
        (cells as f32 * units * scale.max(2.) * 1.5).ceil() as u32
    };
    if let Some((w, h, bytes)) = netcatty_ui::image_sampling::prefilter_rgba(
        pixels,
        pixels.dimensions(),
        (minimum(cols, cell.0), minimum(rows, cell.1)),
    ) {
        req.pixels = Some(image::RgbaImage::from_raw(w, h, bytes).unwrap());
    }
}

#[cfg(test)]
mod fit_tests {
    use super::*;

    #[test]
    fn only_shrink_oversized_textures_and_preserve_cell_extent() {
        let mut req = Request {
            cols: Some(8),
            rows: Some(4),
            pixels: Some(image::RgbaImage::new(1024, 1024)),
            ..Default::default()
        };
        fit_display(&mut req, (8., 16.), 2.);
        assert_eq!(req.pixels.as_ref().unwrap().dimensions(), (256, 256));
        assert_eq!((req.cols, req.rows), (Some(8), Some(4)));
        fit_display(&mut req, (8., 16.), 2.);
        assert_eq!(req.pixels.unwrap().dimensions(), (256, 256));
    }
}
