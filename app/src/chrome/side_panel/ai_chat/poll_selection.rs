use super::*;
use netcatty_transport::ai::secret_redaction::{
    redact_secrets_for_model, terminal_mask_ranges, REDACTED,
};
use serde_json::Value;
use std::{cell::RefCell, ops::Range, sync::LazyLock};

// The legacy CLI matcher misses --pwd and variants of credential flags. This
// clipboard-only veto must cover metadata too, even for a selection in output.
fn suspicious(value: &str) -> bool {
    static FLAG: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)--[\w.-]*(?:pwd|passw(?:or)?d|passphrase|token|secret|credential|(?:api|access|private)[_-]?key)[\w.-]*").unwrap()
    });
    FLAG.find_iter(value).any(|m| {
        m.as_str().to_ascii_lowercase().contains("pwd")
            || value[m.end()..].split_whitespace().next() != Some(REDACTED)
    }) || redact_secrets_for_model(value, None) != value
}

// Only slice the receipt-bound, already masked result. Offsets on screen include
// pretty-print indentation and JSON escapes, not the PTY's UTF-16 counters.
fn selected(display: &str, result: &str, range: Range<usize>) -> Option<String> {
    if range.is_empty() {
        return None;
    }
    display.get(range.clone())?;
    let safe: Value = serde_json::from_str(result).ok()?;
    let view: Value = serde_json::from_str(display).ok()?;
    let raw = view["output"].as_str()?;
    let masked = safe["output"].as_str()?;
    let pretty = serde_json::to_string_pretty(&safe).ok()?;
    // Poll snapshots are flat. Derive the field offset from its ordinal, never by
    // searching for a value (which may occur in other fields or contain a mask).
    let fields = safe.as_object()?;
    if fields
        .values()
        .any(|v| v.is_array() || v.is_object() || v.as_str().is_some_and(suspicious))
    {
        return None;
    }
    let ordinal = fields.keys().position(|k| k == "output")?;
    let prefix = pretty
        .split_inclusive('\n')
        .take(ordinal + 1)
        .map(str::len)
        .sum::<usize>()
        + "  \"output\": \"".len();
    let escaped = |s: &str| serde_json::to_string(s).ok().map(|s| s.len() - 2);
    if pretty.get(..prefix)? != display.get(..prefix)?
        || pretty.get(prefix + escaped(masked)?..)? != display.get(prefix + escaped(raw)?..)?
    {
        return None;
    }
    let mut source = prefix;
    let mut target = prefix;
    let mut start = range.start;
    let mut end = range.end;
    let mut lines = masked.split_inclusive('\n');
    for line in raw.split_inclusive('\n') {
        let safe_line = lines.next()?;
        let mut cursor = 0;
        for span in terminal_mask_ranges(line, safe_line)? {
            let plain = escaped(&line[cursor..span.start])?;
            source += plain;
            target += plain;
            let next = source + escaped(&line[span.clone()])?;
            if range.start >= next {
                start = target + REDACTED.len() + (range.start - next);
            } else if range.start >= source {
                start = target;
            }
            if range.end > source {
                end = target + REDACTED.len() + range.end.saturating_sub(next);
            }
            source = next;
            target += REDACTED.len();
            cursor = span.end;
        }
        let tail = escaped(&line[cursor..])?;
        source += tail;
        target += tail;
    }
    if lines.next().is_some() {
        return None;
    }
    Some(pretty.get(start..end)?.to_owned())
}

#[derive(Default)]
struct Selection {
    anchor: usize,
    head: usize,
    dragging: bool,
}

impl Selection {
    fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }
}

pub(super) fn render(
    text: String,
    runtime: Arc<Mutex<LiveAiPanelRuntime>>,
    session: &str,
    row: String,
    index: usize,
    labels: netcatty_ui::i18n::Messages,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let session = session.to_owned();
    let key = SharedString::from(format!("poll-selection:{session}:{row}:{index}"));
    let state = window.use_keyed_state(key.clone(), cx, |_, cx| {
        (
            cx.focus_handle(),
            Rc::new(RefCell::new(Selection::default())),
        )
    });
    let (focus, selection) = state.read(cx).clone();
    let range = selection.borrow().range();
    let highlight = (!range.is_empty() && text.get(range.clone()).is_some()).then_some((
        range,
        HighlightStyle {
            background_color: Some(rgba(0x468df55f).into()),
            ..Default::default()
        },
    ));
    let styled = StyledText::new(text).with_highlights(highlight);
    let layout = styled.layout().clone();
    // Drop the layout with the paint pass. Mouse handlers receive only numeric
    // caret positions; neither selection state nor key handlers own display text.
    let rows = Rc::new(RefCell::new(Vec::<(Pixels, Vec<(Pixels, usize)>)>::new()));
    let geometry = rows.clone();
    let measure = canvas(
        |_, _, _| (),
        move |_, _, _, _| {
            let origin = layout.bounds().origin;
            let mut y = origin.y;
            let mut offset = 0;
            let mut rows = geometry.borrow_mut();
            for line in layout.line_layouts() {
                if !line.wrap_boundaries.is_empty() {
                    rows.clear();
                    return;
                }
                let mut stops = Vec::new();
                for glyph in line.unwrapped_layout.runs.iter().flat_map(|r| &r.glyphs) {
                    stops.push((origin.x + glyph.position.x, offset + glyph.index));
                }
                stops.push((origin.x + line.width(), offset + line.len()));
                y += layout.line_height();
                rows.push((y, stops));
                offset += line.len() + 1;
            }
        },
    )
    .absolute()
    .inset_0();
    let hit = move |p: Point<Pixels>| {
        let rows = rows.borrow();
        let (_, stops) = rows
            .iter()
            .find(|(bottom, _)| p.y < *bottom)
            .or_else(|| rows.last())?;
        stops
            .iter()
            .min_by_key(|(x, _)| (*x - p.x).abs())
            .map(|(_, i)| *i)
    };
    let down = selection.clone();
    let motion = selection.clone();
    let up = selection.clone();
    let outside = selection.clone();
    let escape = selection.clone();
    let begin = hit.clone();
    let finish = hit.clone();
    div()
        .id(key)
        .relative()
        .min_w(relative(1.0))
        .cursor(CursorStyle::IBeam)
        .track_focus(&focus)
        .child(styled)
        .child(measure)
        .on_mouse_down(MouseButton::Left, move |ev, w, cx| {
            let Some(i) = begin(ev.position) else { return };
            w.focus(&focus, cx);
            *down.borrow_mut() = Selection {
                anchor: i,
                head: i,
                dragging: true,
            };
            w.refresh();
            cx.stop_propagation();
        })
        .on_mouse_move(move |ev, w, _| {
            if motion.borrow().dragging && ev.pressed_button == Some(MouseButton::Left) {
                if let Some(i) = hit(ev.position) {
                    motion.borrow_mut().head = i;
                    w.refresh();
                }
            }
        })
        .on_mouse_up(MouseButton::Left, move |ev, w, _| {
            let mut s = up.borrow_mut();
            if std::mem::take(&mut s.dragging) {
                if let Some(i) = finish(ev.position) {
                    s.head = i;
                    w.refresh();
                }
            }
        })
        .on_mouse_down_out(move |_, w, _| {
            *outside.borrow_mut() = Selection::default();
            w.refresh();
        })
        .on_action(move |_: &crate::shell::DismissOverlayAction, w, cx| {
            if escape.borrow().range().is_empty() {
                cx.propagate();
            } else {
                *escape.borrow_mut() = Selection::default();
                w.refresh();
                cx.stop_propagation();
            }
        })
        .on_action(move |_: &gpui_kit::base::input::Copy, w, cx| {
            cx.stop_propagation();
            let range = selection.borrow().range();
            if range.is_empty() {
                return;
            }
            let mut rt = runtime.lock();
            if rt.active_session_id.as_deref() != Some(&session) {
                return;
            }
            let Some(call) = rt
                .reply
                .messages
                .iter()
                .find(|m| m.id == row)
                .and_then(|m| m.tool_calls.get(index))
            else {
                return;
            };
            if !call.expanded || call.tool_name != "terminal_poll" {
                return;
            }
            let Some(result) = call.output.as_deref() else {
                return;
            };
            let Some((display, _)) = rt.reply.poll_cards.display(&session, &row, result) else {
                *selection.borrow_mut() = Selection::default();
                w.refresh();
                return;
            };
            if let Some(copy) = selected(&display, result, range) {
                if rt.reply.poll_cards.is_live(&session, &row) {
                    cx.write_to_clipboard(ClipboardItem::new_string(copy));
                }
            } else {
                *selection.borrow_mut() = Selection::default();
                rt.panel_command_note = Some(labels.text("ai.chat.pollCopyBlocked").to_owned());
                w.refresh();
            }
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{selected, REDACTED};

    #[test]
    fn poll_selection_vetoes_the_whole_card_even_for_an_unrelated_prefix() {
        for field in ["command", "error", "output"] {
            let mut card = serde_json::json!({"status":"completed", "output":"plain"});
            for value in [
                "plain --PwD 'FictionOnly42'",
                "--pwd [REDACTED]suffix",
                "--api_key sample",
            ] {
                card[field] = value.into();
                let text = serde_json::to_string_pretty(&card).unwrap();
                assert!(selected(&text, &text, 0..1).is_none());
            }
        }
    }

    #[test]
    fn poll_selection_maps_escaped_unicode_and_distinct_masks() {
        let json = |s: &str| {
            serde_json::to_string_pretty(&serde_json::json!({
                "command":"echo output", "output":s, "nextOffset":91
            }))
            .unwrap()
        };
        let display = json("树🌲 [REDACTED]\nTOKEN=\"短\\\"语\" + pwd=longer-value-42 尾\n");
        let safe = json("树🌲 [REDACTED]\nTOKEN=\"[REDACTED]\" + pwd=[REDACTED] 尾\n");
        let a = display.find('短').unwrap();
        let b = display.find("longer").unwrap();
        let c = display.find('尾').unwrap();
        let literal = display.find("[REDACTED]").unwrap();
        let check = |range, expected: &str| {
            assert_eq!(selected(&display, &safe, range).as_deref(), Some(expected))
        };
        check(literal..literal + 3, "[RE");
        check(a..a + 3, REDACTED);
        check(a + 3..b + 3, "[REDACTED]\\\" + pwd=[REDACTED]");
        check(b + 3..c + 3, "[REDACTED] 尾");
        check(b - 4..b, "pwd=");
        check(c - 1..c + 3, " 尾");
        check(0..display.len(), &safe);
        assert!(selected(&display, &safe, a + 1..b).is_none());
        assert!(selected(&display, &safe, a..a).is_none());
        assert!(selected(&display, &json("different"), 0..a).is_none());
    }
}
