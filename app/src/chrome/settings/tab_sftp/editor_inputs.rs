use super::*;
use gpui_kit::component::input::{InputEvent, InputState};

pub(super) fn subscribe(
    path: &Entity<InputState>,
    args: &Entity<InputState>,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    let weak = cx.weak_entity();
    window.use_keyed_state("settings.sftp.editor_subscriptions", cx, |window, cx| {
        [path, args].map(|input| {
            let weak = weak.clone();
            cx.subscribe_in(input, window, move |_, field, event, window, cx| {
                if !matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. })
                    || field.read(cx).is_composing()
                {
                    return;
                }
                let _ = weak.update(cx, |v, cx| {
                    if sync(v, cx) {
                        v.persist_settings(cx);
                    }
                    let ed = &v.state.sftp_external_editor;
                    UiInputRegistry::set_value(
                        "settings.sftp.external_editor.bin",
                        &ed.binary_path,
                        window,
                        cx,
                    );
                    UiInputRegistry::set_value(
                        "settings.sftp.external_editor.args",
                        &ed.args,
                        window,
                        cx,
                    );
                    cx.notify();
                });
            })
        })
    });
}

pub(in crate::chrome::settings) fn sync(view: &mut SettingsWindowView, cx: &App) -> bool {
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
                let preset = view.state.sftp_external_editor.preset.clone();
                let picked = crate::chrome::editor::application_picker::choose(window, cx);
                cx.spawn_in(window, async move |this, cx| {
                    let result = picked.await;
                    let _ = this.update_in(cx, |view, w, cx| {
                        view.state.sftp_assoc_picking = false;
                        cx.notify();
                        if view.state.sftp_external_editor.preset != preset {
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
                        view.state.sftp_external_editor.binary_path = path.clone();
                        UiInputRegistry::set_value(
                            "settings.sftp.external_editor.bin",
                            &path,
                            w,
                            cx,
                        );
                        view.persist_settings(cx);
                    });
                })
                .detach();
            })),
    )
}
