//! Kitty direct transfers. Never interpret peer-provided payloads as files or
//! shared memory. Only numeric IDs and fixed local status strings reach the PTY.
use super::{
    decode::{base64, raster, Request},
    ImageOptions,
};
use image::RgbaImage;
use std::collections::HashMap;

pub(super) const FAILED: &str = "EINVAL:image rendering failed";
pub(super) const OK: &str = "OK";

#[derive(Clone, Copy)]
pub(super) struct Reply {
    id: Option<u32>,
    placement: Option<u32>,
    quiet: u8,
}
impl Reply {
    pub fn encode(self, message: &'static str) -> Option<String> {
        let id = self.id?;
        if self.quiet >= 2 || self.quiet == 1 && message == OK {
            return None;
        }
        let placement = self
            .placement
            .filter(|&p| p != 0)
            .map(|p| format!(",p={p}"))
            .unwrap_or_default();
        Some(format!("\x1b_Gi={id}{placement};{message}\x1b\\"))
    }
}

fn option<'a>(s: &'a str, key: &str) -> Option<&'a str> {
    s.split(',')
        .filter_map(|v| v.split_once('='))
        .find_map(|(k, v)| (k == key).then_some(v))
}

#[derive(Default)]
pub(super) struct Transfers {
    pending: HashMap<u32, (String, Vec<u8>)>,
    last: Option<u32>,
}

impl Transfers {
    pub fn decode(&mut self, data: &[u8], options: ImageOptions, limit: usize) -> Option<Request> {
        let split = data.iter().position(|&v| v == b';').unwrap_or(data.len());
        if split > 4096 {
            *self = Self::default();
            return None;
        }
        let header = std::str::from_utf8(&data[..split]).ok()?;
        let id = option(header, "i").and_then(|s| s.parse::<u32>().ok());
        let has_payload = split < data.len();
        if option(header, "a") == Some("d") && !(id.is_some() && option(header, "I").is_some()) {
            let selector = option(header, "d").unwrap_or("a");
            let id = match selector {
                "a" | "A" => {
                    *self = Self::default();
                    None
                }
                "i" | "I" => {
                    let id = id?;
                    self.pending.remove(&id);
                    if self.last == Some(id) {
                        self.last = None;
                    }
                    Some(id)
                }
                _ => return None,
            };
            return Some(Request {
                id,
                delete: true,
                ..Default::default()
            });
        }
        if !has_payload || (id.is_some() && option(header, "I").is_some()) {
            return command(header, &[], has_payload, limit);
        }
        let body = &data[split + 1..];
        let more = option(header, "m") == Some("1");
        let key = id.or(self.last).unwrap_or(0);
        let pending = self.pending.remove(&key);
        if self.last == Some(key) {
            self.last = None;
        }
        let (first, mut encoded) = pending.unwrap_or_else(|| (header.to_owned(), Vec::new()));
        // Interleaved IDs share a single session budget. Also cap header-only entries.
        let used: usize = self.pending.values().map(|(_, v)| v.len()).sum();
        if used + encoded.len() + body.len() > options.sequence_mb.clamp(1, 64) * 1024 * 1024 {
            return None;
        }
        encoded.extend_from_slice(body);
        if more {
            if self.pending.len() < 32 && !encoded.is_empty() {
                self.pending.insert(key, (first, encoded));
                self.last = Some(key);
            }
            return None;
        }
        command(&first, &encoded, true, limit)
    }
}

fn command(header: &str, encoded: &[u8], has_payload: bool, limit: usize) -> Option<Request> {
    let get = |key| option(header, key);
    let action = get("a").unwrap_or("t");
    let id = get("i").and_then(|v| v.parse::<u32>().ok());
    let reply = Reply {
        id: id.or_else(|| (action == "q").then_some(0)),
        placement: None,
        quiet: get("q").and_then(|v| v.parse().ok()).unwrap_or(0),
    };
    let done = |message| {
        Some(Request {
            reply: Some(reply),
            status: Some(message),
            ..Default::default()
        })
    };
    if id.is_some() && get("I").is_some() {
        return done("EINVAL:cannot specify both i and I keys");
    }
    let number = |key| get(key).map_or(0, |v| v.parse::<i64>().unwrap_or(i64::MAX));
    let placement = super::placement::Placement {
        x: number("x"),
        y: number("y"),
        w: number("w"),
        h: number("h"),
        offset_x: number("X"),
        offset_y: number("Y"),
    };
    let mut req = Request {
        placement: Some(placement),
        id,
        cols: get("c").map(|v| v.parse().unwrap_or(usize::MAX)),
        rows: get("r").map(|v| v.parse().unwrap_or(usize::MAX)),
        no_move: get("C") == Some("1"),
        reply: Some(reply),
        ..Default::default()
    };
    match action {
        "p" => {
            id?;
            req.reply = Some(Reply {
                placement: get("p").and_then(|v| v.parse().ok()),
                ..reply
            });
            return Some(req);
        }
        "q" if !has_payload => return done(OK),
        "q" => {}
        "t" | "T" if has_payload => req.store_only = action == "t",
        _ => return done("EINVAL:unsupported action"),
    }
    if get("t").unwrap_or("d") != "d" {
        return done("EINVAL:unsupported transmission medium");
    }
    let Some(bytes) = base64(encoded) else {
        return done("EINVAL:invalid base64 data");
    };
    let format = get("f").unwrap_or("32");
    let w = get("s")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or_default();
    let h = get("v")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or_default();
    if action == "q" {
        if bytes.is_empty() || format == "100" {
            return done(OK);
        }
        if w == 0 || h == 0 {
            return done("EINVAL:width and height required for raw pixel data");
        }
        let expected = u64::from(w) * u64::from(h);
        let available = bytes.len() / if format == "32" { 4 } else { 3 };
        return done(if expected > available as u64 {
            "EINVAL:insufficient pixel data"
        } else {
            OK
        });
    }
    if bytes.is_empty() {
        return None;
    }
    let Some(pixels) = pixels(bytes, limit, get("o") == Some("z"), format, w, h) else {
        return done(FAILED);
    };
    req.pixels = Some(pixels);
    Some(req)
}

fn pixels(
    mut bytes: Vec<u8>,
    limit: usize,
    compressed: bool,
    format: &str,
    w: u32,
    h: u32,
) -> Option<RgbaImage> {
    if compressed {
        // xterm tries a zlib envelope first, then a raw DEFLATE stream.
        bytes = inflate(&bytes, limit * 4, true).or_else(|| inflate(&bytes, limit * 4, false))?;
    }
    if format == "100" {
        return raster(&bytes, limit, true);
    }
    if w == 0 || h == 0 || w > 8192 || h > 8192 || w as usize * h as usize > limit {
        return None;
    }
    let channels = match format {
        "32" => 4,
        "24" => 3,
        _ => return None,
    };
    let needed = w as usize * h as usize * channels;
    if bytes.len() < needed {
        return None;
    }
    // Only the declared raster is visible, even with padded pixel data.
    bytes.truncate(needed);
    bytes.shrink_to_fit();
    match format {
        "32" => RgbaImage::from_raw(w, h, bytes),
        "24" => Some(
            image::DynamicImage::ImageRgb8(image::RgbImage::from_raw(w, h, bytes)?).into_rgba8(),
        ),
        _ => None,
    }
}

/// Require a single complete stream, as Chromium DecompressionStream does.
/// Read in bounded blocks so a tiny payload cannot inflate past the pixel budget.
pub(super) fn inflate(input: &[u8], budget: usize, zlib: bool) -> Option<Vec<u8>> {
    use flate2::{Decompress, FlushDecompress, Status};
    let mut decoder = Decompress::new(zlib);
    let mut block = [0; 8192];
    let mut output = Vec::new();
    loop {
        let consumed = decoder.total_in() as usize;
        let status = decoder
            .decompress(&input[consumed..], &mut block, FlushDecompress::None)
            .ok()?;
        let produced = decoder.total_out() as usize - output.len();
        if produced > budget - output.len() {
            return None;
        }
        output.extend_from_slice(&block[..produced]);
        if status == Status::StreamEnd {
            return (decoder.total_in() as usize == input.len()).then_some(output);
        }
        if produced == 0 && decoder.total_in() as usize == consumed {
            return None;
        }
    }
}
