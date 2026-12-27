//! ImageAddon capability, geometry, and DEC graphics controls. These share
//! the terminal's incremental VTE parser so plain text cannot trigger a reply.
use super::ImageOptions;
use vte::Params;

const COLORS: usize = super::sixel::REGISTER_COUNT;

#[derive(Default)]
pub(in crate::engine) struct Reports {
    options: Option<ImageOptions>,
    cell: (f32, f32),
    grid: (usize, usize),
    limit: Option<usize>,
    pub(super) display_mode: bool,
    pub(super) reset_decoder: bool,
    pub(super) reset_storage: bool,
}

impl Reports {
    pub(super) fn configure(
        &mut self,
        options: ImageOptions,
        cell: (f32, f32),
        grid: (usize, usize),
    ) {
        self.options = Some(options);
        self.cell = cell;
        self.grid = grid;
    }

    pub(super) fn colors(&self) -> usize {
        self.limit.unwrap_or(COLORS)
    }

    pub(in crate::engine) fn reset(&mut self) {
        if self.options.is_some() {
            self.display_mode = false;
            self.limit = None;
            self.reset_decoder = true;
            self.reset_storage = true;
        }
    }

    pub(in crate::engine) fn control(
        &mut self,
        params: &Params,
        intermediates: &[u8],
        instruction: char,
    ) -> Option<String> {
        let options = self.options?;
        let mut values = params.iter();
        let first = *values.next()?.first()?;
        let second = values.next().and_then(|v| v.first().copied());
        let (cols, rows) = self.grid;
        let (cw, ch) = self.cell;
        let w = cols as f64 * f64::from(cw);
        let h = rows as f64 * f64::from(ch);
        match (intermediates, instruction) {
            (b"", 'c') if first == 0 => Some(
                if options.sixel {
                    "\x1b[?62;4;9;22c"
                } else {
                    "\x1b[?1;2c"
                }
                .into(),
            ),
            (b"", 't') => match first {
                14 if second != Some(2) => Some(format!("\x1b[4;{};{}t", h.round(), w.round())),
                16 => Some(format!("\x1b[6;{};{}t", ch.round(), cw.round())),
                18 => Some(format!("\x1b[8;{rows};{cols}t")),
                _ => None,
            },
            (b"!", 'p') => {
                self.reset();
                None
            }
            (b"?", 'h' | 'l') => {
                if params.iter().any(|v| v == [80]) {
                    self.display_mode = instruction == 'h';
                }
                None
            }
            (b"?", 'S') => {
                let action = second?;
                let payload = match (first, action) {
                    (1, 1) => format!("0;{}", self.colors()),
                    (1, 2) => {
                        self.limit = None;
                        self.reset_decoder = true;
                        format!("0;{COLORS}")
                    }
                    (1, 3) => match values.next() {
                        // Zero would leave the SIXEL register lookup dividing by zero.
                        Some([n]) if (1..=COLORS).contains(&usize::from(*n)) => {
                            self.limit = Some(usize::from(*n));
                            format!("0;{n}")
                        }
                        _ => "2".into(),
                    },
                    (1, 4) => format!("0;{COLORS}"),
                    (2, 1 | 4) => {
                        let limit = (options.megapixels.clamp(1, 64) * 1024 * 1024) as f64;
                        if action == 1 && w * h < limit {
                            format!("0;{};{}", w.round(), h.round())
                        } else {
                            let edge = limit.sqrt().floor() as usize;
                            format!("0;{edge};{edge}")
                        }
                    }
                    (1 | 2, _) => "2".into(),
                    _ => "1".into(),
                };
                Some(format!("\x1b[?{first};{payload}S"))
            }
            _ => None,
        }
    }
}
