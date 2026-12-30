//! Local-only Readline repaint handling, matching terminalUserPaste.ts.
use super::*;

const WINDOW: Duration = Duration::from_secs(4);
const MAX_BYTES: usize = 128 * 1024;
const START: &str = "\x1b[7m";
const END: &str = "\x1b[27m";

pub(super) struct Echo {
    fragments: Vec<String>,
    expires: Instant,
    in_region: bool,
}

fn plain(text: &str) -> String {
    crate::interrupt_parsing::strip_ansi(text)
        .replace('\r', "\n")
        .replace(|c: char| c != '\n' && (c < ' ' || c == '\x7f'), "")
}

fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .map(str::trim)
        .filter(|s| s.encode_utf16().take(6).count() == 6)
}

impl TerminalSessionEntity {
    pub(super) fn prepare_paste_echo(
        &mut self,
        text: &str,
        sensitive: bool,
        cx: &mut Context<Self>,
    ) {
        self.paste_echo_timer = None;
        self.engine.inner.lock().paste_echo = None;
        if sensitive || text.len() > MAX_BYTES || text.encode_utf16().take(200).count() < 200 {
            return;
        }
        let (cols, rows) = self.engine.dimensions();
        let text = crate::input::normalize_multiline_paste_text(text);
        let height: usize = text
            .split('\n')
            .map(|line| line.encode_utf16().count().div_ceil(cols.max(1)).max(1))
            .sum();
        if height < rows.saturating_sub(1) {
            return;
        }
        let fragments: Vec<_> = lines(&plain(&text)).take(512).map(str::to_owned).collect();
        if fragments.is_empty() {
            return;
        }
        let expires = Instant::now() + WINDOW;
        self.engine.inner.lock().paste_echo = Some(Echo {
            fragments,
            expires,
            in_region: false,
        });
        // Release even if no further output arrives. A newer paste drops this task.
        let timer = cx.background_executor().timer(WINDOW);
        self.paste_echo_timer = Some(cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |session, _| {
                let mut inner = session.engine.inner.lock();
                if inner
                    .paste_echo
                    .as_ref()
                    .is_some_and(|echo| echo.expires == expires)
                {
                    inner.paste_echo = None;
                }
            });
        }));
    }
}

impl Echo {
    pub(super) fn prepare(&mut self, bytes: &[u8]) -> (Option<Vec<u8>>, bool) {
        if Instant::now() >= self.expires || bytes.len() > MAX_BYTES {
            self.in_region = false;
            return (None, false);
        }
        // Avoid rewriting string-control payloads, binary output or an
        // incomplete UTF-8 character as though it were a Readline repaint.
        if bytes
            .windows(2)
            .any(|s| matches!(s, [0x1b, b']' | b'P' | b'_' | b'^' | b'X']))
        {
            self.in_region = false;
            return (None, false);
        }
        let Ok(text) = std::str::from_utf8(bytes) else {
            self.in_region = false;
            return (None, false);
        };
        let mut budget = 1024 * 1024usize;
        let mut matches = |data: &str| {
            for line in lines(&plain(data)) {
                for fragment in &self.fragments {
                    budget = budget.saturating_sub(line.len() + fragment.len());
                    if budget == 0 {
                        return false;
                    }
                    if fragment.contains(line) || line.contains(fragment) {
                        return true;
                    }
                }
            }
            false
        };
        let mut remaining = text;
        let mut out = String::new();
        let mut matched = false;
        while !remaining.is_empty() {
            if self.in_region {
                matched = true;
                if let Some((chunk, rest)) = remaining.split_once(END) {
                    out.push_str(chunk);
                    remaining = rest;
                    self.in_region = false;
                    continue;
                }
                break;
            }
            let Some((prefix, body)) = remaining.split_once(START) else {
                break;
            };
            let (region, rest) = body
                .split_once(END)
                .map_or((body, None), |(s, r)| (s, Some(r)));
            out.push_str(prefix);
            if matches(region) {
                matched = true;
                out.push_str(region);
                self.in_region = rest.is_none();
            } else {
                out.push_str(START);
                out.push_str(region);
                if rest.is_some() {
                    out.push_str(END);
                }
            }
            remaining = rest.unwrap_or_default();
        }
        if matched {
            out.push_str(remaining);
            (Some(out.into_bytes()), true)
        } else {
            (
                None,
                (text.contains('\r') || text.encode_utf16().take(201).count() > 200)
                    && matches(text),
            )
        }
    }
}
