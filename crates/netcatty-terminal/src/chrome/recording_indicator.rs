//! Terminal script recording indicator bar with Pause/Resume toggle and in-flight
//! line-buffer preservation (`components/terminal/ScriptRecordingIndicator.tsx:38-56`,
//! `application/state/useScriptRecorder.ts`, `04b-118`, `10e2-153`).

use super::*;

/// Interactive actions emitted by the script recording indicator bar (`04b-118`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptRecordingBarAction {
    TogglePause,
    Stop,
}

/// Snapshot of a captured line-submission recorder bound to one recording generation
/// and pending input prefix (`useScriptRecorder.ts:captureSubmittedLineRecorder`, `10e2-153`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubmittedLineRecorder {
    generation: u64,
    pending_input: String,
    revision: u64,
    consumed: bool,
}

/// Stateful controller for an active terminal script recording session (`04b-118`, `10e2-153`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScriptRecordingBarState {
    pub active: bool,
    pub paused: bool,
    pub step_count: usize,
    pub elapsed_secs: u64,
    pub generation: u64,
    pub input_buffer: String,
    pub input_revision: u64,
    pub recorded_lines: Vec<String>,
    /// Pre-pause submitted lines that remain eligible to commit even after pausing (`10e2-153`).
    pending_submitted: Vec<(u64, String)>,
}

impl ScriptRecordingBarState {
    pub fn start() -> Self {
        Self {
            active: true,
            paused: false,
            step_count: 0,
            elapsed_secs: 0,
            generation: 1,
            input_buffer: String::new(),
            input_revision: 1,
            recorded_lines: Vec::new(),
            pending_submitted: Vec::new(),
        }
    }

    /// Start (or restart) recording cleanly with a bumped monotonic generation.
    pub fn start_session(&mut self) {
        self.generation = self.generation.wrapping_add(1).max(1);
        self.active = true;
        self.paused = false;
        self.step_count = 0;
        self.elapsed_secs = 0;
        self.input_buffer.clear();
        self.input_revision = self.input_revision.wrapping_add(1);
        self.recorded_lines.clear();
        self.pending_submitted.clear();
    }

    /// Pause recording without discarding the in-flight `input_buffer` or queued
    /// pre-pause submitted lines (`10e2-153`).
    pub fn pause_recording(&mut self) -> bool {
        if !self.active {
            return false;
        }
        self.paused = true;
        true
    }

    /// Resume a paused recording, continuing with the preserved pre-pause `input_buffer`
    /// (`10e2-153`).
    pub fn resume_recording(&mut self) -> bool {
        if !self.active {
            return false;
        }
        self.paused = false;
        true
    }

    /// Toggle pause state without terminating the active recording session (`04b-118`).
    pub fn toggle_pause(&mut self) -> bool {
        if !self.active {
            return false;
        }
        if self.paused {
            self.resume_recording();
        } else {
            self.pause_recording();
        }
        self.paused
    }

    /// Record typed input into the in-flight line buffer. Ignored while inactive or paused (`10e2-153`).
    pub fn record_input(&mut self, data: &str) -> bool {
        if !self.active || self.paused || data.is_empty() {
            return false;
        }
        self.input_buffer.push_str(data);
        true
    }

    /// Remove the last character from the in-flight line buffer. Ignored while paused (`10e2-153`).
    pub fn record_backspace(&mut self) -> bool {
        if !self.active || self.paused {
            return false;
        }
        self.input_revision = self.input_revision.wrapping_add(1);
        self.input_buffer.pop();
        true
    }

    /// Clear the in-flight line buffer (e.g. Ctrl-U). Ignored while paused (`10e2-153`).
    pub fn record_clear_line(&mut self) -> bool {
        if !self.active || self.paused {
            return false;
        }
        self.input_revision = self.input_revision.wrapping_add(1);
        self.input_buffer.clear();
        true
    }

    /// Submit the current in-flight line buffer (or explicit `submitted_line`) as a recorded step.
    /// Ignored while inactive or paused (`10e2-153`).
    pub fn record_enter(&mut self, submitted_line: Option<&str>) -> Option<String> {
        if !self.active || self.paused {
            return None;
        }
        let line = match submitted_line {
            Some(line) => line.to_owned(),
            None => {
                self.input_revision = self.input_revision.wrapping_add(1);
                std::mem::take(&mut self.input_buffer)
            }
        };
        self.recorded_lines.push(line.clone());
        self.step_count = self.step_count.saturating_add(1);
        Some(line)
    }

    /// Queue a line that was submitted before pausing so flushing it later still commits
    /// even if `pause_recording()` was called before async settlement (`10e2-153`).
    pub fn enqueue_submitted_line(&mut self, line: impl Into<String>) -> bool {
        if !self.active || self.paused {
            return false;
        }
        self.pending_submitted.push((self.generation, line.into()));
        true
    }

    /// Drain pre-pause submitted lines belonging to the current recording generation.
    /// Commits them even while paused (matching `accepted = true` in Electron `useScriptRecorder.ts`).
    pub fn flush_pending_submitted(&mut self) -> Vec<String> {
        let gen = self.generation;
        let drained: Vec<String> = self
            .pending_submitted
            .drain(..)
            .filter_map(|(g, line)| (g == gen).then_some(line))
            .collect();
        for line in &drained {
            self.recorded_lines.push(line.clone());
            self.step_count = self.step_count.saturating_add(1);
        }
        drained
    }

    /// Capture a line-submission handle bound to the current generation and pending
    /// `input_buffer` prefix (`useScriptRecorder.ts:captureSubmittedLineRecorder`, `10e2-153`).
    pub fn capture_submitted_line_recorder(&self) -> Option<SubmittedLineRecorder> {
        if !self.active || self.paused {
            return None;
        }
        Some(SubmittedLineRecorder {
            generation: self.generation,
            pending_input: self.input_buffer.clone(),
            revision: self.input_revision,
            consumed: false,
        })
    }

    /// Submit one paced line via a previously captured `SubmittedLineRecorder` (`10e2-153`).
    pub fn submit_captured_line(
        &mut self,
        handle: &mut SubmittedLineRecorder,
        line: &str,
        include_pending_input: bool,
        consume_pending_input: bool,
    ) -> Option<String> {
        if consume_pending_input
            && !handle.consumed
            && handle.generation == self.generation
            && handle.revision == self.input_revision
            && self.input_buffer.starts_with(&handle.pending_input)
        {
            self.input_buffer.drain(..handle.pending_input.len());
            self.input_revision = self.input_revision.wrapping_add(1);
        }
        if consume_pending_input {
            handle.consumed = true;
        }
        if !self.active || self.paused || handle.generation != self.generation {
            return None;
        }
        let full = if include_pending_input {
            format!("{}{}", handle.pending_input, line)
        } else {
            line.to_owned()
        };
        self.record_enter(Some(&full))
    }

    /// Process raw terminal input bytes into the line recorder, ignoring bytes while paused
    /// or inactive while preserving any pre-pause buffered draft (`10e2-153`).
    pub fn feed_terminal_input(&mut self, bytes: &[u8]) {
        if !self.active || self.paused || bytes.is_empty() {
            return;
        }
        // Ignore ANSI/CSI escape sequences so arrow keys don't corrupt recorded commands.
        if bytes.first() == Some(&0x1b) {
            return;
        }
        if let Ok(text) = std::str::from_utf8(bytes) {
            for ch in text.chars() {
                match ch {
                    '\r' | '\n' => {
                        let _ = self.record_enter(None);
                    }
                    '\x7f' | '\x08' => {
                        self.record_backspace();
                    }
                    '\x15' => {
                        self.record_clear_line();
                    }
                    '\x03' => {
                        self.record_clear_line();
                    }
                    c if !c.is_control() => {
                        let mut buf = [0u8; 4];
                        self.record_input(c.encode_utf8(&mut buf));
                    }
                    _ => {}
                }
            }
        }
    }

    /// Record an observed command step. Returns `false` and skips capture while paused or inactive.
    pub fn record_step(&mut self, command: &str) -> bool {
        if !self.active || self.paused || command.trim().is_empty() {
            return false;
        }
        self.recorded_lines.push(command.to_owned());
        self.step_count = self.step_count.saturating_add(1);
        true
    }

    /// Stop recording, draining any accepted pre-pause submitted lines and clearing live state.
    pub fn stop(&mut self) -> Vec<String> {
        let _ = self.flush_pending_submitted();
        self.active = false;
        self.paused = false;
        self.input_buffer.clear();
        self.input_revision = self.input_revision.wrapping_add(1);
        std::mem::take(&mut self.recorded_lines)
    }

    pub fn pause_toggle_label(&self) -> &'static str {
        if self.paused {
            "Resume recording"
        } else {
            "Pause recording"
        }
    }

    pub fn pause_toggle_icon(&self) -> IconName {
        if self.paused {
            IconName::Play
        } else {
            IconName::Pause
        }
    }
}

/// Render the script recording indicator bar with the `h-7 w-7` (`28x28px`) ghost
/// Pause/Resume toggle (`Pause` vs `Play`) and Stop button (`04b-118`).
pub fn render_script_recording_indicator<F>(
    state: &ScriptRecordingBarState,
    colors: &TerminalChromeColors,
    on_action: F,
) -> Option<AnyElement>
where
    F: Fn(ScriptRecordingBarAction, &mut Window, &mut App) + Clone + 'static,
{
    if !state.active {
        return None;
    }
    let hover_bg = colors.toolbar_btn_hover;
    let dot_color = if state.paused {
        colors.status_connecting
    } else {
        colors.status_disconnected
    };
    let status_text = if state.paused {
        format!("Paused · {} steps", state.step_count)
    } else {
        format!("Recording · {} steps", state.step_count)
    };
    let on_pause = on_action.clone();
    let on_stop = on_action;

    Some(
        div()
            .id("script-recording-indicator")
            .debug_selector(|| "script-recording-indicator".into())
            .h(px(32.0))
            .px(px(10.0))
            .rounded_full()
            .border_1()
            .border_color(colors.border)
            .bg(colors.topbar_bg)
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(div().size(px(8.0)).rounded_full().bg(dot_color))
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.surface_fg)
                    .child(status_text),
            )
            .child(
                div()
                    .id("script-recording-pause-toggle")
                    .debug_selector(|| "script-recording-pause-toggle".into())
                    .role(gpui_kit::Role::Button)
                    .aria_label(state.pause_toggle_label())
                    .h(px(28.0))
                    .w(px(28.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_color(colors.surface_fg)
                    .hover(move |s| s.bg(hover_bg))
                    .on_mouse_down(gpui_kit::MouseButton::Left, move |_, window, cx| {
                        cx.stop_propagation();
                        on_pause(ScriptRecordingBarAction::TogglePause, window, cx);
                    })
                    .child(Icon::new(state.pause_toggle_icon()).size(px(14.0))),
            )
            .child(
                div()
                    .id("script-recording-stop")
                    .debug_selector(|| "script-recording-stop".into())
                    .role(gpui_kit::Role::Button)
                    .aria_label("Stop recording")
                    .h(px(28.0))
                    .w(px(28.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_color(colors.status_disconnected)
                    .hover(move |s| s.bg(hover_bg))
                    .on_mouse_down(gpui_kit::MouseButton::Left, move |_, window, cx| {
                        cx.stop_propagation();
                        on_stop(ScriptRecordingBarAction::Stop, window, cx);
                    })
                    .child(Icon::new(IconName::Square).size(px(12.0))),
            )
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recording_bar_pause_resume_skips_steps_without_ending_session() {
        let mut state = ScriptRecordingBarState::start();
        assert!(state.active && !state.paused);
        assert_eq!(state.pause_toggle_label(), "Pause recording");
        assert!(state.record_step("ls -la"));
        assert_eq!(state.step_count, 1);

        // Pausing preserves active session & step count, flips label/icon, and ignores new steps.
        assert!(state.toggle_pause());
        assert!(state.active && state.paused);
        assert_eq!(state.pause_toggle_label(), "Resume recording");
        assert!(!state.record_step("secret-or-unrelated-command"));
        assert_eq!(state.step_count, 1);

        // Resuming re-enables capture cleanly.
        assert!(!state.toggle_pause());
        assert!(state.active && !state.paused);
        assert!(state.record_step("uname -a"));
        assert_eq!(state.step_count, 2);

        // Stopping clears both active & paused.
        let lines = state.stop();
        assert_eq!(lines, vec!["ls -la", "uname -a"]);
        assert!(!state.active && !state.paused);
        assert!(!state.toggle_pause());
        assert!(!state.record_step("after-stop"));
    }

    #[test]
    fn pause_and_resume_ignore_paused_keystrokes_while_preserving_inflight_buffer_and_submitted_lines() {
        // Mirrors Electron `useScriptRecorder.test.ts:410-483` (`10e2-153`).
        let mut state = ScriptRecordingBarState::start();

        // Pre-pause submitted lines still settle even after pause_recording().
        assert!(state.enqueue_submitted_line("sent before pause 1"));
        assert!(state.enqueue_submitted_line("sent before pause 2"));
        assert!(state.pause_recording());
        assert!(!state.enqueue_submitted_line("ignored while paused"));
        let flushed = state.flush_pending_submitted();
        assert_eq!(flushed, vec!["sent before pause 1", "sent before pause 2"]);
        assert_eq!(state.step_count, 2);
        assert!(state.resume_recording());

        // In-flight buffer prefix is preserved across pause/resume, and paused keystrokes are ignored.
        state.recorded_lines.clear();
        assert!(state.record_input("echo "));
        assert!(state.pause_recording());
        assert!(!state.record_input("PAUSED_"));
        assert!(!state.record_backspace());
        assert!(!state.record_clear_line());
        assert!(state.record_enter(None).is_none());
        state.feed_terminal_input(b"ignored-raw\r");
        assert_eq!(state.input_buffer, "echo ");

        assert!(state.resume_recording());
        let mut handle = state.capture_submitted_line_recorder().unwrap();
        assert!(state.record_input("next input"));
        assert_eq!(
            state.submit_captured_line(&mut handle, "first", true, true).as_deref(),
            Some("echo first")
        );
        assert_eq!(
            state.submit_captured_line(&mut handle, "second", false, true).as_deref(),
            Some("second")
        );
        assert_eq!(state.record_enter(None).as_deref(), Some("next input"));
        assert_eq!(state.recorded_lines, vec!["echo first", "second", "next input"]);
    }

    #[test]
    fn feed_terminal_input_handles_typing_backspace_and_enter_respecting_pause() {
        let mut state = ScriptRecordingBarState::start();
        state.feed_terminal_input(b"ec");
        state.feed_terminal_input(b"ho");
        state.pause_recording();
        state.feed_terminal_input(b" SECRET\r");
        state.resume_recording();
        state.feed_terminal_input(b" hix\x7f\r");
        let lines = state.stop();
        assert_eq!(lines, vec!["echo hi"]);
    }
}
