use super::*;

fn next_word(tail: &str) -> &str {
    let trimmed = tail.trim_start();
    let end = trimmed
        .char_indices()
        .skip(1)
        .find(|(_, c)| c.is_whitespace() || matches!(c, '/' | '\\' | '-'))
        .map(|(i, c)| tail.len() - trimmed.len() + i + c.len_utf8())
        .unwrap_or(tail.len());
    &tail[..end]
}

impl TerminalView {
    pub(super) fn accept_ghost(&mut self, line: &str, word: bool, cx: &mut Context<Self>) -> bool {
        let Some(full) = self.completion.ghost.clone() else {
            return false;
        };
        let tracker = &self.completion.tracker;
        // History recall and Ctrl-R invalidate the typed buffer. Keep using
        // the rendered anchor without pretending to know the user's keystrokes.
        let base = if tracker.typed_buffer_reliable {
            &tracker.typed_input_buffer
        } else {
            &tracker.ghost.current_input
        };
        let echo_pending =
            self.completion
                .pending_echo
                .as_ref()
                .is_some_and(|(expected, since)| {
                    expected == base && since.elapsed() < Duration::from_millis(700)
                });
        if base.is_empty()
            || line.is_empty()
            || full.contains(char::is_control)
            || !full.starts_with(base)
            || full == *base
            || (line != base && !(echo_pending && base.starts_with(line)))
        {
            self.close_completion_popup(cx);
            return false;
        }
        let tail = &full[base.len()..];
        let append = if word { next_word(tail) } else { tail };
        // Revalidate the real prompt in the session. Append just the delta,
        // even when the PTY is still echoing an earlier accepted word.
        let target = format!("{base}{append}");
        let written = self.session.update(cx, |s, cx| {
            s.replace_completion_line(line, &format!("{line}{append}"), cx)
        });
        if !written {
            self.close_completion_popup(cx);
            return true;
        }
        let tracker = &mut self.completion.tracker;
        if tracker.typed_buffer_reliable {
            tracker.typed_input_buffer.clone_from(&target);
        }
        if full == target {
            tracker.ghost.hide();
            tracker.last_accepted_command = Some(target.clone());
            self.completion.dismiss(target);
        } else {
            tracker
                .ghost
                .adjust_to_input(&target, self.session.read(cx).engine.dimensions().0);
            self.completion.pending_echo = Some((target, Instant::now()));
        }
        cx.notify();
        true
    }
}
