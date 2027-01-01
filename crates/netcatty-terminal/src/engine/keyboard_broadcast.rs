//! Resolve a human keyboard event against each receiving application's terminal mode.
use super::*;
use crate::backend::KeyboardPeer;
use crate::input::{kitty, win32, EncodedKeyAction, KeyEncodingMode, TextInputKind};
use gpui_kit::{Keystroke, WeakEntity};

// Equal prompt text alone does not prove that this pane received the prefix.
// Track consecutive shared edits without retaining any typed text.
pub(super) struct BroadcastSuffix {
    source: WeakEntity<TerminalSessionEntity>,
    attempt: u64,
    source_version: u64,
    version: u64,
    chars: usize,
}

#[derive(Clone, Copy)]
enum Release {
    Kitty,
    Win32(u64),
}

#[derive(Default)]
pub(crate) struct KeyRecipients {
    local_release: Option<Release>,
    peers: Vec<(WeakEntity<TerminalSessionEntity>, Release)>,
}

impl KeyRecipients {
    pub(crate) fn pending(&self) -> bool {
        self.local_release.is_some() || !self.peers.is_empty()
    }
    pub(crate) fn merge(&mut self, other: Self) {
        self.local_release = other.local_release.or(self.local_release);
        for (peer, release) in other.peers {
            self.peers.retain(|(existing, _)| *existing != peer);
            self.peers.push((peer, release));
        }
    }
}

impl TerminalSessionEntity {
    pub(super) fn clear_typed_selection_if_needed(&self, cx: &gpui_kit::App) {
        if !cx
            .try_global::<crate::input::KeyboardPreferences>()
            .is_some_and(|p| p.preserve_selection)
        {
            self.engine.clear_selection();
        }
    }

    fn keyboard_sensitive(&self) -> bool {
        self.active_prompt.is_some() || self.engine.sensitive_input.load(Ordering::Acquire)
    }

    pub(super) fn broadcast_chars(&self, source: &Self, version: u64) -> usize {
        self.broadcast_suffix.as_ref().filter(|suffix| {
            suffix.source == source.weak_self && suffix.attempt == source.connection_attempt
                && suffix.source_version == version
                && suffix.version == self.sink.input_version()
        }).map_or(0, |suffix| suffix.chars)
    }

    fn receive_key(&mut self, source: &Self, previous: u64, action: &EncodedKeyAction,
        sensitive: bool, cx: &mut Context<Self>) {
        let chars = self.broadcast_chars(source, previous);
        self.keyboard_write(action, sensitive, true, cx);
        self.broadcast_suffix = None;
        if sensitive { return; }
        let data = match action {
            EncodedKeyAction::SendBytes(data) | EncodedKeyAction::Win32 { logical: data, .. } => data,
            _ => return,
        };
        let Ok(text) = std::str::from_utf8(data) else { return };
        let chars = match text {
            "\x08" | "\x7f" => chars.saturating_sub(1),
            _ if text.chars().any(char::is_control) => return,
            _ => chars + text.chars().count(),
        };
        self.broadcast_suffix = Some(BroadcastSuffix {
            source: source.weak_self.clone(), attempt: source.connection_attempt,
            source_version: source.sink.input_version(),
            version: self.sink.input_version(), chars,
        });
    }

    fn keyboard_write(
        &mut self,
        action: &EncodedKeyAction,
        marked_sensitive: bool,
        broadcast: bool,
        cx: &mut Context<Self>,
    ) {
        match action {
            EncodedKeyAction::SendBytes(data) => {
                self.keyboard_write_bytes(data.clone(), marked_sensitive, broadcast, None, cx)
            }
            EncodedKeyAction::Win32 {
                record, logical, ..
            } => {
                if marked_sensitive {
                    self.history_prompt = None;
                    if self.config.scrolls_for_input(logical) {
                        self.engine.scroll_to_bottom();
                    }
                } else if !logical.is_empty() {
                    self.note_input_in_current_terminal(logical, cx);
                }
                if logical.as_ref() == [3] {
                    self.history_prompt = None;
                    self.engine.set_explicit_sensitive_input(false);
                }
                self.sink.send_key_record(
                    record.clone(),
                    logical.clone(),
                    marked_sensitive || self.keyboard_sensitive(),
                    !broadcast,
                );
                cx.notify();
            }
            EncodedKeyAction::Interrupt => {
                if self.config.scrolls_for_input(&[3]) {
                    self.engine.scroll_to_bottom();
                }
                self.history_prompt = None;
                self.note_typed_input(&[3], cx);
                self.engine.set_explicit_sensitive_input(false);
                self.engine.arm_interrupt_display_gate(&self.protocol);
                self.sink.send_interrupt();
                cx.notify();
            }
            _ => {}
        }
    }

    fn keyboard_write_bytes(
        &mut self,
        data: Bytes,
        marked_sensitive: bool,
        broadcast: bool,
        text_kind: Option<TextInputKind>,
        cx: &mut Context<Self>,
    ) {
        // Only a bare legacy DEL is remapped. Preserve Alt+Backspace, Kitty
        // sequences and paste data. Each broadcast receiver owns its policy.
        let data = if self.ctrl_h_backspace && data.as_ref() == [0x7f] {
            Bytes::from_static(b"\x08")
        } else {
            data
        };
        if marked_sensitive {
            self.history_prompt = None;
            if self.config.scrolls_for_input(&data) {
                self.engine.scroll_to_bottom();
            }
        } else if !self.note_input_in_current_terminal(&data, cx) {
            return;
        }
        let sensitive = marked_sensitive || self.keyboard_sensitive();
        if broadcast {
            self.sink.send_broadcast_input(data, sensitive);
        } else if let Some(kind) = text_kind {
            self.sink.send_user_text(data, sensitive, kind);
        } else {
            self.sink.send_user_input(data, sensitive);
        }
        cx.notify();
    }

    pub(crate) fn send_keyboard_press(
        &mut self,
        stroke: &Keystroke,
        phase: kitty::KeyPhase,
        action: EncodedKeyAction,
        cx: &mut Context<Self>,
    ) -> KeyRecipients {
        let sensitive = self.keyboard_sensitive();
        if matches!(
            &action,
            EncodedKeyAction::SendBytes(_) | EncodedKeyAction::Win32 { .. }
        ) {
            self.clear_typed_selection_if_needed(cx);
        }
        let previous = self.sink.input_version();
        self.keyboard_write(&action, sensitive, false, cx);
        let kitty_stroke = kitty_release_stroke(stroke, &action);
        let mut received = KeyRecipients::default();
        let config = self.resolved_config(cx);
        received.local_release = if let EncodedKeyAction::Win32 { epoch, .. } = &action {
            Some(Release::Win32(*epoch))
        } else if self.engine.win32_epoch().is_some() {
            None
        } else {
            kitty::encode(
                &kitty_stroke,
                self.engine.mode(),
                kitty::KeyPhase::Release,
                config.alt_as_meta,
                config.kitty_keyboard_protocol,
            )
            .map(|_| Release::Kitty)
        };
        let bypass = self.compose.allow_broadcast_during_password;
        let Some(bus) = &self.broadcast else {
            return received;
        };
        let alt_screen = self.engine.mode().contains(TermMode::ALT_SCREEN);
        if crate::broadcast_policy::is_kitty_broadcast_sensitive_suppressed(
            sensitive,
            Some(self.engine.sensitive_input_source()),
            bypass,
            alt_screen,
        ) {
            return received;
        }
        for target in bus.keyboard_peers(&self.session_id) {
            match target {
                KeyboardPeer::Session(weak) => {
                    let Some(target) = weak.upgrade() else {
                        continue;
                    };
                    let paired = target.update(cx, |dest, cx| {
                        if dest.status != SessionStatus::Connected
                            || (dest.keyboard_sensitive() && !bypass)
                        {
                            return None;
                        }
                        let config = dest.resolved_config(cx);
                        let mode = dest.engine.mode();
                        let input = win32::encode(
                            stroke,
                            &config,
                            KeyEncodingMode {
                                app_cursor: mode.contains(TermMode::APP_CURSOR),
                                alt_screen: mode.contains(TermMode::ALT_SCREEN),
                                kitty_mode: mode,
                                key_phase: phase,
                                is_macos: cfg!(target_os = "macos"),
                                has_selection: false,
                            },
                            !cx.has_global::<crate::input::font_zoom::Bindings>(),
                            dest.engine.win32_epoch(),
                        );
                        if !matches!(
                            input,
                            EncodedKeyAction::SendBytes(_)
                                | EncodedKeyAction::Win32 { .. }
                                | EncodedKeyAction::Interrupt
                        ) {
                            return None;
                        }
                        let mark = sensitive || dest.keyboard_sensitive();
                        dest.receive_key(self, previous, &input, mark, cx);
                        if let EncodedKeyAction::Win32 { epoch, .. } = &input {
                            return Some(Release::Win32(*epoch));
                        }
                        if dest.engine.win32_epoch().is_some() {
                            return None;
                        }
                        let peer_kitty_stroke = kitty_release_stroke(stroke, &input);
                        kitty::encode(
                            &peer_kitty_stroke,
                            mode,
                            kitty::KeyPhase::Release,
                            config.alt_as_meta,
                            config.kitty_keyboard_protocol,
                        )
                        .map(|_| Release::Kitty)
                    });
                    if let Some(release) = paired {
                        received.peers.push((weak, release));
                    }
                }
                KeyboardPeer::Sink(sink, private) if bypass || !private => match &action {
                    EncodedKeyAction::SendBytes(data) => {
                        sink.send_broadcast_input(data.clone(), sensitive || private)
                    }
                    EncodedKeyAction::Win32 { logical, .. } if !logical.is_empty() => {
                        sink.send_broadcast_input(logical.clone(), sensitive || private)
                    }
                    EncodedKeyAction::Interrupt => sink.send_interrupt(),
                    _ => {}
                },
                _ => {}
            }
        }
        received
    }

    fn encoded_composition(&self, text: &str) -> Bytes {
        let encoded = if self.engine.win32_epoch().is_none() && self.config.kitty_keyboard_protocol
        {
            kitty::composition(self.engine.mode(), text)
        } else {
            None
        };
        Bytes::from(encoded.unwrap_or_else(|| text.to_owned()))
    }

    pub(crate) fn send_composition_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.clear_typed_selection_if_needed(cx);
        let source_sensitive = self.keyboard_sensitive();
        let data = self.encoded_composition(text);
        let previous = self.sink.input_version();
        self.keyboard_write_bytes(
            data.clone(),
            source_sensitive,
            false,
            Some(TextInputKind::Composition),
            cx,
        );
        let bypass = self.compose.allow_broadcast_during_password;
        let Some(bus) = &self.broadcast else { return };
        if !crate::broadcast_policy::should_broadcast_during_sensitive_prompt(
            crate::broadcast_policy::BroadcastSensitivePromptInput {
                sensitive_prompt_active: source_sensitive,
                broadcast_password_bypass: bypass,
                sensitive_prompt_source: Some(self.engine.sensitive_input_source()),
                alternate_screen: self.engine.mode().contains(TermMode::ALT_SCREEN),
            },
        ) {
            return;
        }
        for peer in bus.keyboard_peers(&self.session_id) {
            match peer {
                KeyboardPeer::Session(weak) => {
                    if let Some(peer) = weak.upgrade() {
                        peer.update(cx, |dest, cx| {
                            let private = dest.keyboard_sensitive();
                            if dest.status == SessionStatus::Connected && (!private || bypass) {
                                let data = dest.encoded_composition(text);
                                dest.receive_key(
                                    self, previous,
                                    &EncodedKeyAction::SendBytes(data),
                                    source_sensitive || private,
                                    cx,
                                );
                            }
                        });
                    }
                }
                KeyboardPeer::Sink(sink, private) if !private || bypass => {
                    sink.send_broadcast_input(data.clone(), source_sensitive || private)
                }
                _ => {}
            }
        }
    }

    pub(crate) fn send_keyboard_release(
        &mut self,
        stroke: &Keystroke,
        pressed: KeyRecipients,
        cx: &mut Context<Self>,
    ) {
        let source_sensitive = self.keyboard_sensitive();
        if let Some(release) = pressed.local_release {
            self.write_release(stroke, source_sensitive, release, cx);
        }
        for (peer, release) in pressed.peers {
            if let Some(peer) = peer.upgrade() {
                peer.update(cx, |dest, cx| {
                    if dest.status == SessionStatus::Connected {
                        dest.write_release(stroke, source_sensitive, release, cx);
                    }
                });
            }
        }
    }

    fn write_release(
        &mut self,
        stroke: &Keystroke,
        source_sensitive: bool,
        release: Release,
        cx: &mut Context<Self>,
    ) {
        match (release, self.engine.win32_epoch()) {
            (Release::Win32(pressed), Some(active)) if pressed == active => {
                if let Some(record) = win32::record(stroke, false) {
                    self.sink.send_key_record(
                        record,
                        Bytes::new(),
                        source_sensitive || self.keyboard_sensitive(),
                        false,
                    );
                }
                return;
            }
            (Release::Kitty, None) => {}
            _ => return,
        }
        let config = self.resolved_config(cx);
        let release_stroke = if cfg!(target_os = "macos")
            && crate::input::is_mac_command_period_interrupt_chord(stroke)
        {
            normalized_ctrl_c_stroke()
        } else {
            stroke.clone()
        };
        if let Some(data) = kitty::encode(
            &release_stroke,
            self.engine.mode(),
            kitty::KeyPhase::Release,
            config.alt_as_meta,
            config.kitty_keyboard_protocol,
        ) {
            // Releases have no text, and never enter command history.
            self.sink.send_broadcast_input(
                Bytes::from(data),
                source_sensitive || self.keyboard_sensitive(),
            );
        }
    }
}

fn normalized_ctrl_c_stroke() -> Keystroke {
    Keystroke {
        modifiers: gpui_kit::Modifiers {
            control: true,
            ..Default::default()
        },
        key: "c".to_owned(),
        key_char: None,
    }
}

fn kitty_release_stroke(stroke: &Keystroke, action: &EncodedKeyAction) -> Keystroke {
    if matches!(action, EncodedKeyAction::Interrupt)
        && crate::input::is_mac_command_period_interrupt_chord(stroke)
    {
        normalized_ctrl_c_stroke()
    } else {
        stroke.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::term::TermMode;

    #[test]
    fn cmd_period_release_normalizes_to_ctrl_c_in_kitty_mode() {
        let cmd_dot = Keystroke {
            modifiers: gpui_kit::Modifiers {
                platform: true,
                ..Default::default()
            },
            key: ".".to_owned(),
            key_char: Some(".".to_owned()),
        };
        let normalized = kitty_release_stroke(&cmd_dot, &EncodedKeyAction::Interrupt);
        assert_eq!(normalized.key, "c");
        assert!(normalized.modifiers.control);
        assert!(!normalized.modifiers.platform);

        let encoded = kitty::encode(
            &normalized,
            TermMode::KITTY_KEYBOARD_PROTOCOL | TermMode::REPORT_EVENT_TYPES,
            kitty::KeyPhase::Release,
            false,
            true,
        )
        .unwrap();
        assert_eq!(encoded, "\x1b[99;5:3u");

        let plain = kitty_release_stroke(
            &cmd_dot,
            &EncodedKeyAction::SendBytes(Bytes::from_static(b".")),
        );
        assert_eq!(plain.key, ".");
        assert!(plain.modifiers.platform);
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod keyboard_session_tests;
