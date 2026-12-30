//! Write-only, worker-local vector drawing. Pixels and font outlines exist
//! only during conversion. Returned buffers count against the JS heap limit.
use image::{
    ExtendedColorType, ImageEncoder,
    codecs::png::{CompressionType, FilterType, PngEncoder},
};
use rquickjs::{ArrayBuffer, Ctx, Exception, Function, Result};
use serde::Deserialize;
use std::{
    io::Cursor,
    sync::OnceLock,
    time::{Duration, Instant},
};
use tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, Point, Rect,
    SpreadMode, Stroke, StrokeDash, Transform,
};

mod text;

type Checked<T> = std::result::Result<T, &'static str>;
type Fonts = (&'static [u8], &'static [u8]);
static FONTS: OnceLock<Fonts> = OnceLock::new();

/// Borrow only the application's built-in, immutable fonts. There is no
/// font resolver, URL, filesystem, image import, or window access here.
pub fn register_canvas_fonts(ui: &'static [u8], fallback: &'static [u8]) {
    let _ = FONTS.set((ui, fallback));
}

const LIMIT: &str = "Drawing exceeds export limits";
const INVALID: &str = "Invalid canvas command";
const MAX_PIXELS: u32 = 4 * 1024 * 1024;
const MAX_PNG: usize = 1024 * 1024;

// Internal deferred calls, never a host RPC. Treat even the output of the
// JS shim as untrusted (e.g. a modified Object.prototype.toJSON).
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Command {
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: u32,
    },
    Path {
        points: Vec<f32>,
        width: Option<f32>,
        dash: Option<[f32; 2]>,
        gradient: Option<Gradient>,
        color: u32,
    },
    Circle {
        x: f32,
        y: f32,
        r: f32,
        color: u32,
    },
    Text {
        x: f32,
        y: f32,
        #[serde(default)]
        angle: f32,
        align: Align,
        size: f32,
        text: String,
        color: u32,
    },
}
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Align {
    #[serde(alias = "start")]
    Left,
    Center,
    #[serde(alias = "end")]
    Right,
}

fn paint(color: u32) -> Paint<'static> {
    let mut paint = Paint::default();
    let [r, g, b, a] = color.to_be_bytes();
    paint.set_color_rgba8(r, g, b, a);
    paint
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Gradient {
    top: f32,
    bottom: f32,
    end: u32,
}

impl Gradient {
    fn paint(self, start: u32) -> Checked<Paint<'static>> {
        position(self.top, self.bottom)?;
        if self.top >= self.bottom {
            return Err(INVALID);
        }
        let stop = |t, color: u32| {
            let [r, g, b, a] = color.to_be_bytes();
            GradientStop::new(t, Color::from_rgba8(r, g, b, a))
        };
        let shader = LinearGradient::new(
            Point::from_xy(0., self.top),
            Point::from_xy(0., self.bottom),
            vec![stop(0., start), stop(1., self.end)],
            SpreadMode::Pad,
            Transform::identity(),
        )
        .ok_or(INVALID)?;
        Ok(Paint {
            shader,
            ..Default::default()
        })
    }
}

struct Budget {
    segments: usize,
    deadline: Instant,
    coords: usize,
    chars: usize,
    coverage: f32,
    edges: f32,
}
impl Budget {
    fn dash(&mut self, points: &[f32], pattern: [f32; 2]) -> Checked<StrokeDash> {
        // JS scales its 1..1024 logical lengths by 0.25..4 before sending.
        if points.len() != 4 || !pattern.iter().all(|n| (0.25..=4096.).contains(n)) {
            return Err(INVALID);
        }
        let dx = f64::from(points[2]) - f64::from(points[0]);
        let dy = f64::from(points[3]) - f64::from(points[1]);
        let period = f64::from(pattern[0]) + f64::from(pattern[1]);
        let n = (dx.hypot(dy) / period).ceil() as usize;
        if n > 2048 || self.segments + n > 16384 {
            return Err(LIMIT);
        }
        self.segments += n;
        StrokeDash::new(pattern.to_vec(), 0.).ok_or(INVALID)
    }

    fn charge(&mut self, coords: usize, coverage: f32, edges: f32) -> Checked<()> {
        self.coords += coords;
        self.coverage += coverage;
        self.edges += edges;
        if self.coords > 65536
            || self.chars > 4096
            || self.coverage > 32_000_000.0
            || self.edges > 2_000_000.0
            || Instant::now() > self.deadline
        {
            return Err(LIMIT);
        }
        Ok(())
    }
}

fn position(x: f32, y: f32) -> Checked<()> {
    if x.abs() <= 16384.0 && y.abs() <= 16384.0 {
        Ok(())
    } else {
        Err(INVALID)
    }
}

fn draw(pixmap: &mut Pixmap, commands: Vec<Command>) -> Checked<()> {
    let mut budget = Budget {
        deadline: Instant::now() + Duration::from_millis(1200),
        segments: 0,
        coords: 0,
        chars: 0,
        coverage: 0.,
        edges: 0.,
    };
    let mut fonts = None;
    for command in commands {
        match command {
            Command::Rect { x, y, w, h, color } => {
                position(x, y)?;
                if !(0.0..=4096.0).contains(&w) || !(0.0..=4096.0).contains(&h) {
                    return Err(INVALID);
                }
                budget.charge(4, w * h, 0.)?;
                if w == 0. || h == 0. {
                    continue;
                }
                if x == 0.
                    && y == 0.
                    && w == pixmap.width() as f32
                    && h == pixmap.height() as f32
                    && color & 255 == 255
                {
                    let [r, g, b, a] = color.to_be_bytes();
                    pixmap.fill(tiny_skia::Color::from_rgba8(r, g, b, a));
                } else {
                    let rect = Rect::from_xywh(x, y, w, h).ok_or(INVALID)?;
                    pixmap.fill_rect(rect, &paint(color), Transform::identity(), None);
                }
            }
            Command::Circle { x, y, r, color } => {
                position(x, y)?;
                if !(0.0625..=256.).contains(&r) {
                    return Err(INVALID);
                }
                budget.charge(2, 4. * r * r, 8. * r)?;
                let circle = PathBuilder::from_circle(x, y, r).ok_or(INVALID)?;
                pixmap.fill_path(
                    &circle,
                    &paint(color),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            Command::Path {
                points,
                width,
                color,
                dash,
                gradient,
            } => {
                if (dash.is_some() && width.is_none()) || (gradient.is_some() && width.is_some()) {
                    return Err(INVALID);
                }
                let min = if width.is_some() { 4 } else { 6 };
                if !(min..=4096).contains(&points.len())
                    || points.len() % 2 != 0
                    || width.is_some_and(|w| !(0.0625..=256.).contains(&w))
                {
                    return Err(INVALID);
                }
                let mut pb = PathBuilder::new();
                let (mut x, mut y) = (points[0], points[1]);
                position(x, y)?;
                pb.move_to(x, y);
                let mut length = 0.;
                for p in points[2..].chunks_exact(2) {
                    position(p[0], p[1])?;
                    length += (p[0] - x).abs() + (p[1] - y).abs();
                    (x, y) = (p[0], p[1]);
                    pb.line_to(x, y);
                }
                if width.is_none() {
                    length += (points[0] - x).abs() + (points[1] - y).abs();
                    pb.close();
                }
                let path = pb.finish().ok_or(INVALID)?;
                if let Some(width) = width {
                    budget.charge(points.len(), length * (width + 2.), length)?;
                    let stroke = Stroke {
                        width,
                        dash: dash.map(|d| budget.dash(&points, d)).transpose()?,
                        ..Default::default()
                    };
                    pixmap.stroke_path(&path, &paint(color), &stroke, Transform::identity(), None);
                } else {
                    let rect = path.bounds();
                    budget.charge(points.len(), rect.width() * rect.height(), length)?;
                    let fill = match gradient {
                        Some(g) => g.paint(color)?,
                        None => paint(color),
                    };
                    pixmap.fill_path(&path, &fill, FillRule::Winding, Transform::identity(), None);
                }
            }
            Command::Text {
                x,
                y,
                size,
                align,
                angle,
                text,
                color,
            } => {
                position(x, y)?;
                if !(0.25..=128.).contains(&size)
                    || !(-180.0..=180.).contains(&angle)
                    || text.len() > 4096
                {
                    return Err(INVALID);
                }
                let count = text.chars().count();
                if count > 1024 {
                    return Err(LIMIT);
                }
                budget.chars += count;
                budget.charge(0, count as f32 * size * size, 0.)?;
                if fonts.is_none() {
                    fonts = Some(text::faces()?)
                }
                let pair = fonts.as_ref().ok_or(INVALID)?;
                text::draw(
                    pixmap,
                    pair,
                    &text,
                    (x, y, angle),
                    size,
                    align,
                    &paint(color),
                )?;
            }
        }
    }
    Ok(())
}

fn png(width: u32, height: u32, queue: &[u8]) -> Checked<Vec<u8>> {
    if !(1..=4096).contains(&width)
        || !(1..=4096).contains(&height)
        || width * height > MAX_PIXELS
        || queue.len() > 1536 * 1024
    {
        return Err(LIMIT);
    }
    let commands: Vec<Command> = serde_json::from_slice(queue).map_err(|_| INVALID)?;
    if commands.len() > 4096 {
        return Err(LIMIT);
    }
    let mut pixels = Pixmap::new(width, height).ok_or(LIMIT)?;
    draw(&mut pixels, commands)?;
    // Demultiply in place; avoid keeping a second full-size pixel buffer.
    let rgba = pixels.take_demultiplied();
    let mut bytes = vec![0; MAX_PNG];
    let mut writer = Cursor::new(bytes.as_mut_slice());
    PngEncoder::new_with_quality(&mut writer, CompressionType::Fast, FilterType::Adaptive)
        .write_image(&rgba, width, height, ExtendedColorType::Rgba8)
        .map_err(|_| LIMIT)?;
    let written = writer.position() as usize;
    bytes.truncate(written);
    Ok(bytes)
}

fn convert<'js>(
    ctx: Ctx<'js>,
    width: u32,
    height: u32,
    queue: rquickjs::String<'js>,
) -> Result<ArrayBuffer<'js>> {
    let queue = queue.to_cstring()?;
    let bytes =
        png(width, height, queue.as_bytes()).map_err(|e| Exception::throw_range(&ctx, e))?;
    ArrayBuffer::new_copy(ctx, bytes)
}

pub(super) fn install<'js>(ctx: &Ctx<'js>, interrupted: impl Fn() -> bool + 'static) -> Result<()> {
    let init: Function = ctx.eval(include_str!("canvas.js"))?;
    // A plugin can repeatedly call a native function before the next
    // interpreter interrupt. Charge each conversion to the same turn.
    let render = Function::new(
        ctx.clone(),
        move |ctx: Ctx<'js>, w: u32, h: u32, q: rquickjs::String<'js>| {
            if interrupted() {
                return Err(Exception::throw_range(
                    &ctx,
                    "Canvas conversion interrupted",
                ));
            }
            convert(ctx, w, h, q)
        },
    )?;
    init.call((render,))
}

#[cfg(test)]
mod tests;
