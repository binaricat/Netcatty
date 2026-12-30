//! A saved credential can only reach the current SSH pane after a local user
//! submission, a visible password challenge, and a separate confirmation.
use super::*;
use gpui_kit::{assets::IconName, component::Icon};
use gpui_kit::{AnyElement, Keystroke, ScrollHandle, SharedString};
use std::time::{Duration, Instant};

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum PasswordAssistMode {
    Off,
    #[default]
    Hint,
    Picker,
}
impl gpui_kit::Global for PasswordAssistMode {}
impl PasswordAssistMode {
    pub fn publish(value: &str, cx: &mut gpui_kit::App) {
        let mode = match value {
            "off" => Self::Off,
            "picker" => Self::Picker,
            _ => Self::Hint,
        };
        if cx.try_global::<Self>() != Some(&mode) {
            cx.set_global(mode);
        }
    }
    pub(super) fn current(cx: &gpui_kit::App) -> Self {
        cx.try_global::<Self>().copied().unwrap_or_default()
    }
}

/// Plaintext is held only during lookup or the user's confirmed write; never render it.
pub struct PasswordCredential {
    pub id: String,
    pub label: String,
    pub username: String,
    pub password: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Command {
    Sudo,
    Su,
}
fn classify(line: &str) -> Option<Command> {
    let mut words = line.split_whitespace();
    let first = words.next()?;
    match if matches!(first, "builtin" | "command") {
        words.next()?
    } else {
        first
    } {
        "sudo" => Some(Command::Sudo),
        "su" => Some(Command::Su),
        _ => None,
    }
}

fn bare_prompt(text: &str) -> bool {
    let trimmed = text.trim();
    let word = trimmed.strip_suffix([':', '：']).unwrap_or(trimmed).trim();
    if word.eq_ignore_ascii_case("password") {
        return true;
    }
    let mut characters = word.chars().filter(|ch| !ch.is_whitespace());
    matches!(
        (characters.next(), characters.next(), characters.next()),
        (Some('密'), Some('码'), None) | (Some('口'), Some('令'), None)
    )
}
fn prompt(command: Command, text: &str) -> bool {
    if bare_prompt(text) {
        return true;
    }
    if command != Command::Sudo {
        return false;
    }
    // Check the complete visible line again at confirmation time. PAM can
    // replace a prompt with a diagnostic on the same row before Enter.
    static SUDO: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"(?i)^(?:\[sudo[^\]]*\].*?(?:\bpassword\b|密\s*码|口\s*令)",
            r"|password\s+for\b|.*?的密码|输入密码|input\s+password\b)",
            r"[^:：]*[:：]?$"
        )).unwrap()
    });
    static CHILD: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)@|enter\s+password\b|password\s+for\s+user\b").unwrap()
    });
    let line = text.trim();
    SUDO.is_match(line) && !CHILD.is_match(line)
}

#[derive(Default)]
pub(super) struct State {
    // Retain only known command prefixes, never argument or password text.
    prefix: String,
    rejected: bool,
    start_line: Option<(i64, String)>,
    typed: Option<Command>,
    arm: Option<(Command, Instant)>,
    options: Vec<(String, String, String)>,
    row: Option<i64>,
    selected: usize,
    dismissed: bool,
    full: bool,
    filled_row: Option<i64>,
    // A retry belongs to the same connection and credential, not a list position.
    attempt: u64,
    retry_id: Option<String>,
    scroll: ScrollHandle,
}
impl State {
    pub(super) fn set_hint_active(&mut self, active: bool) -> (bool, bool) {
        if !active {
            let changed = !self.dismissed;
            self.dismissed = true;
            return (changed, false);
        }
        let changed = self.dismissed;
        self.dismissed = false;
        (changed, self.arm.is_some())
    }

    fn note(&mut self, bytes: &[u8], at_prompt: bool) {
        if self.arm.is_some() {
            *self = Self::default();
            self.rejected = true;
            return;
        }
        if self.rejected {
            return;
        }
        if bytes.iter().any(|c| c.is_ascii_control()) {
            self.rejected = true;
            self.typed = None;
            self.prefix.clear();
            return;
        }
        if self.typed.is_some() {
            return;
        }
        if self.prefix.is_empty() && !at_prompt {
            self.rejected = true;
            return;
        }
        const HEADS: [&str; 6] = [
            "su ",
            "sudo ",
            "builtin su ",
            "builtin sudo ",
            "command su ",
            "command sudo ",
        ];
        for byte in bytes {
            if *byte == b' ' && self.prefix.is_empty() {
                continue;
            }
            self.prefix.push(char::from(*byte));
            if HEADS.contains(&self.prefix.as_str()) {
                self.typed = classify(&self.prefix);
                self.prefix.clear();
                return;
            }
            if !HEADS.iter().any(|s| s.starts_with(&self.prefix)) {
                self.rejected = true;
                self.prefix.clear();
                return;
            }
        }
    }
    fn submitted(&mut self, echoed: Option<&str>) {
        let typed = (!self.rejected)
            .then(|| self.typed.or_else(|| classify(&self.prefix)))
            .flatten();
        let origin = self.start_line.take();
        *self = Self::default();
        let Some(kind) = typed else { return };
        if echoed.and_then(classify) != Some(kind) {
            // SSH may not have echoed even the first word yet. Keep only the
            // original shell prompt until the submitted row can be checked.
            if kind != Command::Sudo || !echoed.is_some_and(|s| "sudo".starts_with(s.trim_start())) {
                return;
            }
            let Some(origin) = origin else { return };
            self.start_line = Some(origin);
        }
        self.arm = Some((kind, Instant::now()));
    }
}

impl TerminalView {
    fn assist_available(&self, cx: &Context<Self>) -> bool {
        let s = self.session.read(cx);
        PasswordAssistMode::current(cx) != PasswordAssistMode::Off
            && self.callbacks.prompt_credentials.is_some()
            && s.status == SessionStatus::Connected
            && s.protocol == "ssh"
            && !s.is_ephemeral
            && s.active_prompt.is_none()
            && !s.search.open
            && !s.compose.open
            && !s.engine.mode().contains(TermMode::ALT_SCREEN)
    }
    pub(super) fn observe_manual_password_text(&mut self, bytes: &[u8], cx: &Context<Self>) {
        if !self.assist_available(cx) {
            self.password_assist = State::default();
            return;
        }
        let s = self.session.read(cx);
        if self.password_assist.attempt != s.connection_attempt {
            self.password_assist = State { attempt: s.connection_attempt, ..Default::default() };
        }
        if matches!(bytes, b"\r" | b"\n" | b"\r\n") {
            let echoed = s
                .engine
                .completion_line()
                .map(|(text, _, _)| text)
                .or_else(|| {
                    let (origin, prefix) = self.password_assist.start_line.as_ref()?;
                    let (text, _, _, row) = s.engine.password_assist_line()?;
                    if *origin != row {
                        return None;
                    }
                    text.strip_prefix(prefix).map(str::to_owned)
                });
            self.password_assist.submitted(echoed.as_deref());
            self.password_assist.attempt = s.connection_attempt;
        } else {
            let idle = s.engine.idle_prompt_visible();
            if idle && self.password_assist.start_line.is_none() && !self.password_assist.rejected {
                self.password_assist.start_line = s
                    .engine
                    .password_assist_line()
                    .map(|(line, _, _, row)| (row, line));
            }
            self.password_assist.note(bytes, idle);
        }
    }
    pub(super) fn observe_password_command(
        &mut self,
        action: &EncodedKeyAction,
        cx: &Context<Self>,
    ) {
        match action {
            EncodedKeyAction::SendBytes(bytes) => self.observe_manual_password_text(bytes, cx),
            EncodedKeyAction::Interrupt => self.password_assist = State::default(),
            _ => {}
        }
    }
    fn active_password_line(&self, cx: &Context<Self>) -> Option<(usize, usize, i64)> {
        let (cmd, start) = self.password_assist.arm?;
        if self.password_assist.attempt != self.session.read(cx).connection_attempt {
            return None;
        }
        if !self.assist_available(cx) || start.elapsed() > Duration::from_secs(10) {
            return None;
        }
        let engine = &self.session.read(cx).engine;
        let (line, x, y, row) = engine.password_assist_line()?;
        // A late echo must still match the original shell row immediately
        // above an explicit sudo challenge, including at confirmation time.
        if let Some((origin, prefix)) = &self.password_assist.start_line {
            if row != *origin + 1 || !line.trim_start().starts_with("[sudo") {
                return None;
            }
            let echo = engine.password_command_echo(*origin)?;
            if classify(echo.strip_prefix(prefix)?) != Some(cmd) {
                return None;
            }
        }
        if let Some(last) = self.password_assist.filled_row {
            if row <= last
                || !self
                    .session
                    .read(cx)
                    .engine
                    .preceding_password_failure(last)
            {
                return None;
            }
        }
        prompt(cmd, &line).then_some((x, y, row))
    }
    fn confirm_password_choice(&mut self, id: &str, cx: &mut Context<Self>) {
        let current = self.active_password_line(cx);
        let valid = current.is_some_and(|(_, _, row)| Some(row) == self.password_assist.row)
            && !self.password_assist.dismissed
            && self.password_assist.options.iter().any(|i| i.0 == id);
        let list = self.password_assist.full
            && PasswordAssistMode::current(cx) == PasswordAssistMode::Picker;
        let retry = self
            .password_assist
            .arm
            .map(|(cmd, _)| (cmd, Instant::now()));
        self.password_assist = State::default();
        if valid {
            if let Some(load) = self.callbacks.prompt_credentials.as_ref() {
                let s = self.session.read(cx);
                if let Some(item) = load(&s.session_id, list, cx)
                    .into_iter()
                    .find(|i| i.id == id)
                {
                    if !item.password.is_empty() && !item.password.chars().any(char::is_control) {
                        s.sink
                            .send_user_input(Bytes::from(item.password + "\n"), true);
                        self.password_assist.arm = retry;
                        self.password_assist.attempt = s.connection_attempt;
                        self.password_assist.retry_id = Some(id.to_owned());
                        self.password_assist.filled_row = current.map(|(_, _, row)| row);
                    }
                }
            }
        }
        cx.notify();
    }
    pub(super) fn password_assist_key(&mut self, key: &Keystroke, is_held: bool, cx: &mut Context<Self>) -> bool {
        if self.password_assist.row.is_none() {
            return false;
        }
        if self.active_password_line(cx).is_none() {
            self.password_assist = State::default();
            return false;
        }
        // A visible prompt owns Escape and Backspace even with modifiers.
        // Shift alone still permits re-opening and picker navigation. Leave
        // modified Enter to the configured terminal input sequence.
        let mods = key.modifiers;
        let dismiss = !self.password_assist.dismissed
            && matches!(key.key.as_str(), "escape" | "backspace");
        let navigate = !mods.alt && !mods.control && !mods.platform
            && matches!(key.key.as_str(), "up" | "down" | "escape");
        if mods.modified() && !dismiss && !navigate {
            self.password_assist = State::default();
            return false;
        }
        let state = &mut self.password_assist;
        match (key.key.as_str(), state.dismissed) {
            ("escape", _) => state.dismissed = !state.dismissed,
            ("backspace", false) => state.dismissed = true,
            ("up" | "down", true) if !state.full => state.dismissed = false,
            ("up" | "down", _) if state.full && !state.options.is_empty() => {
                state.dismissed = false;
                let len = state.options.len();
                state.selected =
                    (state.selected + if key.key == "down" { 1 } else { len - 1 }) % len;
                state.scroll.scroll_to_item(state.selected);
            }
            // The Enter that submitted the command may still be repeating.
            ("enter", false) if is_held => return true,
            ("enter", false) if !state.options.is_empty() => {
                let id = state.options[state.selected].0.clone();
                self.confirm_password_choice(&id, cx);
                return true;
            }
            _ => {
                self.password_assist = State::default();
                return false;
            }
        }
        cx.notify();
        true
    }
    pub(super) fn password_assist_overlay(
        &mut self,
        focused: bool,
        colors: &crate::themes::TerminalPalette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let Some((cmd, at)) = self.password_assist.arm else {
            return None;
        };
        if !focused || !self.assist_available(cx) || at.elapsed() > Duration::from_secs(10)
            || self.password_assist.attempt != self.session.read(cx).connection_attempt
        {
            self.password_assist = State::default();
            return None;
        }
        let Some((x, y, row)) = self.active_password_line(cx) else {
            let engine = &self.session.read(cx).engine;
            // Before any echo arrives the original shell still looks idle.
            let waiting_for_echo = self.password_assist.start_line.as_ref().is_some_and(|(origin, _)| {
                engine.password_assist_line().is_some_and(|(_, _, _, row)| row == *origin)
            });
            if self.password_assist.row.is_some()
                || (!waiting_for_echo && engine.idle_prompt_visible())
            {
                self.password_assist = State::default();
            }
            return None;
        };
        self.password_assist.filled_row = None;
        let full =
            cmd == Command::Su && PasswordAssistMode::current(cx) == PasswordAssistMode::Picker;
        if self.password_assist.row.is_some_and(|old| old != row) {
            self.password_assist = State::default();
            return None;
        }
        if self.password_assist.row.is_none() || self.password_assist.full != full {
            let options = self.callbacks.prompt_credentials.as_ref()?(
                &self.session.read(cx).session_id,
                full,
                cx,
            );
            if options.is_empty() {
                self.password_assist = State::default();
                return None;
            }
            let mut selected = 0;
            if let Some(id) = &self.password_assist.retry_id {
                // Items are loaded afresh. Never silently substitute another
                // credential if the chosen identity was removed or reordered.
                let Some(index) = options.iter().position(|item| &item.id == id) else {
                    self.password_assist = State::default();
                    return None;
                };
                selected = index;
            }
            self.password_assist.row = Some(row);
            self.password_assist.selected = selected;
            if selected > 0 {
                self.password_assist.scroll.scroll_to_item(selected);
            }
            self.password_assist.full = full;
            self.password_assist.options = options
                .into_iter()
                .map(|i| (i.id, i.label, i.username))
                .collect();
            let timer = cx
                .background_executor()
                .timer(Duration::from_secs(10).saturating_sub(at.elapsed()));
            cx.spawn(async move |view, cx| {
                timer.await;
                let _ = view.update(cx, |v, cx| {
                    if v.password_assist.arm.is_some_and(|(_, t)| t == at) {
                        v.password_assist = State::default();
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        if self.password_assist.dismissed {
            return None;
        }
        let m = self.metrics.lock();
        let cell = m.cell_bounds(x, y).origin - m.bounds.origin;
        let msg = netcatty_ui::i18n::Messages::current(cx);
        if !full {
            let config = self.session.read(cx).resolved_config(cx);
            return Some(
                div()
                    .absolute()
                    .debug_selector(|| "terminal-password-assist".into())
                    .left(cell.x)
                    .top(cell.y)
                    .h(m.line_height)
                    .line_height(m.line_height)
                    .font_family(config.font_family)
                    .text_size(px(config.font_size))
                    .text_color(colors.foreground.opacity(0.40))
                    .whitespace_nowrap()
                    .child(msg.text("terminal.sudoHint.pressEnter"))
                    .into_any_element(),
            );
        }
        let width = (m.bounds.size.width.as_f32() - 16.).clamp(1., 360.);
        let height = 32. + ((self.password_assist.options.len() as f32 * 28.) + 8.).min(192.);
        let left = cell.x.as_f32()
            .min((m.bounds.size.width.as_f32() - width - 8.).max(0.));
        let anchor = cell.y.as_f32();
        let top = if anchor >= height + 8. {
            anchor - height - 8.
        } else {
            (anchor + m.line_height.as_f32() + 8.)
                .min((m.bounds.size.height.as_f32() - height).max(0.))
        };
        drop(m);
        let popup = div()
            .id("terminal-password-assist")
            .debug_selector(|| "terminal-password-assist".into())
            .absolute()
            .top(px(top))
            .left(px(left))
            .max_w(px(width))
            .bg(colors.background)
            .text_color(colors.foreground)
            .border_1()
            .border_color(colors.cursor.opacity(0.33))
            .rounded_md()
            .shadow_md()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, w, cx| {
                w.prevent_default();
                cx.stop_propagation();
            })
            .w(px(width))
            .child(
                div()
                    .px_3()
                    .h(px(32.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .border_b_1()
                    .border_color(colors.cursor.opacity(0.33))
                    .text_size(px(11.))
                    .text_color(colors.foreground.opacity(0.70))
                    .child(Icon::new(IconName::KeyRound).size(px(12.)))
                    .child(msg.text("terminal.passwordPicker.title").to_uppercase()),
            );
        let mut rows = div()
            .id("terminal-password-options")
            .track_scroll(&self.password_assist.scroll)
            .max_h(px(192.))
            .py_1()
            .overflow_y_scroll();
        for (index, (id, label, user)) in self.password_assist.options.iter().enumerate() {
            let chosen = id.clone();
            let mut line = div()
                .id(SharedString::from(format!(
                    "terminal-password-option-{index}"
                )))
                .debug_selector(move || format!("terminal-password-option-{index}"))
                .h(px(28.))
                .px_2()
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .cursor_pointer()
                .px_3()
                .text_size(px(13.))
                .child(div().flex_1().truncate().child(label.clone()))
                .child(
                    div()
                        .truncate()
                        .text_xs()
                        .text_color(colors.foreground.opacity(0.70))
                        .child(user.clone()),
                );
            if self.password_assist.selected == index {
                line = line.bg(colors.selection);
            }
            rows = rows.child(line.on_click(cx.listener(move |this, _, _, cx| {
                this.confirm_password_choice(&chosen, cx);
                cx.stop_propagation();
            })));
        }
        Some(popup.child(rows).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn only_an_echoed_user_command_can_arm_the_current_pane() {
        for (cmd, valid) in [
            ("sudo id", true),
            ("su", true),
            ("command su root", true),
            ("builtin sudo -v", true),
            ("sum", false),
            ("ssh other", false),
            ("echo sudo", false),
            ("suspend", false),
        ] {
            let mut state = State::default();
            state.note(cmd.as_bytes(), true);
            state.submitted(Some(cmd));
            assert_eq!(state.arm.is_some(), valid, "{cmd}");
        }
        let mut state = State::default();
        state.submitted(Some("sudo id"));
        assert!(state.arm.is_none());
        state.note(b"su", true);
        state.submitted(Some("echo"));
        assert!(state.arm.is_none());
        state.note(b"sudo date", false);
        state.submitted(Some("sudo date"));
        assert!(state.arm.is_none());
        assert!(state.prefix.is_empty());
    }
    #[::core::prelude::v1::test]
    fn password_prompt_filters_child_programs_and_respects_the_command() {
        for text in ["Password:", "密码：", "口 令"] {
            assert!(prompt(Command::Su, text));
            assert!(prompt(Command::Sudo, text));
        }
        assert!(prompt(Command::Sudo, "[sudo] password for alice:"));
        assert!(prompt(Command::Sudo, "输入密码"));
        for text in [
            "[sudo] password for alice:",
            "Password for user postgres:",
            "someone@host's password:",
            "Enter password:",
            "[sudo] key:",
        ] {
            assert!(!prompt(Command::Su, text));
        }
        for text in [
            "Enter password:",
            "Password for user postgres:",
            "pass word:",
            "Password::",
            "mysql>",
            "someone@host's password:",
        ] {
            assert!(!prompt(Command::Sudo, text));
        }
    }
}
