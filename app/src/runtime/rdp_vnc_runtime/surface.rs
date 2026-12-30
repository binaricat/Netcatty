//! Each session has one writer. Readers share immutable tiles. Never hold the
//! session registry lock while converting pixels or building an image.
use super::{Arc, Frame, RenderImage, RgbaFrame, RgbaImage};
use netcatty_rdp_core::swap_red_blue;
mod presentation;
pub(super) use presentation::{Presenter, Update};

const EDGE: u32 = 256;

#[derive(Debug, Clone)]
pub(crate) struct Tile {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub image: Arc<RenderImage>,
}

#[derive(Debug)]
pub(crate) struct DesktopSurface {
    pub width: u32,
    pub height: u32,
    pub tiles: Vec<Tile>,
}

fn image(w: u32, h: u32, data: Vec<u8>) -> Arc<RenderImage> {
    let pixels = RgbaImage::from_raw(w, h, data).expect("complete desktop tile");
    Arc::new(RenderImage::new(vec![Frame::new(pixels)]))
}

// Linear filtering on a HiDPI window samples up to half a texel beyond the
// image. Replicate the edge inside the atlas so it never samples a neighbour.
fn tile_image(w: u32, h: u32, mut data: Vec<u8>) -> Arc<RenderImage> {
    let stride = ((w + 2) * 4) as usize;
    let bottom = (h as usize + 1) * stride;
    for row in data[stride..bottom].chunks_exact_mut(stride) {
        row.copy_within(4..8, 0);
        row.copy_within(stride - 8..stride - 4, stride - 4);
    }
    data.copy_within(stride..stride * 2, 0);
    data.copy_within(bottom - stride..bottom, bottom);
    image(w + 2, h + 2, data)
}

// Read the immutable, padded BGRA tiles directly for the small history poster.
// Avoid flattening and then copying an entire HiDPI desktop on the UI thread.
impl image::GenericImageView for DesktopSurface {
    type Pixel = image::Rgba<u8>;

    fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    fn get_pixel(&self, x: u32, y: u32) -> Self::Pixel {
        assert!(x < self.width && y < self.height);
        let index = (y / EDGE) * self.width.div_ceil(EDGE) + x / EDGE;
        let tile = &self.tiles[index as usize];
        let bytes = tile.image.as_bytes(0).expect("single-frame desktop tile");
        let offset = (((y - tile.y + 1) * (tile.w + 2) + x - tile.x + 1) * 4) as usize;
        let [b, g, r, a] = bytes[offset..offset + 4].try_into().unwrap();
        image::Rgba([r, g, b, a])
    }
}

impl DesktopSurface {
    // Only explicit captures and recording need a contiguous buffer.
    fn flatten(&self, rgba: bool) -> Vec<u8> {
        let mut out = vec![0; (self.width * self.height * 4) as usize];
        self.copy_pixels(&mut out, rgba);
        out
    }

    pub(super) fn copy_recording_frame(&self, target: &mut RgbaImage) -> bool {
        if target.dimensions() != (self.width, self.height) {
            return false;
        }
        self.copy_pixels(target.as_mut(), true);
        true
    }

    fn copy_pixels(&self, out: &mut [u8], rgba: bool) {
        for t in &self.tiles {
            let bytes = t.image.as_bytes(0).unwrap();
            let stride = (t.w as usize + 2) * 4;
            for (row, padded) in bytes
                .chunks_exact(stride)
                .skip(1)
                .take(t.h as usize)
                .enumerate()
            {
                let src = &padded[4..stride - 4];
                let start = ((t.y as usize + row) * self.width as usize + t.x as usize) * 4;
                let dst = &mut out[start..start + src.len()];
                if rgba {
                    swap_red_blue(src, dst);
                } else {
                    dst.copy_from_slice(src);
                }
            }
        }
    }
    pub(crate) fn capture(&self) -> Arc<RenderImage> {
        image(self.width, self.height, self.flatten(false))
    }
    pub(super) fn recording_frame(&self) -> RgbaImage {
        RgbaImage::from_raw(self.width, self.height, self.flatten(true)).unwrap()
    }
}

#[derive(Default)]
pub(super) struct Compositor {
    width: u32,
    height: u32,
    last: Option<Arc<DesktopSurface>>,
    dirty: Vec<Option<Vec<u8>>>,
}

fn black(w: u32, h: u32) -> Vec<u8> {
    [0, 0, 0, 255].repeat(((w + 2) * (h + 2)) as usize)
}

impl Compositor {
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(super) fn apply(&mut self, f: &RgbaFrame) -> bool {
        let (width, height) = (f.width, f.height);
        let (x, y, w, h) = f.dirty_rect.unwrap_or((0, 0, width, height));
        if width > u16::MAX.into()
            || height > u16::MAX.into()
            || u64::from(width) * u64::from(height) > 64 * 1024 * 1024
            || w == 0
            || h == 0
            || w > width
            || h > height
            || x > width - w
            || y > height - h
            || f.pixels.len() != (w * h * 4) as usize
        {
            return false;
        }
        let cols = width.div_ceil(EDGE);
        if (width, height) != (self.width, self.height) {
            self.reset();
            self.width = width;
            self.height = height;
            self.dirty
                .resize((cols * height.div_ceil(EDGE)) as usize, None);
        }
        for row in y / EDGE..=(y + h - 1) / EDGE {
            for col in x / EDGE..=(x + w - 1) / EDGE {
                let idx = (row * cols + col) as usize;
                let (tx, ty) = (col * EDGE, row * EDGE);
                let (tw, th) = (EDGE.min(width - tx), EDGE.min(height - ty));
                let (left, top) = (tx.max(x), ty.max(y));
                let (right, bottom) = ((tx + tw).min(x + w), (ty + th).min(y + h));
                let dst = self.dirty[idx].get_or_insert_with(|| {
                    if right - left == tw && bottom - top == th {
                        vec![0; ((tw + 2) * (th + 2) * 4) as usize]
                    } else if let Some(last) = &self.last {
                        last.tiles[idx].image.as_bytes(0).unwrap().to_vec()
                    } else {
                        black(tw, th)
                    }
                });
                let len = ((right - left) * 4) as usize;
                for line in top..bottom {
                    let s = (((line - y) * w + left - x) * 4) as usize;
                    let d = (((line - ty + 1) * (tw + 2) + left - tx + 1) * 4) as usize;
                    swap_red_blue(&f.pixels[s..s + len], &mut dst[d..d + len]);
                }
            }
        }
        true
    }

    pub(super) fn publish(&mut self) -> Arc<DesktopSurface> {
        let cols = self.width.div_ceil(EDGE);
        let tiles = self
            .dirty
            .iter_mut()
            .enumerate()
            .map(|(idx, slot)| {
                if slot.is_none() {
                    if let Some(prev) = &self.last {
                        return prev.tiles[idx].clone();
                    }
                }
                let (x, y) = (idx as u32 % cols * EDGE, idx as u32 / cols * EDGE);
                let (w, h) = (EDGE.min(self.width - x), EDGE.min(self.height - y));
                Tile {
                    x,
                    y,
                    w,
                    h,
                    image: tile_image(w, h, slot.take().unwrap_or_else(|| black(w, h))),
                }
            })
            .collect();
        let frame = Arc::new(DesktopSurface {
            width: self.width,
            height: self.height,
            tiles,
        });
        self.last = Some(frame.clone());
        frame
    }
}

#[cfg(test)]
mod thumbnail_tests {
    use super::*;

    #[test]
    fn thumbnail_matches_contiguous_frame_across_partial_tiles() {
        let mut compositor = Compositor::default();
        let pixels = (0..257 * 513).flat_map(|i| [i as u8, (i / 257) as u8, 77, 255]).collect::<Vec<_>>();
        assert!(compositor.apply(&RgbaFrame {
            width: 257,
            height: 513,
            dirty_rect: None,
            pixels: pixels.into(),
            jpeg_passthrough: None,
        }));
        let surface = compositor.publish();
        let mut target = RgbaImage::new(257, 513);
        let buffer = target.as_ptr();
        assert!(surface.copy_recording_frame(&mut target));
        assert_eq!(buffer, target.as_ptr());
        assert_eq!(target, surface.recording_frame());
        let mut resized = RgbaImage::new(513, 257);
        assert!(!surface.copy_recording_frame(&mut resized));
        assert!(resized.as_raw().iter().all(|&byte| byte == 0));
        let thumbnail = super::super::recording::thumbnail;
        assert_eq!(
            thumbnail(surface.as_ref()).unwrap(),
            super::super::recording::thumbnail(&surface.recording_frame()).unwrap(),
        );
    }
}
