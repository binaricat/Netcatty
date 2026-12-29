use super::*;

/// Render the active SFTP modal dialog using `netcatty_ui::NcDialog`.
pub fn render_sftp_modal<V: 'static>(
    tokens: &NetcattyTokens,
    state: &SftpWorkspaceState,
    modal: &SftpModalState,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let tokens=&tokens.security_surface();
    let ui_tokens = to_ui_tokens(tokens);
    // A peer can resolve this prompt between rendering and activation.
    let prompt = match modal {
        SftpModalState::Conflict { items, .. } => items.first()
            .and_then(|item| state.conflict_prompt(&item.transfer_id)).cloned(),
        _ => None,
    };
    let on_action = move |v: &mut V, action, w: &mut Window, cx: &mut Context<V>| {
        let action = match &prompt {
            Some(prompt) => SftpAction::ForConflict(prompt.clone(), Box::new(action)),
            None => action,
        };
        on_action(v, action, w, cx);
    };
    let on_esc = on_action.clone();
    let ignore_escape = matches!(modal, SftpModalState::Credentials { kind: SftpCredentialKind::KeyboardInteractive, .. });
    let escape_action = match modal {
        SftpModalState::HostKeyVerification { request, .. } => SftpAction::DismissHostKeyVerification(*request),
        // Radix dismisses Move To during document capture, before the
        // suggestion input sees Escape. The native copy picker has two levels.
        SftpModalState::MoveCopy { is_copy: true, suggestions, .. } if !suggestions.is_empty() => SftpAction::DismissMoveSuggestions,
        SftpModalState::ArchiveCreate { format_open: true, .. } => SftpAction::CloseArchiveFormat,
        _ => SftpAction::CloseModal,
    };
    super::super::register_input_dismiss_binding(cx);
    let cancel_input = on_esc.clone();
    let cancel_action = escape_action.clone();
    let messages = crate::chrome::i18n::Messages::current(cx);

    div()
        .id("sftp-modal-layer")
        .absolute()
        .inset_0()
        .key_context("SftpDismissible")
        .on_action(cx.listener(move |view, _: &super::super::DismissSftpInputOverlay, window, cx| {
            cx.stop_propagation();
            if !ignore_escape {
                cancel_input(view, cancel_action.clone(), window, cx);
            }
        }))
        .on_key_down(cx.listener(move |view, ev: &KeyDownEvent, window, cx| {
            if ev.keystroke.key == "escape" {
                cx.stop_propagation();
                if !ignore_escape {
                    on_esc(view, escape_action.clone(), window, cx);
                }
            }
        }))
        .child(match modal {
            SftpModalState::Credentials {request,kind,title,instructions,fields,..}=>{
                let weak=cx.weak_entity();
                let request=*request;
                super::super::credentials::CredentialsDialog::new(request,*kind,title.clone(),instructions.clone(),fields.clone(),ui_tokens,state.totp_for_challenge(request),move |values,window,cx|{
                    let _=weak.update(cx,|view,cx| on_action(view,SftpAction::AnswerCredentials{request,values},window,cx));
                }).into_any_element()
            }
            SftpModalState::HostKeyVerification { request, hostname, port, fingerprint, key_type, disputed, previous_fingerprint, progress_logs, .. } => {
                let request = *request;
                let close = on_action.clone();
                let changed = *disputed || previous_fingerprint.is_some();
                let title = messages.text(if *disputed { "terminal.hostKey.disputedTitle" } else if changed { "terminal.hostKey.changedTitle" } else { "terminal.hostKey.unknownTitle" });
                let description = messages.format(if *disputed { "terminal.hostKey.disputedDescription" } else if changed { "terminal.hostKey.changedDescription" } else { "terminal.hostKey.unknownDescription" }, &[("host", hostname)]);
                let address = format!("{hostname}:{port}");
                let mut body = div().flex().flex_col().gap(px(8.0))
                    .child(div().id("sftp-host-key-address").role(Role::Label)
                        .aria_value(address.clone()).child(address))
                    .child(messages.format("terminal.hostKey.fingerprintLabel", &[("keyType", key_type)]))
                    .child(div().p(px(12.0)).rounded(px(8.0)).border_1().border_color(tokens.border.alpha(0.5))
                        .id("sftp-host-key-fingerprint").role(Role::Label).aria_value(fingerprint.clone())
                        .font_family(MONO_FONT_FAMILY).text_xs().child(fingerprint.clone()));
                if let Some(saved) = previous_fingerprint {
                    body = body.child(div().flex().flex_col().p(px(12.0)).gap(px(4.0)).rounded(px(8.0))
                        .border_1().border_color(tokens.destructive.alpha(0.25)).bg(tokens.destructive.alpha(0.08))
                        .child(div().text_size(px(11.0)).child(messages.text("terminal.hostKey.savedFingerprintLabel")))
                        .child(div().id("sftp-host-key-previous").role(Role::Label).aria_value(saved.clone())
                            .font_family(MONO_FONT_FAMILY).text_xs().child(saved.clone())));
                }
                body = body.child(div().text_xs().text_color(tokens.muted_foreground).child(
                    messages.text(if changed { "terminal.hostKey.changedHint" } else { "terminal.hostKey.unknownHint" })));
                if !progress_logs.is_empty() {
                    body = body.child(div().id("sftp-host-key-logs").max_h(px(176.0)).overflow_y_scroll()
                        .text_xs().children(progress_logs.iter().map(|line| div().child(line.clone()))));
                }
                let weak = cx.weak_entity();
                let decide = on_action.clone();
                let buttons = host_key::HostKeyButtons::new(
                    request, ui_tokens,
                    [messages.text("common.close"), messages.text("common.continue"),
                     messages.text(if changed { "terminal.hostKey.updateAndContinue" } else { "terminal.hostKey.addAndContinue" })],
                    move |action, window, cx| {
                        let _ = weak.update(cx, |view, cx| decide(view, action, window, cx));
                    },
                );
                NcDialog::new("sftp-host-key-verification", title, &ui_tokens)
                    .hide_close_button(true)
                    .width(512.0)
                    .description(description)
                    .on_dismiss({
                        let weak = cx.weak_entity();
                        move |window, cx| {
                            let _ = weak.update(cx, |view, cx| close(view,
                                SftpAction::DismissHostKeyVerification(request), window, cx));
                        }
                    })
                    .child(body)
                    .footer(buttons)
                    .into_any_element()
            }
            SftpModalState::Chmod { file_name, mode, mutation, error, loaded, .. } => {
                permissions::PermissionsDialog {
                    request: mutation.id,
                    tokens: *tokens,
                    file_name: file_name.clone(),
                    mode: *mode,
                    loaded: *loaded,
                    busy: mutation.busy,
                    error: error.clone(),
                    dispatch: modal_dispatch(cx, on_action),
                }.into_any_element()
            }
            SftpModalState::ArchiveCreate { directory,source_names,archive_name,format,format_open,highlighted_format,mutation,error,.. } =>
                render_archive_create_modal(tokens,&ui_tokens,directory,source_names,archive_name,*format,*format_open,*highlighted_format,mutation,error.as_deref(),on_action,cx).into_any_element(),
            SftpModalState::Conflict { items, apply_to_all } => {
                conflict::ConflictDialog::new(*tokens, items, *apply_to_all, modal_dispatch(cx, on_action))
                    .map(IntoElement::into_any_element)
                    .unwrap_or_else(|| div().into_any_element())
            }
            SftpModalState::MoveCopy {
                mutation,
                target_dir,
                suggestions,
                selected,
                is_copy,
                error,
                ..
            } => render_move_copy_modal(
                tokens,
                &ui_tokens,
                suggestions,
                *selected,
                mutation,
                target_dir,
                *is_copy,
                error.as_deref(),
                on_action,
                cx,
            )
            .into_any_element(),
            SftpModalState::NewEntry { side, tab_id, mutation, name, .. } if mutation.confirm_overwrite => {
                let weak = cx.weak_entity();
                // The user may have switched tabs while the existence check ran.
                let host = state.pane(*side).tabs.iter().find(|t| t.id == *tab_id)
                    .map_or("", |t| t.label.as_str());
                confirmation::FileConfirmation::new(
                    SharedString::from(format!("sftp-overwrite-focus-{}", mutation.id)),
                    NcDialog::new("sftp-file-overwrite", messages.text("sftp.overwrite.title"), &ui_tokens)
                        .map(|dialog| entry_dialog_header(dialog, host, tokens))
                        .width(384.)
                        .description(messages.format("sftp.overwrite.desc", &[("name", crate::chrome::sftp::state::trim_path_input(name))])),
                    confirmation_button("sftp-overwrite-cancel", messages.text("common.cancel"), NcButtonVariant::Outline, &ui_tokens)
                        .size(NcButtonSize::Default),
                    confirmation_button("sftp-overwrite-confirm", messages.text("sftp.overwrite.confirm"), NcButtonVariant::Destructive, &ui_tokens)
                        .size(NcButtonSize::Default).loading(mutation.busy),
                    SftpAction::CancelFileOverwrite,
                    SftpAction::ConfirmFileOverwrite,
                    std::rc::Rc::new(move |action, window, cx| {
                        let _ = weak.update(cx, |view, cx| on_action(view, action, window, cx));
                    }),
                ).busy(mutation.busy).into_any_element()
            }
            SftpModalState::NewEntry {
                side,
                tab_id,
                is_folder,
                name,
                mutation,
                error,
                ..
            } => render_new_entry_modal(
                tokens,
                &ui_tokens,
                state.pane(*side).tabs.iter().find(|t| t.id == *tab_id).map_or("", |t| t.label.as_str()),
                *is_folder,
                name,
                mutation.id,
                mutation.busy,
                error.as_deref(),
                on_action,
                cx,
            )
            .into_any_element(),
            SftpModalState::Rename {
                side,
                tab_id,
                new_name,
                mutation,
                error,
                ..
            } => render_rename_modal(
                tokens,
                &ui_tokens,
                state.pane(*side).tabs.iter().find(|t| t.id == *tab_id).map_or("", |t| t.label.as_str()),
                new_name,
                mutation.id,
                mutation.busy,
                error.as_deref(),
                on_action,
                cx,
            )
            .into_any_element(),
            SftpModalState::ClipboardUpload {
                request,
                directory,
                paths,
                ..
            } => {
                let weak = cx.weak_entity();
                clipboard_upload::ClipboardUploadDialog::new(
                    *request,
                    directory.clone(),
                    paths,
                    ui_tokens,
                    move |action, window, cx| {
                        let _ = weak.update(cx, |view, cx| on_action(view, action, window, cx));
                    },
                )
                .into_any_element()
            }
            SftpModalState::BookmarkRemoval { side, bookmark, .. } => {
                let title = messages.text("sftp.bookmark.remove");
                confirmation::FileConfirmation::new(
                    "sftp-bookmark-removal-focus",
                    NcDialog::new("sftp-bookmark-removal", title, &ui_tokens)
                        .shadcn_layout()
                        .width(384.)
                        .description(messages.format("sftp.bookmark.removeConfirm", &[("path", &bookmark.path)])),
                    confirmation_button("sftp-bm-cancel", messages.text("common.cancel"), NcButtonVariant::Outline, &ui_tokens)
                        .size(NcButtonSize::Default),
                    confirmation_button("sftp-bm-confirm", title, NcButtonVariant::Destructive, &ui_tokens)
                        .size(NcButtonSize::Default),
                    SftpAction::CloseModal,
                    SftpAction::DeleteBookmark { side: *side, global: bookmark.global, bookmark_id: bookmark.id.clone() },
                    modal_dispatch(cx, on_action),
                ).focus_cancel().into_any_element()
            }
            SftpModalState::DeleteConfirm {
                directory,
                host_label,
                targets,
                is_deleting,
                error,
                ..
            } => render_delete_confirm_modal(
                tokens,
                &ui_tokens,
                directory,
                host_label,
                targets,
                *is_deleting,
                error.as_deref(),
                on_action,
                cx,
            )
            .into_any_element(),
        })
}

pub(super) fn modal_dispatch<V: 'static>(
    cx: &Context<V>,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + 'static,
) -> dialog_focus::DialogDispatch {
    let weak = cx.weak_entity();
    std::rc::Rc::new(move |action, window, cx| {
        let _ = weak.update(cx, |view, cx| on_action(view, action, window, cx));
    })
}

pub(super) fn dialog_button<V: 'static>(
    id: &'static str,
    label: &'static str,
    variant: NcButtonVariant,
    ui_tokens: &UiTokens,
    action: SftpAction,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &Context<V>,
) -> NcButton {
    let weak = cx.weak_entity();
    confirmation_button(id, label, variant, ui_tokens).on_click(move |_, window, cx| {
        let _ = weak.update(cx, |view, cx| on_action(view, action.clone(), window, cx));
    })
}

pub(super) fn confirmation_button(
    id: &'static str,
    label: &'static str,
    variant: NcButtonVariant,
    ui_tokens: &UiTokens,
) -> NcButton {
    NcButton::new(id, ui_tokens)
        .variant(variant)
        .size(NcButtonSize::Sm)
        .label(label)
        .accessibility_label(label)
}

pub(super) fn error_banner(tokens: &NetcattyTokens, message: &str) -> impl IntoElement {
    let message = message.to_owned();
    div()
        .id("sftp-modal-error")
        .role(Role::Alert)
        .aria_label(message.clone())
        .p(px(10.0))
        .rounded(px(RADIUS_MD))
        .bg(tokens.destructive.alpha(0.12))
        .border_1()
        .border_color(tokens.destructive.alpha(0.38))
        .text_size(px(12.0))
        .text_color(tokens.destructive)
        .child(message)
}

// Resolve the breakpoint during layout so resizing does not recreate the
// path input or discard an outstanding directory lookup.
#[derive(IntoElement)]
pub(super) struct DirectoryActionDialog {
    pub(super) dialog: NcDialog,
    pub(super) cancel: NcButton,
    pub(super) submit: NcButton,
}

impl RenderOnce for DirectoryActionDialog {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let compact = window.viewport_size().width < px(640.);
        self.dialog
            .horizontal_inset(0.)
            .width(if compact { 512. } else { 448. })
            .footer(
                div()
                    .flex()
                    .when(compact, |el| el.w_full().flex_col_reverse())
                    .when(!compact, |el| el.items_center().gap(px(8.)))
                    .child(self.cancel)
                    .child(self.submit),
            )
    }
}

fn render_archive_create_modal<V: 'static>(
    tokens: &NetcattyTokens,
    ui: &UiTokens,
    directory: &str,
    sources: &[String],
    name: &str,
    format: SftpArchiveFormat,
    format_open: bool,
    highlighted_format: SftpArchiveFormat,
    mutation: &super::super::state::EntryMutation,
    error: Option<&str>,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    use netcatty_ui::prelude::{NcSelectOption, NcSelectPopover, NcSelectTrigger};
    let m = crate::chrome::i18n::Messages::current(cx);
    let busy = mutation.busy;
    let confirm = mutation.confirm_overwrite;
    let dispatch = |act: SftpAction| {
        let owner = cx.weak_entity();
        let cb = on_action.clone();
        move |window: &mut Window, cx: &mut App| {
            let _ = owner.update(cx, |v, cx| cb(v, act.clone(), window, cx));
        }
    };
    let close = dispatch(SftpAction::CloseModal);
    let cancel = dispatch(SftpAction::CloseModal);
    let submit = dispatch(if confirm {
        SftpAction::ConfirmArchiveOverwrite
    } else {
        SftpAction::SubmitArchive
    });
    let toggle = dispatch(if format_open {
        SftpAction::CloseArchiveFormat
    } else {
        SftpAction::ToggleArchiveFormat
    });
    let dismiss = dispatch(SftpAction::CloseArchiveFormat);
    let trigger_bounds = std::rc::Rc::new(std::cell::Cell::new(Bounds::default()));
    let measured_bounds = trigger_bounds.clone();
    let keyboard = on_action.clone();
    let select = on_action.clone();
    let change = on_action.clone();
    let owner = cx.weak_entity();
    let dialog = NcDialog::new(
        "sftp-archive-create-dialog",
        m.text("sftp.archive.title"),
        ui,
    )
    .description(m.format(
        "sftp.archive.description",
        &[("count", &sources.len().to_string())],
    ))
    .shadcn_layout()
    .content_gap(16.)
    .dismiss_on_backdrop(!busy)
    .dismiss_on_escape(!busy)
    .hide_close_button(busy)
    .on_close(move |_, w, cx| close(w, cx))
    .child(
        NcField::new(m.text("sftp.archive.name"), ui).control(
            SftpBoundInput::new(
                format!("sftp.archive.name.{}", cx.entity_id()),
                name,
                "",
                ui,
                cx,
                move |v, val, w, cx| change(v, SftpAction::SetArchiveName(val), w, cx),
            )
            .size(NcInputSize::Default)
            .auto_focus(true)
            .select_on_open(mutation.id)
            .disabled(busy)
            .error(error.is_some())
            .on_enter(cx, move |v, _, w, cx| {
                if !confirm && !busy {
                    on_action(v, SftpAction::SubmitArchive, w, cx);
                }
            }),
        ),
    )
    .child(
        NcField::new(m.text("sftp.archive.format"), ui).control(
            div()
                .id("sftp-archive-format-field")
                .focusable()
                .tab_stop(!busy)
                .relative()
                .w_full()
                .on_key_down(cx.listener(move |view, ev: &KeyDownEvent, w, cx| {
                    if busy {
                        return;
                    }
                    let next = match (format_open, ev.keystroke.key.as_str()) {
                        (false, "enter" | "space" | "up" | "down") => {
                            SftpAction::ToggleArchiveFormat
                        }
                        (true, "escape") => SftpAction::CloseArchiveFormat,
                        (true, "enter" | "space") => {
                            SftpAction::SetArchiveFormat(highlighted_format)
                        }
                        (true, "up" | "home") => {
                            SftpAction::HighlightArchiveFormat(SftpArchiveFormat::TarGz)
                        }
                        (true, "down" | "end") => {
                            SftpAction::HighlightArchiveFormat(SftpArchiveFormat::Zip)
                        }
                        (_, key) if key.chars().count() == 1 => {
                            let mods = ev.keystroke.modifiers;
                            if mods.control || mods.alt || mods.platform {
                                return;
                            }
                            SftpAction::TypeArchiveFormat(key.chars().next().unwrap())
                        }
                        _ => return,
                    };
                    cx.stop_propagation();
                    keyboard(view, next, w, cx);
                }))
                .child(canvas(move |bounds, _, _| measured_bounds.set(bounds), |_, _, _, _| {})
                    .absolute().inset_0())
                .child(
                    NcSelectTrigger::new("sftp-archive-format", format.label(), ui)
                        .open(format_open)
                        .disabled(busy)
                        .on_click(move |_, w, cx| toggle(w, cx)),
                )
                .when(format_open, |el| {
                    el.child(
                        NcSelectPopover::new(
                            "sftp-archive-formats",
                            vec![
                                NcSelectOption::new("TAR.GZ", "TAR.GZ"),
                                NcSelectOption::new("ZIP", "ZIP"),
                            ],
                            ui,
                        )
                        .trigger_bounds(trigger_bounds)
                        .selected(format.label())
                        .active_index(Some(if highlighted_format == SftpArchiveFormat::Zip {
                            1
                        } else {
                            0
                        }))
                        .in_dialog()
                        .on_close(dismiss)
                        .on_select(move |value, w, cx| {
                            let fmt = if value.as_ref() == "ZIP" {
                                SftpArchiveFormat::Zip
                            } else {
                                SftpArchiveFormat::TarGz
                            };
                            let _ = owner.update(cx, |v, cx| {
                                select(v, SftpAction::SetArchiveFormat(fmt), w, cx)
                            });
                        }),
                    )
                }),
        ),
    )
    .child(
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .w_full()
            .min_w_0()
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(tokens.muted_foreground)
            .child(m.text("sftp.archive.destination"))
            .child(
                div()
                    .debug_selector(|| "sftp-archive-destination".into())
                    .font_family(MONO_FONT_FAMILY)
                    .whitespace_normal()
                    .child(directory.to_owned()),
            ),
    )
    .when_some(error, |el, e| {
        let message = if e == "sftp.archive.invalidSelection" {
            m.text("sftp.archive.invalidSelection")
        } else {
            e
        };
        el.child(
            div()
                .id("sftp-archive-error")
                .debug_selector(|| "sftp-archive-error".into())
                .role(Role::Alert)
                .aria_label(message.to_owned())
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(tokens.destructive)
                .child(message.to_owned()),
        )
    })
    .when(confirm, |el| {
        let title = m.text("sftp.archive.overwriteTitle");
        let description = m.format("sftp.archive.overwriteDescription", &[("name", name)]);
        el.child(
            div()
                .id("sftp-archive-overwrite")
                .debug_selector(|| "sftp-archive-overwrite".into())
                .role(Role::Alert)
                .aria_label(format!("{title} {description}"))
                .flex()
                .flex_col()
                .gap(px(4.))
                .p(px(12.))
                .rounded(px(RADIUS_MD))
                .border_1()
                .border_color(tokens.destructive.alpha(0.30))
                .bg(tokens.destructive.alpha(0.05))
                .text_size(px(14.))
                .line_height(px(20.))
                .child(div().font_weight(FontWeight::MEDIUM).child(title))
                .child(div().text_color(tokens.muted_foreground).child(description)),
        )
    });
    let cancel = NcButton::new("sftp-arch-cancel", ui)
        .variant(NcButtonVariant::Outline)
        .size(NcButtonSize::Sm)
        .font_size(px(14.))
        .label(m.text("common.cancel"))
        .disabled(busy)
        .on_click(move |_, w, cx| cancel(w, cx));
    let submit = NcButton::new("sftp-arch-submit", ui)
        .variant(if confirm {
            NcButtonVariant::Destructive
        } else {
            NcButtonVariant::Default
        })
        .size(NcButtonSize::Sm)
        .font_size(px(14.))
        .label(m.text(if busy {
            "sftp.archive.creating"
        } else if confirm {
            "sftp.archive.overwrite"
        } else {
            "sftp.archive.create"
        }))
        .loading(busy)
        .disabled(busy || super::super::state::trim_path_input(name).is_empty() || sources.is_empty())
        .on_click(move |_, w, cx| submit(w, cx));
    DirectoryActionDialog { dialog, cancel, submit }
}
