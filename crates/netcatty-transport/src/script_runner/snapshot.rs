//! A script consumes a private view of visible output. Never replace the
//! session's scrollback, which is also used by other terminal features.
use super::*;

// For comparison only. Keep original bytes for wait cursors and fresh overlap.
fn core(text: &str) -> std::borrow::Cow<'_, str> {
    let text = if text.ends_with(['\r', '\n']) {
        text.trim_end_matches([' ', '\t', '\r', '\n'])
    } else {
        text
    };
    if text.contains('\r') {
        text.replace("\r\n", "\n").replace('\r', "\n").into()
    } else {
        text.into()
    }
}

// Linear suffix/prefix match, even for runs of repeated terminal padding.
fn overlap(text: &str, tail: &str) -> usize {
    let n = text.len().min(tail.len());
    if n == 0 {
        return 0;
    }
    let pat = &tail.as_bytes()[..n];
    let mut failure = vec![0usize; n];
    let mut len = 0;
    for i in 1..n {
        while len > 0 && pat[i] != pat[len] {
            len = failure[len - 1];
        }
        if pat[i] == pat[len] {
            len += 1;
        }
        failure[i] = len;
    }
    len = 0;
    for &byte in &text.as_bytes()[text.len() - n..] {
        while len > 0 && byte != pat[len] {
            len = failure[len - 1];
        }
        if byte == pat[len] {
            len += 1;
        }
    }
    len
}

fn seed(before: &str, view: &str, fresh: &str) -> (String, usize) {
    let old = core(before);
    let screen = core(view);

    let stale = old.ends_with(screen.as_ref());
    let use_old = screen.trim().is_empty() || (!stale && old.contains(screen.as_ref()));
    let base = if use_old { before } else { view };
    let rest = if use_old || stale {
        fresh
    } else {
        let n = overlap(view.trim_end_matches(['\r', '\n']), fresh).max(overlap(view, fresh));
        &fresh[n..]
    };
    let mut result = base.to_owned();
    if !result.is_empty() && !result.ends_with('\n') {
        result.push('\n');
    }
    let boundary = result.len();
    result.push_str(rest);
    (result, boundary)
}

// The grid strips trailing spaces; the live stream must still supply the exact prompt.
fn cursor_matches(screen: &ScriptScreenSnapshot, tail: &str) -> bool {
    let row = usize::from(screen.current_row);
    screen.current_row < screen.rows
        && screen.lines.get(row).is_some_and(|line| {
            line == tail || Some(line.as_str()) == tail.strip_suffix(' ')
        })
        && screen.lines[row + 1..].iter().all(String::is_empty)
}

impl ScriptOutputBuffer {
    pub(super) fn script_view(
        self: &Arc<Self>,
        local: bool,
        snapshot: impl FnOnce() -> Option<ScriptScreenSnapshot>,
    ) -> (Arc<Self>, Option<ScriptScreenSnapshot>) {
        // Subscribe before reading the screen. Never call into the terminal engine under its output lock.
        let (buffer, before) = {
            let mut parent = self.inner.lock();
            let child = Arc::new(Self {
                origin: Some(self.clone()),
                ..Self::new(parent.max_bytes)
            });
            child.inner.lock().closed = parent.closed;
            parent.listeners.retain(|l| l.strong_count() != 0);
            parent.listeners.push(Arc::downgrade(&child));
            (child, parent.text.clone())
        };
        let screen = snapshot();
        let viewport = screen
            .as_ref()
            .map(|s| s.lines.join("\n"))
            .unwrap_or_default();
        {
            let mut state = buffer.inner.lock();
            let (text, boundary) = seed(&before, &viewport, &state.text);
            let mut cut = text.len().saturating_sub(state.max_bytes);
            while !text.is_char_boundary(cut) {
                cut += 1;
            }
            state.preserved = if cut < boundary {
                let visible = &text[cut..boundary];
                let last = visible.trim_end_matches(['\r', '\n']);
                if visible.len() - last.len() <= 512 {
                    prompt_index(last)
                        .or_else(|| {
                            // seed adds a newline. Check the live tail too, so an already
                            // terminated output line cannot become a preserved prompt.
                            let tail = before.rsplit('\n').next()?;
                            let idx = local_prompt_index(tail, local)?;
                            let line = last.rsplit('\n').next()?;
                            (cursor_matches(screen.as_ref()?, tail)
                                && (line == tail || Some(line) == tail.strip_suffix(' ')))
                                .then_some(idx)
                        })
                        .map(|idx| (idx, last.len(), visible.len()))
                } else {
                    None
                }
            } else {
                None
            };
            state.text = if cut == 0 {
                text
            } else {
                text[cut..].to_owned()
            };
        }
        (buffer, screen)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trimmed_prompt_requires_matching_raw_cursor_row() {
        let tail = "PS C:\\lab> ";
        let mut screen = ScriptScreenSnapshot {
            lines: vec!["old".into(), "PS C:\\lab>".into(), String::new()],
            rows: 3, cols: 80, current_row: 1,
        };
        assert!(cursor_matches(&screen, tail));
        screen.current_row = 2;
        assert!(!cursor_matches(&screen, tail));
        screen.current_row = 1;
        screen.lines[2] = "new output".into();
        assert!(!cursor_matches(&screen, tail));
        screen.lines.clear();
        assert!(!cursor_matches(&screen, tail));
    }

    #[test]
    fn viewport_selects_live_content_and_deduplicates_only_new_overlap() {
        assert_eq!(seed("old\nmenu", "menu", "menu").0, "menu\nmenu");
        assert_eq!(seed("menu\nnew", "menu", "").0, "menu\nnew\n");
        assert_eq!(seed("old", "新菜单\n", "菜单\nREADY").0, "新菜单\nREADY");
        assert_eq!(seed("log", "new", "new").0, "new\n");
    }
    #[tokio::test]
    async fn preserved_prompt_consumes_only_snapshot_and_never_mutates_parent() {
        let parent = Arc::new(ScriptOutputBuffer::default());
        parent.push_bytes(b"old scrollback");
        let (view, _) = parent.script_view(false, || {
            parent.push_bytes(b"READY");
            Some(ScriptScreenSnapshot {
                lines: vec!["root# ".into()],
                ..Default::default()
            })
        });
        let cancel = CancellationToken::new();
        let timeout = Duration::from_millis(50);
        assert_eq!(view.wait_for_prompt(timeout, &cancel).await.unwrap(), 0);
        assert_eq!(
            view.wait_for("READY", false, timeout, &cancel)
                .await
                .unwrap(),
            "READY"
        );
        assert_eq!(parent.read_tail(0), "old scrollbackREADY");
        parent.push_bytes(b"\n$ ");
        assert_eq!(view.wait_for_prompt(timeout, &cancel).await.unwrap(), 1);
        parent.mark_closed();
        assert!(view.is_closed());
    }
}
