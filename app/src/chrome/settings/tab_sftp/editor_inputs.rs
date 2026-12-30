use super::*;

impl SettingsWindowView {
    pub(super) fn open_sftp_dialog(
        &mut self,
        editor: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.sftp_editor_open = editor;
        self.state.sftp_assoc_adding = !editor;
        UiInputRegistry::focus(
            if editor {
                "settings.sftp.external_editor.bin"
            } else {
                "settings.sftp.assoc.ext"
            },
            w,
            cx,
        );
        cx.notify();
    }

    pub(super) fn sftp_dialog(
        &self,
        mut fields: Vec<FocusHandle>,
        ui: &UiTokens,
        cx: &mut Context<Self>,
    ) -> NcDialog {
        let m = crate::chrome::i18n::Messages::current(cx);
        let (title, action, id) = if self.state.sftp_editor_open {
            (
                "settings.externalEditor.title",
                "common.save",
                "sftp-editor-save",
            )
        } else {
            (
                "settings.sftpFileAssociations.title",
                "common.add",
                "sftp-assoc-add-btn",
            )
        };
        let close = self.select_trigger("sftp-close", cx);
        let cancel = self.select_trigger("sftp-cancel", cx);
        let save = self.select_trigger(id, cx);
        fields.insert(0, close.clone());
        fields.extend([cancel.clone(), save.clone()]);
        NcDialog::new("sftp-dialog", m.text(title), ui)
            .width(510.)
            .scroll_within_viewport(24.)
            .confirm_keyboard(
                &close,
                cx.listener(move |v, e: &KeyDownEvent, w, cx| {
                    let Some(i) = fields.iter().position(|h| h.is_focused(w)) else {
                        return;
                    };
                    let n = fields.len();
                    match e.keystroke.key.as_str() {
                        "tab" => fields[(i + if e.keystroke.modifiers.shift {
                            n - 1
                        } else {
                            1
                        }) % n]
                            .focus(w, cx),
                        "enter" | "space" if !e.is_held && (i == 0 || i >= n - 2) => {
                            v.finish_sftp_dialog(i == n - 1, w, cx)
                        }
                        _ => return,
                    }
                    w.prevent_default();
                    cx.stop_propagation();
                }),
            )
            .on_close(cx.listener(|v, _, w, cx| v.finish_sftp_dialog(false, w, cx)))
            .footer(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        NcButton::new("sftp-cancel", ui)
                            .track_focus(&cancel)
                            .variant(NcButtonVariant::Outline)
                            .label(m.text("common.cancel"))
                            .on_click(
                                cx.listener(|v, _, w, cx| v.finish_sftp_dialog(false, w, cx)),
                            ),
                    )
                    .child(
                        NcButton::new(id, ui)
                            .track_focus(&save)
                            .label(m.text(action))
                            .on_click(cx.listener(|v, _, w, cx| v.finish_sftp_dialog(true, w, cx))),
                    ),
            )
    }

    pub(in crate::chrome::settings) fn finish_sftp_dialog(
        &mut self,
        save: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let trigger = if self.state.sftp_editor_open {
            if save && sync(self, cx) {
                self.persist_settings(cx);
            }
            self.state.sftp_editor_open = false;
            UiInputRegistry::remove_prefix(self.input_owner, "settings.sftp.external_editor.", cx);
            "sftp-editor-edit"
        } else {
            if save {
                return lower_section::create_rule(self, w, cx);
            }
            self.state.sftp_assoc_adding = false;
            self.state.sftp_assoc_error = None;
            UiInputRegistry::remove_prefix(self.input_owner, "settings.sftp.assoc.", cx);
            "sftp-assoc-toggle"
        };
        self.select_trigger(trigger, cx).focus(w, cx);
        cx.notify();
    }
}

fn sync(view: &mut SettingsWindowView, cx: &App) -> bool {
    let id = view.input_owner;
    if !UiInputRegistry::contains(id, "settings.sftp.external_editor.bin", cx) {
        return false;
    }
    let editor = &mut view.state.sftp_external_editor;
    let path = UiInputRegistry::value(id, "settings.sftp.external_editor.bin", cx);
    let mut changed = editor.binary_path != path.trim();
    if changed {
        editor.binary_path = path.trim().to_owned();
    }
    if editor.preset == "Custom" {
        let raw = UiInputRegistry::value(id, "settings.sftp.external_editor.args", cx);
        let mut args = raw
            .split_whitespace()
            .take(32)
            .collect::<Vec<_>>()
            .join(" ");
        if args.is_empty() {
            args = "{sshUri}".into();
        }
        if args != editor.args {
            editor.args = args;
            changed = true;
        }
    }
    changed
}

pub(super) fn browse(
    view: &SettingsWindowView,
    ui: &UiTokens,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    let m = crate::chrome::i18n::Messages::current(cx);
    div().debug_selector(|| "sftp-editor-browse".into()).child(
        NcButton::new("sftp-ext-editor-browse", ui)
            .track_focus(&view.select_trigger("sftp-ext-editor-browse", cx))
            .variant(NcButtonVariant::Outline)
            .size(NcButtonSize::Sm)
            .font_size(px(14.))
            .height(px(36.))
            .label(m.text("settings.externalEditor.browse"))
            .disabled(view.state.sftp_assoc_picking)
            .on_click(cx.listener(|view, _, window, cx| {
                if view.state.sftp_assoc_picking {
                    return;
                }
                view.state.sftp_assoc_picking = true;
                cx.notify();
                let field = UiInputRegistry::input(
                    view.input_owner,
                    "settings.sftp.external_editor.bin",
                    cx,
                );
                let picked = crate::chrome::editor::application_picker::choose(window, cx);
                cx.spawn_in(window, async move |this, cx| {
                    let result = picked.await;
                    let _ = this.update_in(cx, |view, w, cx| {
                        view.state.sftp_assoc_picking = false;
                        cx.notify();
                        if !view.state.sftp_editor_open
                            || field
                                != UiInputRegistry::input(
                                    view.input_owner,
                                    "settings.sftp.external_editor.bin",
                                    cx,
                                )
                        {
                            return;
                        }
                        let path = match result {
                            Ok(Some(path))
                                if path.is_absolute()
                                    && (path.is_file()
                                        || (cfg!(target_os = "macos")
                                            && path.is_dir()
                                            && path.extension().is_some_and(|e| {
                                                e.eq_ignore_ascii_case("app")
                                            }))) =>
                            {
                                path
                            }
                            Err(error) => {
                                crate::chrome::overlays::toast_error(error.to_string(), None);
                                return;
                            }
                            _ => return,
                        };
                        let path = path.to_string_lossy().into_owned();
                        UiInputRegistry::set_value(
                            "settings.sftp.external_editor.bin",
                            &path,
                            w,
                            cx,
                        );
                    });
                })
                .detach();
            })),
    )
}
