use std::rc::Rc;

use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};

use super::*;

const DELETE_TARGET_ROW_HEIGHT: f32 = 24.0;
const DELETE_TARGET_INNER_MAX_HEIGHT: f32 = 128.0;
const DIR_SUGGESTION_ROW_HEIGHT: f32 = 32.0;
const DIR_SUGGESTION_INNER_MAX_HEIGHT: f32 = 190.0;

#[derive(IntoElement)]
struct VirtualDeleteTargetList {
    items: Rc<Vec<String>>,
    muted: Hsla,
}

impl RenderOnce for VirtualDeleteTargetList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let count = self.items.len();
        let total_h = count as f32 * DELETE_TARGET_ROW_HEIGHT - 4.;
        let inner_h = total_h.clamp(DELETE_TARGET_ROW_HEIGHT, DELETE_TARGET_INNER_MAX_HEIGHT);
        let overflow = total_h > DELETE_TARGET_INNER_MAX_HEIGHT;
        let scroll = window
            .use_keyed_state("sftp-delete-target-list-scroll", cx, |_, _| {
                UniformListScrollHandle::new()
            })
            .read(cx)
            .clone();
        let items = self.items;
        let muted = self.muted;
        let thumb_bg = muted.alpha(0.28);
        let thumb_hover = muted.alpha(0.55);

        div()
            .id("sftp-delete-target-list")
            .debug_selector(|| "sftp-delete-target-list".to_owned())
            .w_full().min_w_0().flex_shrink_0()
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(inner_h))
                    .overflow_hidden()
                    .child(
                        uniform_list(
                            "sftp-delete-target-uniform-list",
                            count,
                            move |range, _window, _cx| {
                                range
                                    .map(|idx| {
                                        let item = items[idx].clone();
                                        div()
                                            .id(("sftp-delete-target", idx))
                                            .debug_selector(move || format!("sftp-delete-target-{idx}"))
                                            .h(px(DELETE_TARGET_ROW_HEIGHT)).pb(px(4.))
                                            .w_full()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(8.0))
                                            .text_size(px(14.)).line_height(px(20.))
                                            .text_color(muted)
                                            .child(Icon::new(IconName::Trash).size(px(12.0)))
                                            .child(div().min_w_0().truncate().child(item))
                                    })
                                    .collect()
                            },
                        )
                        .track_scroll(&scroll)
                        .size_full()
                        .when(overflow, |el| el.pr(px(8.0))),
                    )
                    .when(overflow, |el| {
                        el.child(
                            Scrollbar::vertical(&scroll)
                                .mode(ScrollbarMode::Always)
                                .styles(move |styles| {
                                    styles
                                        .track(|s| s.bg(Hsla::transparent_black()))
                                        .thumb(move |s| s.bg(thumb_bg).width(px(4.)))
                                        .thumb_hover(move |s| s.bg(thumb_hover))
                                        .thumb_active(move |s| s.bg(thumb_hover))
                                }),
                        )
                    }),
            )
    }
}

#[derive(IntoElement)]
struct VirtualDirSuggestionsList {
    id_prefix: &'static str,
    selected: String,
    suggestions: Rc<Vec<String>>,
    fg: Hsla,
    muted: Hsla,
    accent: Hsla,
    accent_fg: Hsla,
    hover_bg: Hsla,
    border: Hsla,
    card: Hsla,
    on_pick: Rc<dyn Fn(String, &mut Window, &mut App)>,
}

impl RenderOnce for VirtualDirSuggestionsList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id_prefix = self.id_prefix;
        let container = div()
            .id(SharedString::from(format!("{id_prefix}-list")))
            .w_full()
            .rounded(px(RADIUS_MD))
            .border_1()
            .border_color(self.border)
            .bg(self.card)
            .debug_selector(move || format!("{id_prefix}-list"))
            .overflow_hidden();
        if self.suggestions.is_empty() {
            return container.into_any_element();
        }
        let count = self.suggestions.len();
        let total_h = count as f32 * DIR_SUGGESTION_ROW_HEIGHT;
        let inner_h = total_h.clamp(DIR_SUGGESTION_ROW_HEIGHT, DIR_SUGGESTION_INNER_MAX_HEIGHT);
        let overflow = total_h > DIR_SUGGESTION_INNER_MAX_HEIGHT;
        let suggestions = self.suggestions;
        let selected = self.selected;
        let index = suggestions.iter().position(|path| path == &selected);
        let state = window.use_keyed_state(
            SharedString::from(format!("{id_prefix}-list-scroll")),
            cx,
            |_, _| (UniformListScrollHandle::new(), None::<usize>),
        );
        let (scroll, previous) = state.read(cx).clone();
        // Reveal a new keyboard selection once. Repeating this on every
        // redraw would undo wheel and scrollbar movement before a mouse pick.
        if index != previous {
            state.update(cx, |(_, last), _| *last = index);
            if let Some(index) = index {
                scroll.scroll_to_item(index, ScrollStrategy::Nearest);
            }
        }
        let fg = self.fg;
        let muted = self.muted;
        let accent = self.accent;
        let accent_fg = self.accent_fg;
        let hover_bg = self.hover_bg;
        let on_pick = self.on_pick;
        let thumb_bg = muted.alpha(0.28);
        let thumb_hover = muted.alpha(0.55);

        container
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(inner_h))
                    .overflow_hidden()
                    .child(
                        uniform_list(
                            SharedString::from(format!("{id_prefix}-uniform-list")),
                            count,
                            move |range, _window, _cx| {
                                range
                                    .map(|idx| {
                                        let dir = &suggestions[idx];
                                        let active = *dir == selected;
                                        let d = dir.clone();
                                        let on_pick = on_pick.clone();
                                        div()
                                            .id(SharedString::from(format!("{id_prefix}-{idx}")))
                                            .debug_selector(move || format!("{id_prefix}-{idx}"))
                                            .role(Role::Button)
                                            .aria_selected(active)
                                            .aria_label(dir.clone())
                                            .w_full()
                                            .h(px(DIR_SUGGESTION_ROW_HEIGHT))
                                            .px(px(12.0))
                                            .flex().items_center().gap(px(8.0))
                                            .cursor_pointer()
                                            .text_size(px(14.)).line_height(px(20.))
                                            .when(active, |el| el.bg(accent).text_color(accent_fg))
                                            .when(!active, |el| el.text_color(fg).hover(move |s| s.bg(hover_bg)))
                                            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                                window.prevent_default();
                                                cx.stop_propagation();
                                                on_pick(d.clone(), window, cx);
                                            })
                                            .child(Icon::new(IconName::Folder).size(px(12.)).text_color(rgb(0xf0b100)))
                                            .child(div().min_w_0().truncate().child(dir.clone()))
                                    })
                                    .collect()
                            },
                        )
                        .track_scroll(&scroll)
                        .size_full()
                        .when(overflow, |el| el.pr(px(8.0))),
                    )
                    .when(overflow, |el| {
                        el.child(
                            Scrollbar::vertical(&scroll)
                                .mode(ScrollbarMode::Always)
                                .styles(move |styles| {
                                    styles
                                        .track(|s| s.bg(Hsla::transparent_black()))
                                        .thumb(move |s| s.bg(thumb_bg).width(px(4.)))
                                        .thumb_hover(move |s| s.bg(thumb_hover))
                                        .thumb_active(move |s| s.bg(thumb_hover))
                                }),
                        )
                    }),
            )
            .into_any_element()
    }
}

fn delete_prompt(messages: netcatty_ui::i18n::Messages, count: usize) -> (String, &'static str) {
    let title = messages.format("sftp.deleteConfirm.title", &[("count", &count.to_string())]);
    let desc = if count > 1 { "sftp.deleteConfirm.desc" } else { "sftp.deleteConfirm.descSingle" };
    (title, messages.text(desc))
}

/// Delete confirmation modal (`SftpPaneDialogs.tsx:310-385`).
#[allow(clippy::too_many_arguments)]
pub(super) fn render_delete_confirm_modal<V: 'static>(
    tokens: &NetcattyTokens,
    ui_tokens: &UiTokens,
    directory: &str,
    host_label: &str,
    targets: &[String],
    is_deleting: bool,
    error: Option<&str>,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let display = derive_delete_confirm_display(targets, Some(directory));
    let messages = netcatty_ui::i18n::Messages::current(cx);
    let (title, desc) = delete_prompt(messages, targets.len());
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let weak = cx.weak_entity();
    let dialog = NcDialog::new("sftp-delete-confirm-dialog", title, ui_tokens)
        .shadcn_layout()
        .title_line_height(24.75)
        .backdrop_alpha(0.)
        .description(desc)
        .width(384.)
        .child(
            div().min_w_0().flex().flex_col().gap(px(6.))
                .text_size(px(12.)).line_height(px(16.)).text_color(muted)
                .children([
                    ("sftp-delete-host", "sftp.deleteConfirm.host", Some(host_label)),
                    ("sftp-delete-path", "sftp.deleteConfirm.path", display.delete_path.as_deref()),
                ].into_iter().filter_map(|(id, key, value)| {
                    let value = value.filter(|s| !s.is_empty())?;
                    Some(div().id(id).debug_selector(move || id.to_owned())
                        .min_w_0().flex().items_start().gap(px(8.))
                        .child(div().font_weight(FontWeight::MEDIUM).text_color(fg.alpha(0.8))
                            .flex_shrink_0().child(format!("{}:", messages.text(key))))
                        .child(div().min_w_0().whitespace_normal().child(value.to_owned())))
                })),
        )
        .when(display.show_delete_list, |dlg| {
            dlg.child(VirtualDeleteTargetList {
                items: Rc::new(display.delete_list_items),
                muted,
            })
        })
        .when_some(error, |dlg, msg| dlg.child(
            div().id("sftp-modal-error").debug_selector(|| "sftp-modal-error".into())
                .role(Role::Alert).aria_label(msg.to_owned())
                .min_w_0().whitespace_normal().text_size(px(12.)).line_height(px(16.))
                .text_color(tokens.destructive).child(msg.to_owned()),
        ));

    confirmation::FileConfirmation::new(
        "sftp-delete-focus",
        dialog,
        confirmation_button("sftp-delete-cancel", messages.text("common.cancel"), NcButtonVariant::Outline, ui_tokens)
            .size(NcButtonSize::Default).font_size(px(14.)),
        confirmation_button(
            "sftp-delete-confirm",
            messages.text("action.delete"),
            NcButtonVariant::Destructive,
            ui_tokens,
        ).size(NcButtonSize::Default).font_size(px(14.)).loading(is_deleting),
        SftpAction::CloseModal,
        SftpAction::ConfirmDelete,
        std::rc::Rc::new(move |action, window, cx| {
            let _ = weak.update(cx, |view, cx| on_action(view, action, window, cx));
        }),
    ).expand_on_narrow_windows().reveal_error(error).busy(is_deleting)
}

pub(super) fn entry_dialog_header(dialog: NcDialog, host: &str, tokens: &NetcattyTokens) -> NcDialog {
    dialog.shadcn_layout().when(!host.is_empty(), |dialog| {
        // HostHint precedes the title. Reserve its 16px line, 4px margin and
        // the 6px DialogHeader gap above the title inside the normal 24px inset.
        const HINT_SPACE: f32 = 26.;
        dialog.header_padding(24. + HINT_SPACE, 32., 0., 24.).header_note(
            div().id("sftp-entry-host").debug_selector(|| "sftp-entry-host".to_owned())
                .absolute().left(px(0.)).right(px(0.)).top(px(-HINT_SPACE))
                .truncate().text_size(px(12.)).line_height(px(16.))
                .text_color(tokens.muted_foreground).child(host.to_owned()),
        )
    })
}

#[derive(IntoElement)]
struct EntryFooter {
    cancel: NcButton,
    submit: NcButton,
}

impl RenderOnce for EntryFooter {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let compact = window.viewport_size().width < px(640.);
        let button = |button: NcButton| {
            button.size(NcButtonSize::Default).font_size(px(14.))
                .when(compact, |button| button.full_width())
        };
        div()
            .flex()
            .when(compact, |footer| footer.w_full().flex_col_reverse())
            .when(!compact, |footer| footer.gap(px(8.)))
            .child(button(self.cancel))
            .child(button(self.submit))
    }
}

/// 5. New File / New Folder modal.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_new_entry_modal<V: 'static>(
    tokens: &NetcattyTokens,
    ui_tokens: &UiTokens,
    host_label: &str,
    is_folder: bool,
    name: &str,
    request: uuid::Uuid,
    busy: bool,
    error: Option<&str>,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    use crate::chrome::sftp::state::{file_name_issue, FileNameIssue};
    let messages = crate::chrome::i18n::Messages::current(cx);
    let localized_error = match (is_folder, error) {
        (false, Some(_)) => file_name_issue(name).map(|issue| match issue {
            FileNameIssue::Invalid(ch) => messages.format("sftp.error.invalidFileName", &[("chars", &ch.to_string())]),
            FileNameIssue::Reserved => messages.text("sftp.error.reservedName").to_owned(),
        }),
        _ => None,
    };
    let error = localized_error.as_deref().or(error);
    let on_close = on_action.clone();
    let on_change = on_action.clone();
    let on_enter = on_action.clone();
    let weak_close = cx.weak_entity();

    NcDialog::new(
        "sftp-new-entry-dialog",
        if is_folder { messages.text("sftp.newFolder") } else { messages.text("sftp.newFile") },
        ui_tokens,
    )
    .map(|dialog| entry_dialog_header(dialog, host_label, tokens))
    .width(384.0)
    .on_close(move |_, window, cx| {
        let _ = weak_close.update(cx, |view, cx| {
            on_close(view, SftpAction::CloseModal, window, cx);
        });
    })
    .footer(EntryFooter {
        cancel: dialog_button(
            "sftp-new-cancel",
            messages.text("common.cancel"),
            NcButtonVariant::Outline,
            ui_tokens,
            SftpAction::CloseModal,
            on_action.clone(),
            cx,
        ),
        submit: dialog_button(
            "sftp-new-submit",
            messages.text("common.create"),
            NcButtonVariant::Default,
            ui_tokens,
            SftpAction::SubmitNewEntry,
            on_action.clone(),
            cx,
        )
        .loading(busy)
        .disabled(crate::chrome::sftp::state::trim_path_input(name).is_empty() || busy),
    })
    .child(
        NcField::new(if is_folder { messages.text("sftp.folderName") } else { messages.text("sftp.fileName") }, ui_tokens)
            .control(
                SftpBoundInput::new(
                    "sftp.modal.new_entry",
                    name,
                    if is_folder { messages.text("sftp.folderName.placeholder") } else { messages.text("sftp.fileName.placeholder") },
                    ui_tokens,
                    cx,
                    move |view, val, window, cx| {
                        on_change(view, SftpAction::SetEntryNameInput(val), window, cx);
                    },
                )
                .size(NcInputSize::Default)
                .error(error.is_some())
                .focus_request(Some(request))
                .on_enter(cx, move |view, val, window, cx| {
                    on_enter(view, SftpAction::SetEntryNameInput(val), window, cx);
                    on_enter(view, SftpAction::SubmitNewEntry, window, cx);
                }),
            ),
    )
    .when_some(error, |el, msg| {
        el.child(div().debug_selector(|| "sftp-new-error".into())
            .text_size(px(12.)).line_height(px(16.)).text_color(tokens.destructive)
            .child(msg.to_owned()))
    })
}

/// 6. Rename entry modal.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_rename_modal<V: 'static>(
    tokens: &NetcattyTokens,
    ui_tokens: &UiTokens,
    host_label: &str,
    new_name: &str,
    request: uuid::Uuid,
    busy: bool,
    error: Option<&str>,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let messages = crate::chrome::i18n::Messages::current(cx);
    let on_close = on_action.clone();
    let on_change = on_action.clone();
    let on_enter = on_action.clone();
    let weak_close = cx.weak_entity();

    NcDialog::new("sftp-rename-dialog", messages.text("sftp.rename.title"), ui_tokens)
        .map(|dialog| entry_dialog_header(dialog, host_label, tokens))
        .width(384.0)
        .on_close(move |_, window, cx| {
            let _ = weak_close.update(cx, |view, cx| {
                on_close(view, SftpAction::CloseModal, window, cx);
            });
        })
        .footer(EntryFooter {
            cancel: dialog_button(
                "sftp-rename-cancel",
                messages.text("common.cancel"),
                NcButtonVariant::Outline,
                ui_tokens,
                SftpAction::CloseModal,
                on_action.clone(),
                cx,
            ),
            submit: dialog_button(
                "sftp-rename-submit",
                messages.text("common.rename"),
                NcButtonVariant::Default,
                ui_tokens,
                SftpAction::SubmitRename,
                on_action,
                cx,
            )
            .loading(busy)
            .disabled(crate::chrome::sftp::state::trim_path_input(new_name).is_empty() || busy),
        })
        .child(
            NcField::new(messages.text("sftp.rename.newName"), ui_tokens)
                .control(
                    SftpBoundInput::new(
                        "sftp.modal.rename",
                        new_name,
                        messages.text("sftp.rename.placeholder"),
                        ui_tokens,
                        cx,
                        move |view, val, window, cx| {
                            on_change(view, SftpAction::SetEntryNameInput(val), window, cx);
                        },
                    )
                    .size(NcInputSize::Default)
                    .error(error.is_some())
                    .focus_request(Some(request))
                    .on_enter(cx, move |view, val, window, cx| {
                        on_enter(view, SftpAction::SetEntryNameInput(val), window, cx);
                        on_enter(view, SftpAction::SubmitRename, window, cx);
                    }),
                ),
        )
        .when_some(error, |el, msg| el.child(error_banner(tokens, msg)))
}

pub(super) fn render_dir_suggestions<V: 'static>(
    tokens: &NetcattyTokens,
    id_prefix: &'static str,
    selected: &str,
    suggestions: &[String],
    make_action: impl Fn(String) -> SftpAction + Clone + 'static,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let hover_bg = tokens.accent.alpha(0.5);
    let weak = cx.weak_entity();
    let on_pick: Rc<dyn Fn(String, &mut Window, &mut App)> = Rc::new(move |dir, window, cx| {
        let action = make_action(dir);
        let _ = weak.update(cx, |view, cx| on_action(view, action, window, cx));
    });

    VirtualDirSuggestionsList {
        id_prefix,
        selected: selected.to_string(),
        suggestions: Rc::new(suggestions.to_vec()),
        fg,
        muted,
        accent: tokens.accent,
        accent_fg: tokens.accent_foreground,
        hover_bg,
        border: tokens.border,
        card: tokens.popover,
        on_pick,
    }
}

#[cfg(test)]
#[path = "delete_prompt_tests.rs"]
mod delete_prompt_tests;
