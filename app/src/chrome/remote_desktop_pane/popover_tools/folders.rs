//! One grant per selected directory, bound to the current negotiated drive channel.
use super::*;
use netcatty_transport::remote_desktop::DriveControl;

pub(super) fn render<V: 'static>(
    tokens: &NetcattyTokens,
    ui: &UiTokens,
    drives: Option<DriveControl>,
    status: SessionStatus,
    session: &RemoteDesktopSessionUi,
    on_action: impl Fn(&mut V, RemoteDesktopAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let first = session.overflow.handle("rd-folder-first", cx);
    let mut controls = Vec::new();
    if status == SessionStatus::Connected {
        controls.push((first.clone(), 0));
    }
    let panel = |body, controls| overflow::OverflowList {
        menu: RemoteDesktopToolbarPopover::SharedFolders,
        body,
        scroll: session.overflow.scroll.clone(),
        controls,
        triggers: session.triggers.clone(),
    };
    let messages = netcatty_ui::i18n::Messages::current(cx);
    let text = |key| messages.text(key);
    let muted = tokens.muted_foreground;
    let weak = cx.weak_entity();
    let header = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(6.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .font_weight(FontWeight::MEDIUM)
                .child(
                    Icon::new(IconName::HardDrive)
                        .size(px(13.))
                        .text_color(tokens.primary),
                )
                .child(text("remoteDesktop.sharedFolders.title")),
        );
    let mut body = div()
        .w(px(286.))
        .px(px(4.))
        .pt(px(4.))
        .pb(px(4.))
        .flex()
        .flex_col()
        .gap(px(10.))
        .text_size(px(12.))
        .line_height(px(16.));
    let Some(control) = drives else {
        return panel(
            body.child(header)
                .child(text("remoteDesktop.sharedFolders.off"))
                .child(
                    NcButton::new("rd-enable-folders", ui)
                        .track_focus(&first)
                        .accessibility_label(text("remoteDesktop.sharedFolders.reconnect"))
                        .size(NcButtonSize::Xs)
                        .label(text("remoteDesktop.sharedFolders.reconnect"))
                        .disabled(status != SessionStatus::Connected)
                        .on_click(move |_, w, cx| {
                            let _ = weak.update(cx, |v, cx| {
                                on_action(v, RemoteDesktopAction::ReconnectForFolders, w, cx)
                            });
                        }),
                ),
            controls,
        );
    };
    let add = control.clone();
    let history = session.folder_history.clone();
    let prompt = text("remoteDesktop.sharedFolders.session");
    body = body.child(
        header.child(
            NcButton::new("rd-sf-add-btn", ui)
                .track_focus(&first)
                .variant(NcButtonVariant::Outline)
                .size(NcButtonSize::Xs)
                .icon(IconName::FolderPlus)
                .height(px(24.))
                .gap_px(px(4.))
                .font_size(px(11.))
                .icon_size(px(11.))
                .accessibility_label(text("remoteDesktop.sharedFolders.add"))
                .label(text("remoteDesktop.sharedFolders.add"))
                .disabled(status != SessionStatus::Connected)
                .on_click(move |_, _, cx| {
                    let rx = cx.prompt_for_paths(PathPromptOptions {
                        files: false,
                        directories: true,
                        multiple: false,
                        prompt: Some(prompt.into()),
                    });
                    let weak = weak.clone();
                    let add = add.clone();
                    let history = history.clone();
                    cx.spawn(async move |cx| {
                        let Ok(Ok(Some(paths))) = rx.await else {
                            return;
                        };
                        let Some(path) = paths.first() else { return };
                        let _ = weak.update(cx, |_, cx| {
                            if let Err(error) = add.grant(path, true) {
                                let error = if error == "This folder is already shared" {
                                    messages.text("remoteDesktop.sharedFolders.duplicate")
                                } else {
                                    error
                                };
                                crate::chrome::overlays::toast_error(error, None);
                            } else if let Some(history) = history {
                                history.dismiss(path);
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                }),
        ),
    );
    let folders = control.folders();
    let pending = session
        .folder_history
        .as_ref()
        .map(|h| h.pending())
        .unwrap_or_default();
    if folders.is_empty() && pending.is_empty() {
        body = body.child(
            div()
                .text_color(muted)
                .text_size(px(11.))
                .p(px(12.))
                .border_1()
                .border_color(tokens.border.alpha(0.7))
                .bg(tokens.muted.alpha(0.25))
                .rounded(px(6.))
                .line_height(px(16.))
                .text_center()
                .child(text("remoteDesktop.sharedFolders.empty")),
        );
    }
    let mut count = folders.len();
    let active: Vec<_> = folders.iter().map(|f| f.path.clone()).collect();
    let mut list = div().flex().flex_col().gap(px(6.));
    for (index, folder) in folders.into_iter().enumerate() {
        let [trash, save, access] = session.overflow.folder_controls(index, cx);
        controls.push((trash.clone(), index + 1));
        if folder.remembered.is_some() {
            controls.push((save.clone(), index + 1));
        }
        controls.push((access.clone(), index + 1));
        let after_remove = first.clone();
        let remove = control.clone();
        let change = control.clone();
        let remember = control.clone();
        let weak_remember = cx.weak_entity();
        let weak_remove = cx.weak_entity();
        let weak_change = weak_remove.clone();
        let id = folder.id;
        let path = folder.path.to_string_lossy().into_owned();
        let name = folder
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        let label = if name.is_empty() {
            folder.name.clone()
        } else {
            name.to_string()
        };
        let tooltip = format!("{label} · {}", folder.name);
        let group = SharedString::from(format!("rd-share-{id}"));
        let full_path = path.clone();
        let history = session.folder_history.clone();
        let removed_path = folder.path.clone();
        list = list.child(
            div()
                .group(group.clone())
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(px(6.))
                .px(px(10.))
                .py(px(8.))
                .bg(tokens.secondary.alpha(0.35))
                .rounded(px(6.))
                .border_1()
                .border_color(tokens.border.alpha(0.6))
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(8.))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .child(
                                    div()
                                        .id(("rd-sf-label", id))
                                        .tooltip(move |w, cx| {
                                            Tooltip::new(tooltip.clone()).build(w, cx)
                                        })
                                        .truncate()
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(label),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.))
                                        .id(("rd-sf-path", id))
                                        .tooltip(move |w, cx| {
                                            Tooltip::new(full_path.clone()).build(w, cx)
                                        })
                                        .line_height(px(13.))
                                        .font_family(if cfg!(target_os = "macos") {
                                            "Menlo"
                                        } else {
                                            MONO_FONT_FAMILY
                                        })
                                        .text_color(muted)
                                        .truncate()
                                        .child(path),
                                ),
                        )
                        .child(
                            NcButton::new(SharedString::from(format!("rd-sf-rm-{id}")), ui)
                                .track_focus(&trash)
                                .accessibility_label(format!(
                                    "{} {name}",
                                    text("remoteDesktop.sharedFolders.remove")
                                ))
                                .variant(NcButtonVariant::Ghost)
                                .size(NcButtonSize::IconXs)
                                .width(px(20.))
                                .height(px(20.))
                                .icon_size(px(11.))
                                .text_colors(muted, tokens.destructive)
                                .icon(IconName::Trash)
                                .on_click(move |_, w, cx| {
                                    w.focus(&after_remove, cx);
                                    if let Err(error) = remove.remove(id) {
                                        crate::chrome::overlays::toast_error(error, None);
                                    } else if let Some(h) = &history {
                                        h.dismiss(&removed_path);
                                    }
                                    let _ = weak_remove.update(cx, |_, cx| cx.notify());
                                }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(px(10.))
                        .text_color(muted)
                        .pt(px(4.))
                        .border_t_1()
                        .border_color(tokens.border.alpha(0.5))
                        .child(text("remoteDesktop.sharedFolders.readOnly"))
                        .when_some(folder.remembered, |row, enabled| {
                            row.child(ReconnectPreference {
                                group,
                                enabled,
                                focus: save.clone(),
                                body: div()
                                    .flex()
                                    .min_w_0()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .child(text("remoteDesktop.sharedFolders.remember")),
                                    )
                                    .child(
                                        NcSwitch::new(
                                            SharedString::from(format!("rd-sf-remember-{id}")),
                                            enabled,
                                            ui,
                                        )
                                        .labelled_focus(
                                            save,
                                            format!(
                                                "{} {name}",
                                                text("remoteDesktop.sharedFolders.remember")
                                            ),
                                        )
                                        .size(NcSwitchSize::Compact)
                                        .on_change(
                                            move |val, _, cx| {
                                                if let Err(error) = remember.remember(id, val) {
                                                    crate::chrome::overlays::toast_error(
                                                        error, None,
                                                    );
                                                }
                                                let _ =
                                                    weak_remember.update(cx, |_, cx| cx.notify());
                                            },
                                        ),
                                    ),
                            })
                        })
                        .child(
                            div()
                                .id(("rd-sf-access", id))
                                .tooltip(move |w, cx| {
                                    Tooltip::new(
                                        messages.text("remoteDesktop.sharedFolders.writeHint"),
                                    )
                                    .build(w, cx)
                                })
                                .child(
                                    NcSwitch::new(
                                        SharedString::from(format!("rd-sf-ro-{id}")),
                                        folder.read_only,
                                        ui,
                                    )
                                    .labelled_focus(
                                        access,
                                        format!(
                                            "{} {name}",
                                            text("remoteDesktop.sharedFolders.readOnly")
                                        ),
                                    )
                                    .size(NcSwitchSize::Standard)
                                    .on_change(
                                        move |val, _, cx| {
                                            if let Err(error) = change.set_read_only(id, val) {
                                                crate::chrome::overlays::toast_error(error, None);
                                            }
                                            let _ = weak_change.update(cx, |_, cx| cx.notify());
                                        },
                                    ),
                                ),
                        ),
                ),
        );
    }
    for row in pending {
        if active
            .iter()
            .any(|path| path == std::path::Path::new(&row.path))
        {
            continue;
        }
        let [dismiss, _, _] = session.overflow.folder_controls(count, cx);
        let after_dismiss = first.clone();
        count += 1;
        controls.push((dismiss.clone(), count));
        let path = row.path.clone();
        let label = if row.read_only {
            format!(
                "{} · {}",
                row.name,
                text("remoteDesktop.sharedFolders.readOnly")
            )
        } else {
            row.name.clone()
        };
        let history = session.folder_history.clone();
        let dismiss_path = path.clone();
        let weak = cx.weak_entity();
        list = list.child(
            div()
                .flex_shrink_0()
                .p(px(8.))
                .rounded(px(6.))
                .border_1()
                .border_color(tokens.border.alpha(0.6))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(div().flex_1().min_w_0().truncate().child(label))
                        .child(
                            NcButton::new(
                                SharedString::from(format!("rd-history-{}", row.device_id)),
                                ui,
                            )
                            .track_focus(&dismiss)
                            .variant(NcButtonVariant::Ghost)
                            .size(NcButtonSize::IconXs)
                            .icon(IconName::X)
                            .accessibility_label(text("remoteDesktop.sharedFolders.remove"))
                            .on_click(move |_, w, cx| {
                                if let Some(h) = &history {
                                    h.dismiss(std::path::Path::new(&dismiss_path));
                                }
                                w.focus(&after_dismiss, cx);
                                let _ = weak.update(cx, |_, cx| cx.notify());
                            }),
                        ),
                )
                .child(
                    div()
                        .id(("rd-history-path", row.device_id))
                        .truncate()
                        .text_size(px(11.))
                        .tooltip(move |w, cx| Tooltip::new(path.clone()).build(w, cx))
                        .child(row.path.clone()),
                )
                .child(
                    div()
                        .text_color(muted)
                        .text_size(px(11.))
                        .child(text("remoteDesktop.sharedFolders.history")),
                ),
        );
    }
    if count > 0 {
        body = body.child(FolderRows {
            count,
            muted,
            list,
            scroll: session.overflow.scroll.clone(),
        });
    }
    panel(
        body.child(
            div()
                .text_color(muted)
                .text_size(px(10.))
                .line_height(px(13.75))
                .border_t_1()
                .border_color(tokens.border.alpha(0.6))
                .pt(px(8.))
                .child(text("remoteDesktop.sharedFolders.hint")),
        ),
        controls,
    )
}

// Keep the native opt-in available without shifting the read-only control.
// An active reconnect grant must stay visible even after focus leaves the row.
#[derive(IntoElement)]
struct ReconnectPreference {
    group: SharedString,
    focus: FocusHandle,
    enabled: bool,
    body: Div,
}

impl RenderOnce for ReconnectPreference {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        self.body
            .when(!self.enabled && !self.focus.is_focused(window), |el| {
                el.opacity(0.).group_hover(self.group, |s| s.opacity(1.))
            })
    }
}

#[derive(IntoElement)]
struct FolderRows {
    count: usize,
    muted: Hsla,
    list: Div,
    scroll: ScrollHandle,
}

impl RenderOnce for FolderRows {
    fn render(self, w: &mut Window, _: &mut App) -> impl IntoElement {
        use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
        // Electron caps the list at 12rem. Leave room for the toolbar,
        // header, and permission notice in a short pane.
        let height = (w.viewport_size().height - px(180.)).clamp(px(86.), px(192.));
        // Each row is at least 82px high, with 6px between rows.
        let gutter = px(88. * self.count as f32 - 6.) > height;
        let muted = self.muted;
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .child(
                self.list
                    .id("rd-folder-rows")
                    .when(gutter, |rows| rows.pr(px(10.)))
                    .max_h(height)
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll),
            )
            .child(
                Scrollbar::vertical(&self.scroll)
                    .id("rd-folder-scrollbar")
                    .mode(ScrollbarMode::Always)
                    .styles(move |styles| {
                        styles
                            .track(|s| s.bg(Hsla::transparent_black()))
                            .thumb(move |s| {
                                s.bg(muted.alpha(0.32))
                                    .width(px(4.))
                                    .inset(px(3.))
                                    .radius(px(2.))
                            })
                    }),
            )
    }
}
