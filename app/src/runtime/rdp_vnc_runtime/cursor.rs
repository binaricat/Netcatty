//! The cursor is local to a live view and never part of a recorded surface.
use super::*;
use netcatty_transport::types::VncCursor;

#[derive(Debug)]
pub(crate) struct DesktopCursor {
    pub hotspot_x: u16,
    pub hotspot_y: u16,
    pub width: u16,
    pub height: u16,
    // An explicitly empty shape is distinct from never receiving a shape.
    pub image: Option<Arc<RenderImage>>,
}

impl DesktopCursor {
    pub(super) fn new(cursor: &VncCursor) -> Self {
        let mut bgra = cursor.rgba.to_vec();
        for pixel in bgra.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        let image = if cursor.width == 0 || cursor.height == 0 {
            None
        } else {
            RgbaImage::from_raw(cursor.width.into(), cursor.height.into(), bgra)
                .map(|pixels| Arc::new(RenderImage::new(vec![Frame::new(pixels)])))
        };
        Self {
            hotspot_x: cursor.hotspot_x,
            hotspot_y: cursor.hotspot_y,
            width: cursor.width,
            height: cursor.height,
            image,
        }
    }
}
