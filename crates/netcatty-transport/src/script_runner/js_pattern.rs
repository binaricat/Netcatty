//! ECMAScript matching for terminal waits and output triggers. QuickJS handles
//! never cross threads or survive in the shared session buffer.
use super::*;
use rquickjs::{Context, Function, Runtime};
use std::cell::Cell;
use std::rc::Rc;

struct Matcher {
    ctx: Context,
    deadline: Rc<Cell<Instant>>,
}

thread_local! {
    static MATCHER: Result<Matcher, String> = Matcher::new();
}

impl Matcher {
    fn new() -> Result<Self, String> {
        let runtime = Runtime::new().map_err(|e| e.to_string())?;
        runtime.set_memory_limit(32 << 20);
        runtime.set_max_stack_size(384 << 10);
        let deadline = Rc::new(Cell::new(Instant::now() + Duration::from_secs(1)));
        let limit = deadline.clone();
        runtime.set_interrupt_handler(Some(Box::new(move || Instant::now() > limit.get())));
        let ctx = Context::full(&runtime).map_err(|e| e.to_string())?;
        ctx.with(|cx| {
            cx.eval::<(), _>(
                r#"
            const cache = new Map();
            function scan(source, flags, text, minimum) {
                const key = JSON.stringify([source, flags]);
                let re = cache.get(key);
                if (!re) {
                    re = new RegExp(source, flags);
                    if (cache.size >= 64) cache.clear();
                    cache.set(key, re);
                }
                if (text == null) return null;
                for (let offset = 0; offset <= text.length;) {
                    re.lastIndex = 0;
                    const match = re.exec(text.slice(offset));
                    if (!match) return null;
                    const start = offset + match.index;
                    const end = start + match[0].length;
                    if (end > minimum) return [start, end];
                    offset = Math.max(start + 1, end);
                }
                return null;
            }
        "#,
            )
        })
        .map_err(|e| e.to_string())?;
        Ok(Self { ctx, deadline })
    }
}

pub(super) struct JsPattern {
    source: String,
    flags: String,
}

impl JsPattern {
    pub(super) fn trigger(source: &str) -> Result<Self, String> {
        Self::compile(source, "")
    }

    pub(super) fn wait(pattern: &str) -> Result<Self, String> {
        // RegExp.toString() escapes embedded slashes; the final slash
        // separates flags. Raw host-side patterns need no delimiter.
        let (source, flags) = pattern
            .strip_prefix('/')
            .and_then(|p| p.rsplit_once('/'))
            .unwrap_or((pattern, ""));
        Self::compile(source, flags)
    }

    fn compile(source: &str, flags: &str) -> Result<Self, String> {
        let pattern = Self {
            source: source.into(),
            flags: flags.into(),
        };
        pattern.scan(None, -1)?;
        Ok(pattern)
    }

    fn scan(&self, text: Option<&str>, minimum: i32) -> Result<Option<Vec<usize>>, String> {
        MATCHER.with(|slot| {
            let matcher = slot.as_ref().map_err(Clone::clone)?;
            matcher
                .deadline
                .set(Instant::now() + Duration::from_millis(100));
            matcher.ctx.with(|cx| {
                let scan: Function = cx.globals().get("scan").map_err(|e| e.to_string())?;
                scan.call((self.source.as_str(), self.flags.as_str(), text, minimum))
                    .map_err(|e| rquickjs::CaughtError::from_error(&cx, e).to_string())
            })
        })
    }

    pub(super) fn find(
        &self,
        text: &str,
        after: Option<usize>,
    ) -> Result<Option<(usize, usize)>, TransportError> {
        let minimum = after
            .map(|byte| text[..byte.min(text.len())].encode_utf16().count() as i32)
            .unwrap_or(-1);
        let Some(hit) = self
            .scan(Some(text), minimum)
            .map_err(|e| TransportError::Protocol(format!("script regex failed: {e}")))?
        else {
            return Ok(None);
        };
        // JS offsets are UTF-16 units. Never advance a Rust cursor into a
        // multibyte character, even for a non-Unicode regexp matching half a pair.
        if text.is_ascii() {
            return Ok(Some((hit[0], hit[1])));
        }
        let mut units = 0;
        let mut start = 0;
        for (byte, ch) in text.char_indices() {
            if units <= hit[0] {
                start = byte;
            }
            if units >= hit[1] {
                return Ok(Some((start, byte)));
            }
            units += ch.len_utf16();
        }
        if hit[0] == units {
            start = text.len();
        }
        Ok(Some((start, text.len())))
    }
}
