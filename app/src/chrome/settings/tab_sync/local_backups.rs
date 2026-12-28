use super::*;
use crate::theme::NetcattyTokens;
use gpui_kit::component::tooltip::Tooltip;

use netcatty_settings_core::backup_retention;

pub(crate) struct BackupControls {
    pub(crate) scroll: ScrollHandle,
    pub(crate) incomplete: std::collections::HashSet<[u8; 32]>,
    pub(crate) restore_cancel: FocusHandle,
    pub(crate) restore_apply: FocusHandle,
    pub(crate) restore_close: FocusHandle,
    pub(crate) restore_rows: std::cell::RefCell<std::collections::HashMap<std::path::PathBuf, FocusHandle>>,
    pub(crate) opener: FocusHandle,
    pub(crate) title: FocusHandle,
    pub(crate) edit: FocusHandle,
    clear: FocusHandle,
    folder: FocusHandle,
    refresh: FocusHandle,
    close: FocusHandle,
    cancel: FocusHandle,
    save: FocusHandle,
    dismiss: FocusHandle,
    pub(in crate::chrome::settings) keep: FocusHandle,
    pub(in crate::chrome::settings) remove: FocusHandle,
    pub(in crate::chrome::settings) close_clear: FocusHandle,
}

impl BackupControls {
    pub(crate) fn new(cx: &App) -> Self {
        Self {
            scroll: ScrollHandle::new(),
            incomplete: Default::default(),
            restore_cancel: cx.focus_handle(),
            restore_apply: cx.focus_handle(),
            restore_close: cx.focus_handle(),
            restore_rows: Default::default(),
            opener: cx.focus_handle(),
            title: cx.focus_handle(),
            edit: cx.focus_handle(),
            clear: cx.focus_handle(),
            folder: cx.focus_handle(),
            refresh: cx.focus_handle(),
            close: cx.focus_handle(),
            cancel: cx.focus_handle(),
            save: cx.focus_handle(),
            dismiss: cx.focus_handle(),
            keep: cx.focus_handle(),
            remove: cx.focus_handle(),
            close_clear: cx.focus_handle(),
        }
    }
}

fn cycle(order: &[&FocusHandle], back: bool, window: &mut Window, cx: &mut App) {
    let len = order.len();
    let current = order.iter().position(|handle| handle.is_focused(window));
    let next = match (current, back) {
        (Some(i), true) => (i + len - 1) % len,
        (Some(i), false) => (i + 1) % len,
        (None, true) => len - 1,
        (None, false) => 0,
    };
    window.focus(order[next], cx);
}

const RETENTION: &str = "settings.sync.backup_retention";

fn caption(text: impl Into<SharedString>, color: Hsla) -> Div {
    div()
        .text_size(px(12.))
        .line_height(px(17.))
        .text_color(color)
        .child(text.into())
}

fn notice(icon: IconName, text: &'static str, color: Hsla) -> Div {
    div()
        .flex()
        .items_start()
        .gap(px(8.))
        .text_color(color)
        .child(
            div()
                .flex_shrink_0()
                .mt(px(2.))
                .child(Icon::new(icon).size(px(14.))),
        )
        .child(caption(text, color).min_w_0().flex_1())
}

fn has_native_backups(view: &SettingsWindowView) -> bool {
    view.state.sync_backups.iter().any(|item| !item.is_electron())
}

fn actions(
    view: &SettingsWindowView,
    tokens: &NetcattyTokens,
    ui: &UiTokens,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    let m = crate::chrome::i18n::Messages::current(cx);
    let refresh = m.text("settings.system.refresh");
    let clear = m.text("cloudSync.localBackups.clear");
    div()
        .w_full()
        .flex()
        .items_center()
        .flex_wrap()
        .gap(px(4.))
        .when(has_native_backups(view), |bar| {
            bar.child(
                div()
                    .id("backup-clear-tip")
                    .tooltip(move |window, cx| Tooltip::new(clear).build(window, cx))
                    .child(
                        NcButton::new("sync-backups-clear", ui)
                            .track_focus(&view.backup_controls.clear)
                            .variant(NcButtonVariant::Ghost)
                            .size(NcButtonSize::IconSm)
                            .icon(IconName::Trash)
                            .icon_size(px(15.))
                            .accessibility_label(clear)
                            .text_colors(tokens.muted_foreground, tokens.destructive)
                            .on_click(cx.listener(|view, _, window, cx| {
                                window.focus(&view.backup_controls.keep, cx);
                                view.state.pending_clear_backups = true;
                                cx.notify();
                            })),
                    ),
            )
            .child(div().mx(px(4.)).w(px(1.)).h(px(16.)).bg(tokens.border))
        })
        .child(
            NcButton::new("sync-backups-open-folder", ui)
                .track_focus(&view.backup_controls.folder)
                .variant(NcButtonVariant::Ghost)
                .size(NcButtonSize::Compact)
                .icon(IconName::FolderOpen)
                .icon_size(px(15.))
                .gap_px(px(6.))
                .text_colors(tokens.muted_foreground, tokens.foreground)
                .label(m.text("settings.system.openFolder"))
                .on_click(cx.listener(|view, _, _, cx| view.open_local_backup_folder(cx))),
        )
        .child(div().flex_1())
        .child(
            NcButton::new("sync-backups-retention-open", ui)
                .track_focus(&view.backup_controls.edit)
                .variant(NcButtonVariant::Ghost)
                .size(NcButtonSize::Compact)
                .icon(IconName::SlidersHorizontal)
                .icon_size(px(15.))
                .gap_px(px(6.))
                .text_colors(tokens.muted_foreground, tokens.foreground)
                .label(m.text("cloudSync.localBackups.retentionTitle"))
                .on_click(
                    cx.listener(|view, _, window, cx| view.open_backup_retention(window, cx)),
                ),
        )
        .child(
            div()
                .id("backup-refresh-tip")
                .tooltip(move |window, cx| Tooltip::new(refresh).build(window, cx))
                .child(
                    NcButton::new("sync-backups-refresh", ui)
                        .track_focus(&view.backup_controls.refresh)
                        .variant(NcButtonVariant::Ghost)
                        .size(NcButtonSize::IconSm)
                        .icon(IconName::RefreshCw)
                        .icon_size(px(15.))
                        .text_colors(tokens.muted_foreground, tokens.foreground)
                        .accessibility_label(refresh)
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.reload_local_backups();
                            cx.notify();
                        })),
                ),
        )
}

pub(super) fn render_local_backups_panel(
    view: &SettingsWindowView,
    tokens: &NetcattyTokens,
    ui: &UiTokens,
    in_dialog: bool,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    let m = crate::chrome::i18n::Messages::current(cx);
    let backups = &view.state.sync_backups;
    let muted = tokens.muted_foreground;
    let restore_allowed =
        view.state.sync_master_key_unlocked && view.state.backup_encryption_available && !in_dialog;
    let mut panel = div().w_full().flex().flex_col().gap(px(14.));
    if !in_dialog {
        panel = panel
            .rounded(px(RADIUS_LG))
            .border_1()
            .border_color(tokens.border)
            .bg(tokens.card)
            .p(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(m.text("cloudSync.localBackups.title")),
                    )
                    .child(caption(m.text("cloudSync.localBackups.desc"), muted)),
            );
    }
    if !view.state.backup_encryption_available {
        panel = panel.child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(notice(
                    IconName::TriangleAlert,
                    m.text("cloudSync.localBackups.unavailableTitle"),
                    if ui.is_dark {
                        rgb(0xFBBF24).into()
                    } else {
                        rgb(0xB45309).into()
                    },
                ))
                .child(caption(
                    m.text("cloudSync.localBackups.unavailableDesc"),
                    muted,
                )),
        );
    }
    if backups.is_empty() {
        panel = panel.child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .pt(px(34.))
                .pb(px(32.))
                .gap(px(14.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(52.))
                        .rounded_full()
                        .bg(tokens.primary.alpha(0.09))
                        .child(
                            Icon::new(IconName::Archive)
                                .size(px(24.))
                                .text_color(tokens.primary),
                        ),
                )
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(m.text("cloudSync.localBackups.empty")),
                ),
        );
    } else {
        let mut rows = div()
            .w_full()
            .flex()
            .flex_col()
            .rounded(px(12.))
            .border_1()
            .border_color(tokens.border.alpha(0.75))
            .bg(tokens.card)
            .px(px(16.));
        // A refresh can insert a backup at the top while the confirmation is open.
        // Keep focus tied to the file, not the old row number.
        let mut previous = view.backup_controls.restore_rows.take();
        let mut handles = std::collections::HashMap::new();
        for (index, backup) in backups.iter().enumerate() {
            let reason = match backup.reason.as_str() {
                "before_restore" => m.text("cloudSync.localBackups.reason.beforeRestore"),
                "app_version_change" => m.text("cloudSync.localBackups.reason.appVersionChange"),
                other => crate::chrome::settings::sync_dialogs::local_backup_reason_text(other),
            };
            let counts = crate::chrome::settings::sync_dialogs::local_backup_counts_text(backup, m);
            let icon = if backup.reason == "before_restore" {
                IconName::RotateCcw
            } else {
                IconName::Archive
            };
            let timestamp = crate::chrome::settings::sync_dialogs::format_local_backup_time(
                backup.created_at_ms,
                m.locale(),
            );
            let heading = div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(timestamp),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .line_height(px(18.))
                        .rounded(px(5.))
                        .px(px(6.))
                        .bg(tokens.muted)
                        .text_color(muted)
                        .child(reason),
                )
                .when(backup.is_electron(), |row| {
                    let label = if view.backup_controls.incomplete.contains(&backup.file_digest) {
                        m.text("cloudSync.localBackups.incompatible")
                    } else {
                        m.text("cloudSync.localBackups.legacy")
                    };
                    row.child(caption(label.to_owned(), muted))
                })
                .when_some(backup.versions.sync_data_version, |row, version| {
                    row.child(caption(format!("v{version}"), muted))
                })
                .when_some(
                    backup
                        .versions
                        .source_app_version
                        .as_deref()
                        .zip(backup.versions.target_app_version.as_deref()),
                    |row, (from, to)| {
                        row.child(caption(
                            m.format(
                                "cloudSync.localBackups.versionChange",
                                &[("from", from), ("to", to)],
                            ),
                            muted,
                        ))
                    },
                );
            let mut row = div()
                .id(("sync-backup-row", index))
                .debug_selector(move || format!("sync-backup-row-{index}"))
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(12.))
                .py(px(13.))
                .when(index > 0, |row| {
                    row.border_t_1().border_color(tokens.border.alpha(0.6))
                })
                .child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .justify_center()
                        .size(px(34.))
                        .rounded(px(10.))
                        .bg(tokens.primary.alpha(0.09))
                        .child(Icon::new(icon).size(px(17.)).text_color(tokens.primary)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(heading)
                        .child(caption(counts, muted)),
                );
            if restore_allowed {
                let selected = backup.clone();
                let path = backup.path.clone();
                let focus = previous.remove(&path).unwrap_or_else(|| cx.focus_handle());
                handles.insert(path.clone(), focus.clone());
                row = row.child(
                    NcButton::new(SharedString::from(format!("sync-restore-{index}")), ui)
                        .accessibility_label(m.text("cloudSync.localBackups.restore"))
                        .track_focus(&focus)
                        .variant(NcButtonVariant::Outline)
                        .size(NcButtonSize::Compact)
                        .icon(IconName::RotateCcw)
                        .icon_size(px(14.))
                        .gap_px(px(6.))
                        .label(m.text("cloudSync.localBackups.restore"))
                        .on_click(cx.listener(move |view, _, w, cx| {
                            view.state.pending_restore = Some(selected.clone());
                            w.focus(&view.backup_controls.restore_cancel, cx);
                            cx.notify();
                        })),
                );
            }
            rows = rows.child(row);
        }
        view.backup_controls.restore_rows.replace(handles);
        panel = panel.child(rows);
    }
    if !in_dialog {
        if !backups.is_empty() {
            panel = panel.child(notice(
                IconName::Info,
                m.text("cloudSync.localBackups.folderWarning"),
                muted,
            ));
        }
        panel = panel.child(
            div()
                .border_t_1()
                .border_color(tokens.border)
                .pt(px(12.))
                .child(actions(view, tokens, ui, cx)),
        );
    }
    panel
}

pub(in crate::chrome::settings) fn render_backup_history_dialog(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> Option<AnyElement> {
    if view.state.sync_backup_retention_open {
        return Some(retention_dialog(view, window, cx));
    }
    if !view.state.sync_backup_history_open {
        return None;
    }
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let m = crate::chrome::i18n::Messages::current(cx);
    let entity = cx.entity();
    let populated = !view.state.sync_backups.is_empty();
    let mut dialog = NcDialog::new(
        "sync-backups-dialog",
        m.text("cloudSync.localBackups.title"),
        &ui,
    )
    .shadcn_layout()
    .width(640.)
    .bottom_padding(16.)
    .title_line_height(24.75)
    .body_inset(24.)
    .content_padding(
        0.,
        if view.backup_controls.scroll.max_offset().y > px(0.) {
            10.
        } else {
            0.
        },
        0.,
        0.,
    )
    .track_title_focus(&view.backup_controls.title)
    .track_body_scroll(&view.backup_controls.scroll)
    .confirm_keyboard(
        &view.backup_controls.close,
        cx.listener(|view, event: &KeyDownEvent, w, cx| {
            if view.state.pending_clear_backups {
                return;
            }
            let key = &event.keystroke;
            let f = &view.backup_controls;
            match key.key.as_str() {
                "tab"
                    if !key.modifiers.control && !key.modifiers.alt && !key.modifiers.platform =>
                {
                    let all = [&f.clear, &f.folder, &f.edit, &f.refresh, &f.close];
                    let start = usize::from(!has_native_backups(view));
                    cycle(&all[start..], key.modifiers.shift, w, cx);
                }
                "enter" | "space" if f.edit.is_focused(w) => view.open_backup_retention(w, cx),
                "enter" | "space" if f.refresh.is_focused(w) => view.reload_local_backups(),
                "enter" | "space" if f.folder.is_focused(w) => view.open_local_backup_folder(cx),
                "enter" | "space"
                    if f.clear.is_focused(w) && has_native_backups(view) =>
                {
                    w.focus(&f.keep, cx);
                    view.state.pending_clear_backups = true;
                }
                "enter" | "space" if f.close.is_focused(w) => {
                    w.focus(&f.opener, cx);
                    view.state.sync_backup_history_open = false;
                }
                _ => return,
            }
            w.prevent_default();
            cx.stop_propagation();
            cx.notify();
        }),
    )
    .when(populated, |d| {
        d.header_padding(24., 32., 0., 24.).content_gap(14.)
    })
    .max_height_fraction(0.85)
    .backdrop_alpha(0.3)
    .when(!populated, |dialog| {
        dialog.description(m.text("cloudSync.localBackups.desc"))
    })
    .on_dismiss(move |window, cx| {
        entity.update(cx, |view, cx| {
            if !view.state.pending_clear_backups {
                view.state.sync_backup_history_open = false;
                window.focus(&view.backup_controls.opener, cx);
                cx.notify();
            }
        });
    });
    if populated {
        dialog = dialog
            .title_suffix(format!("({})", view.state.sync_backups.len()))
            .header_note(notice(
                IconName::Lock,
                m.text("cloudSync.localBackups.lockedDesc"),
                tokens.muted_foreground,
            ));
    }
    Some(
        dialog
            .child(render_local_backups_panel(view, &tokens, &ui, true, cx))
            .footer(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .when(populated, |footer| {
                        footer.child(notice(
                            IconName::Info,
                            m.text("cloudSync.localBackups.folderWarning"),
                            tokens.muted_foreground,
                        ))
                    })
                    .child(
                        div()
                            .border_t_1()
                            .border_color(tokens.border)
                            .pt(px(12.))
                            .child(actions(view, &tokens, &ui, cx)),
                    ),
            )
            .into_any_element(),
    )
}

impl SettingsWindowView {
    pub(in crate::chrome::settings) fn finish_backup_restore(
        &mut self,
        apply: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.state.pending_restore.as_ref().map(|b| b.path.clone()) else { return };
        if apply {
            self.confirm_local_restore(cx);
        } else {
            self.state.pending_restore = None;
        }
        let f = &self.backup_controls;
        let rows = f.restore_rows.borrow();
        let visible = self.state.sync_backups.iter().any(|backup| backup.path == path);
        w.focus(rows.get(&path).filter(|_| visible).unwrap_or(&f.folder), cx);
        cx.notify();
    }

    pub(in crate::chrome::settings) fn backup_restore_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        let f = &self.backup_controls;
        match key.key.as_str() {
            "tab" => cycle(
                &[&f.restore_cancel, &f.restore_apply, &f.restore_close],
                key.modifiers.shift, w, cx,
            ),
            "escape" => self.finish_backup_restore(false, w, cx),
            "enter" | "space" => {
                if !event.is_held && key.modifiers == Modifiers::default() {
                    self.finish_backup_restore(f.restore_apply.is_focused(w), w, cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
        w.prevent_default();
    }

    pub(in crate::chrome::settings) fn finish_backup_clear(
        &mut self,
        confirmed: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.state.pending_clear_backups {
            return;
        }
        if confirmed {
            self.clear_local_backups(cx);
            if self.state.pending_clear_backups {
                w.focus(&self.backup_controls.keep, cx);
                return;
            }
        } else {
            self.state.pending_clear_backups = false;
        }
        let f = &self.backup_controls;
        w.focus(
            if !has_native_backups(self) {
                &f.folder
            } else {
                &f.clear
            },
            cx,
        );
        cx.notify();
    }

    pub(in crate::chrome::settings) fn backup_clear_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        let f = &self.backup_controls;
        match key.key.as_str() {
            "tab" if !key.modifiers.control && !key.modifiers.platform && !key.modifiers.alt => {
                cycle(
                    &[&f.keep, &f.remove, &f.close_clear],
                    key.modifiers.shift,
                    w,
                    cx,
                );
            }
            "escape" => self.finish_backup_clear(false, w, cx),
            "enter" | "space" if !event.is_held && key.modifiers == Modifiers::default() => {
                self.finish_backup_clear(f.remove.is_focused(w), w, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
        w.prevent_default();
    }

    pub(crate) fn open_backup_retention(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(vault) = self.vault_runtime.as_ref() else {
            return;
        };
        let current = vault.local_backup_retention().to_string();
        // Mount a fresh editor each time. Never let a canceled edit leak through Undo.
        UiInputRegistry::remove_prefix(self.input_owner, RETENTION, cx);
        let input = UiInputRegistry::ensure(RETENTION, &current, "", window, cx);
        cx.subscribe_in(&input, window, |view, _, event, window, cx| {
            if matches!(
                event,
                gpui_kit::component::input::InputEvent::PressEnter { .. }
            ) && view.state.sync_backup_retention_open
            {
                save_retention(view, window, cx);
            }
        })
        .detach();
        self.state.sync_backup_retention_open = true;
        input.update(cx, |field, cx| {
            field.focus(window, cx);
            field.select_all(window, cx);
        });
        cx.notify();
    }
}

fn close_retention(
    view: &mut SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    view.state.sync_backup_retention_open = false;
    window.focus(&view.backup_controls.edit, cx);
    cx.notify();
}

fn retention_dialog(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let ui = to_ui_tokens(&view.tokens(cx));
    let m = crate::chrome::i18n::Messages::current(cx);
    let entity = cx.entity();
    let input = UiInputRegistry::ensure(RETENTION, "", "", window, cx);
    let focus = input.focus_handle(cx);
    let step = {
        let input = input.clone();
        move |up: bool, w: &mut Window, cx: &mut App| {
            let value = input.read(cx).value();
            let next = backup_retention::step(&value, up);
            input.update(cx, |field, cx| {
                field.focus(w, cx);
                if let Some(count) = next {
                    field.set_value(count.to_string(), w, cx);
                }
            });
        }
    };
    let keyboard_step = step.clone();
    let keyboard_focus = focus.clone();
    NcDialog::new(
        "sync-backups-retention",
        m.text("cloudSync.localBackups.retentionTitle"),
        &ui,
    )
    .shadcn_layout()
    .width(400.)
    .header_padding(24., 48., 0., 24.)
    .footer_padding(4., 24., 0., 24.)
    .backdrop_alpha(0.3)
    .confirm_keyboard(
        &view.backup_controls.dismiss,
        cx.listener(move |view, event: &KeyDownEvent, w, cx| {
            let f = &view.backup_controls;
            let key = &event.keystroke;
            match key.key.as_str() {
                "tab"
                    if !key.modifiers.alt && !key.modifiers.control && !key.modifiers.platform =>
                {
                    cycle(
                        &[&keyboard_focus, &f.cancel, &f.save, &f.dismiss],
                        key.modifiers.shift,
                        w,
                        cx,
                    );
                }
                "enter" | "space" if f.cancel.is_focused(w) || f.dismiss.is_focused(w) => {
                    close_retention(view, w, cx);
                }
                "enter" | "space" if f.save.is_focused(w) => save_retention(view, w, cx),
                "up" | "down"
                    if key.modifiers == Modifiers::default() && keyboard_focus.is_focused(w) =>
                {
                    keyboard_step(key.key.as_str() == "up", w, cx);
                }
                _ => return,
            }
            w.prevent_default();
            cx.stop_propagation();
        }),
    )
    .description(m.text("cloudSync.localBackups.retentionDesc"))
    .on_dismiss(move |window, cx| entity.update(cx, |view, cx| close_retention(view, window, cx)))
    .child(
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                div().flex_1().group("sync-retention-count").child(
                    NcInput::new(&input, &ui)
                        .size(NcInputSize::Default)
                        .font_size(px(14.))
                        .aria_label(m.text("cloudSync.localBackups.retentionTitle"))
                        .padding_x(px(2.))
                        .right_padding(px(12.))
                        .trailing(super::super::number_stepper::buttons(
                            "sync-retention-count",
                            &ui,
                            focus,
                            window,
                            cx,
                            step,
                        )),
                ),
            )
            .child(caption("1 – 100", ui.muted_foreground)),
    )
    .footer(
        div()
            .w_full()
            .flex()
            .justify_end()
            .gap(px(8.))
            .child(
                NcButton::new("sync-backups-retention-cancel", &ui)
                    .track_focus(&view.backup_controls.cancel)
                    .variant(NcButtonVariant::Outline)
                    .label(m.text("common.cancel"))
                    .on_click(cx.listener(|view, _, window, cx| close_retention(view, window, cx))),
            )
            .child(
                NcButton::new("sync-backups-retention-save", &ui)
                    .track_focus(&view.backup_controls.save)
                    .variant(NcButtonVariant::Default)
                    .label(m.text("common.save"))
                    .on_click(cx.listener(|view, _, window, cx| save_retention(view, window, cx))),
            ),
    )
    .into_any_element()
}

fn save_retention(
    view: &mut SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    let m = crate::chrome::i18n::Messages::current(cx);
    let raw = UiInputRegistry::value(window.window_handle().window_id(), RETENTION, cx);
    let Some(count) = backup_retention::parse(&raw) else {
        crate::chrome::overlays::toast_error(
            m.text("cloudSync.localBackups.maxInvalid"),
            Some(m.text("sync.toast.errorTitle").into()),
        );
        return;
    };
    let Some(vault) = view.vault_runtime.as_ref() else {
        return;
    };
    match vault.set_local_backup_retention(count) {
        Ok(saved) => {
            close_retention(view, window, cx);
            view.reload_local_backups();
            cx.set_global(super::super::sync_overview::VaultBackupsChanged);
            crate::chrome::overlays::toast_success(
                m.format(
                    "cloudSync.localBackups.maxSaved",
                    &[("count", &saved.to_string())],
                ),
                None,
            );
        }
        Err(error) => {
            crate::chrome::overlays::toast_error(error.to_string(), None);
        }
    }
}
