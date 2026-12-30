use super::*;
use gpui_kit::ClipboardEntry;
use netcatty_domain::protocol::TerminalDropMode;

impl TerminalView {
    pub(super) fn paste_selection_key(&mut self, preview: Option<String>, cx: &mut Context<Self>) {
        if let Some(text) = preview.or_else(|| self.clipboard_selection(cx)) {
            self.paste_selected_text(&text, true, cx);
        }
    }

    pub(super) fn paste_selected_text(&mut self, text: &str, shortcut: bool, cx: &mut Context<Self>) {
        if text.is_empty() {
            return;
        }
        // A no-echo prompt remains visually unchanged after manual input.
        // Never rely on a menu focus change or a shortcut modifier to disarm
        // confirmation, or Enter could append the saved credential (#2198).
        self.password_assist = Default::default();
        self.dispatch_paste(text, shortcut, cx);
        cx.notify();
    }

    fn dispatch_paste(&mut self, text: &str, shortcut: bool, cx: &mut Context<Self>) {
        let sent = self.session.update(cx, |s, cx| s.paste_from_view(text, shortcut, cx));
        self.note_sent_paste(sent, cx);
    }

    pub(super) fn note_sent_paste(&mut self, sent: Option<Bytes>, cx: &mut Context<Self>) {
        // Match xterm's onData: reconcile with the normalized bytes, including
        // bracket delimiters, before a following Tab/Right can accept stale text.
        if let Some(data) = sent.as_deref().and_then(|bytes| std::str::from_utf8(bytes).ok()) {
            self.note_completion_input(data, cx);
        }
    }

    pub(super) fn can_upload_clipboard_image(&self, cx: &gpui_kit::App) -> bool {
        let session = self.session.read(cx);
        self.callbacks.on_clipboard_image.is_some()
            && session.protocol == "ssh"
            && session.status == SessionStatus::Connected
    }

    pub(super) fn paste_clipboard(
        &mut self,
        force_image: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session.read(cx).status != SessionStatus::Connected {
            return;
        }
        if self.history_preview.take().is_some() {
            cx.notify();
        }
        let local = self.session.read(cx).file_drop_policy.mode == TerminalDropMode::LocalPaths;
        let item = if force_image {
            cx.read_from_clipboard()
        } else if local {
            netcatty_ui::clipboard::read_with_files(cx)
        } else {
            netcatty_ui::clipboard::read_with_text_and_image(cx)
        };
        let entries = item.as_ref().map(|v| v.entries()).unwrap_or(&[]);
        let image = entries.iter().find_map(|e| match e {
            ClipboardEntry::Image(i) => Some(i),
            _ => None,
        });
        let auto_upload = cx
            .try_global::<crate::input::PastePreferences>()
            .is_some_and(|p| p.upload_image);
        if self.can_upload_clipboard_image(cx) && (force_image || (auto_upload && image.is_some()))
        {
            let id = self.session.read(cx).session_id.clone();
            if let Some(send) = &self.callbacks.on_clipboard_image {
                send(&id, image.cloned(), cx);
            }
        } else if !force_image {
            let text = entries
                .iter()
                .filter_map(|entry| match entry {
                    ClipboardEntry::String(s) => Some(s.text.as_str()),
                    _ => None,
                })
                .collect::<String>();
            let paths = if local {
                let files = entries.iter().filter_map(|entry| match entry {
                    ClipboardEntry::ExternalPaths(paths) => Some(&paths.0),
                    _ => None,
                });
                self.session.read(cx).desktop_file_paths(files.flatten())
            } else {
                String::new()
            };
            if !paths.is_empty() {
                self.session.update(cx, |s, cx| {
                    s.paste_clipboard_local_bytes(Bytes::from(paths), cx)
                });
            } else if local && image.is_some() && text.chars().all(crate::input::clipboard_whitespace) {
                self.session.update(cx, |s, cx| {
                    s.paste_clipboard_local_bytes(Bytes::from_static(&[0x16]), cx)
                });
            } else if !text.is_empty() {
                self.observe_manual_password_text(text.as_bytes(),cx);
                self.dispatch_paste(&text, false, cx);
            }
        }
        if !matches!(
            self.session.read(cx).active_prompt,
            Some(TerminalPrompt::MultilinePasteConfirm { .. })
        ) {
            self.claim_terminal_focus_if_allowed(window, cx);
        }
    }
}
