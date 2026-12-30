use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_scripts_creator_panel(
    tokens: &NetcattyTokens,
    ui: &netcatty_ui::prelude::UiTokens,
    fg: Hsla,
    muted: Hsla,
    _hover_bg: Hsla,
    messages: crate::chrome::i18n::Messages,
    state: &ScriptsPanelState,
    dispatch: &SidePanelDispatcher,
    window: &mut Window,
    cx: &mut App,
) -> (Option<AnyElement>, Option<AnyElement>) {
    let ui = *ui;
    let creator_panel = state.new_item_mode.map(|mode| {
        let name_placeholder = match mode {
            ScriptsNewItemMode::Package => "e.g. ops/maintenance",
            ScriptsNewItemMode::Script => "Script name",
            ScriptsNewItemMode::Snippet => "Snippet name",
        };
        let owner = window.window_handle().window_id();
        let name_exists = UiInputRegistry::contains(owner, SCRIPTS_NEW_NAME_KEY, cx);
        let name_in = UiInputRegistry::ensure(
            SCRIPTS_NEW_NAME_KEY,
            "",
            name_placeholder,
            window,
            cx,
        );
        if !name_exists {
            let send = dispatch.clone();
            let handle = window.window_handle();
            cx.subscribe(&name_in, move |_, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let send = send.clone();
                    cx.defer(move |cx| {
                        let _ = handle.update(cx, |_, window, cx| send(SidePanelAction::ScriptsClearPackageError, window, cx));
                    });
                }
            }).detach();
        }
        let pkg_in = UiInputRegistry::ensure(
            SCRIPTS_NEW_PKG_KEY,
            "",
            "Package (optional)",
            window,
            cx,
        );
        let cmd_in = UiInputRegistry::ensure(
            SCRIPTS_NEW_CMD_KEY,
            "",
            "Shell command...",
            window,
            cx,
        );
        let on_cancel = dispatch.clone();
        let on_cancel_button = dispatch.clone();
        let on_backdrop = dispatch.clone();
        let on_create = dispatch.clone();
        let packages = state.packages.clone();
        let is_package = mode == ScriptsNewItemMode::Package;
        let title = match mode {
            ScriptsNewItemMode::Snippet => "New Snippet",
            ScriptsNewItemMode::Script => "New Script",
            ScriptsNewItemMode::Package => "New Script Package",
        };

        let title_row = || {
            let on_cancel = on_cancel.clone();
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(if is_package { 14.0 } else { 11.0 }))
                        .line_height(px(if is_package { 20.0 } else { 16.0 }))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(fg)
                        .child(title),
                )
                .when(!is_package, |el| {
                    el.child(
                        div()
                            .id("sp-scripts-creator-close")
                            .cursor_pointer()
                            .text_color(muted)
                            .on_click(move |_, window, cx| {
                                on_cancel(SidePanelAction::ScriptsCloseNewItem, window, cx);
                            })
                            .child(Icon::new(IconName::X).size(px(12.0))),
                    )
                })
        };

        let card = div()
            .id("sp-scripts-creator-card")
            .flex_shrink_0()
            .flex()
            .flex_col()
            .when(is_package, |el| el.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).on_click(|_, _, cx| cx.stop_propagation()))
            .when(is_package, |el| {
                el.w(px(280.0))
                    .p(px(12.0))
                    .gap(px(12.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(tokens.border.alpha(0.6))
                    .bg(tokens.background)
                    .shadow_lg()
            })
            .when(!is_package, |el| {
                el.w_full()
                    .px(px(10.0))
                    .py(px(8.0))
                    .gap(px(6.0))
                    .bg(tokens.secondary.alpha(0.35))
                    .border_b_1()
                    .border_color(tokens.border.alpha(0.5))
            })
            .when(is_package, |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(title_row())
                        .child(
                            div()
                                .text_size(px(11.0))
                                .line_height(px(16.5))
                                .text_color(muted)
                                .child("Parent: Root"),
                        ),
                )
            })
            .when(!is_package, |el| el.child(title_row()))
            .when(is_package, |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .pt(px(6.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .line_height(px(17.0))
                                .text_color(fg)
                                .child("Name"),
                        )
                        .child(
                            div()
                                .mt(px(-4.0))
                                .child(
                                    NcInput::new(&name_in, &ui)
                                        .size(NcInputSize::Compact)
                                        .font_size(px(14.0))
                                        .padding_x(px(3.0)),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(10.0))
                                .line_height(px(15.0))
                                .text_color(muted)
                                .child("Use \"/\" to create nested script packages."),
                        )
                        .when_some(state.package_error, |el, error| {
                            el.child(
                                div()
                                    .text_size(px(10.0))
                                    .line_height(px(14.0))
                                    .text_color(tokens.destructive)
                                    .child(messages.text(error).to_owned()),
                            )
                        }),
                )
            })
            .when(!is_package, |el| {
                el.child(NcInput::new(&name_in, &ui).size(NcInputSize::Compact))
                    .child(NcInput::new(&pkg_in, &ui).size(NcInputSize::Compact))
                    .child(
                        NcInput::new(&cmd_in, &ui)
                            .size(NcInputSize::Compact)
                            .monospace(true),
                    )
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .gap(px(8.0))
                    .when(is_package, |el| {
                        el.child(
                            NcButton::new("sp-scripts-creator-cancel", &ui)
                                .variant(NcButtonVariant::Ghost)
                                .size(if is_package { NcButtonSize::Sm } else { NcButtonSize::Xs })
                                .label("Cancel")
                                .on_click(move |_, window, cx| {
                                    UiInputRegistry::set_value(SCRIPTS_NEW_NAME_KEY, "", window, cx);
                                    on_cancel_button(SidePanelAction::ScriptsCloseNewItem, window, cx);
                                }),
                        )
                    })
                    .child(
                        NcButton::new("sp-scripts-creator-save", &ui)
                            .variant(NcButtonVariant::Default)
                            .size(if is_package { NcButtonSize::Sm } else { NcButtonSize::Xs })
                            .label(if is_package { "Create" } else { "Save" })
                            .on_click(move |_, window, cx| {
                                let name = UiInputRegistry::value(window.window_handle().window_id(), SCRIPTS_NEW_NAME_KEY, cx);
                                let valid_package = mode != ScriptsNewItemMode::Package || super::super::state::validate_script_package_name(&name, &packages).is_ok();
                                if mode == ScriptsNewItemMode::Package {
                                    on_create(
                                        SidePanelAction::ScriptsCreatePackage(name),
                                        window,
                                        cx,
                                    );
                                } else {
                                    let pkg =
                                        UiInputRegistry::value(window.window_handle().window_id(), SCRIPTS_NEW_PKG_KEY, cx);
                                    let cmd =
                                        UiInputRegistry::value(window.window_handle().window_id(), SCRIPTS_NEW_CMD_KEY, cx);
                                    on_create(
                                        SidePanelAction::ScriptsCreateSnippet {
                                            name,
                                            package_path: pkg,
                                            command: cmd,
                                            is_script: mode == ScriptsNewItemMode::Script,
                                        },
                                        window,
                                        cx,
                                    );
                                }
                                if valid_package { UiInputRegistry::set_value(
                                    SCRIPTS_NEW_NAME_KEY,
                                    "",
                                    window,
                                    cx,
                                ); }
                                UiInputRegistry::set_value(
                                    SCRIPTS_NEW_PKG_KEY,
                                    "",
                                    window,
                                    cx,
                                );
                                UiInputRegistry::set_value(
                                    SCRIPTS_NEW_CMD_KEY,
                                    "",
                                    window,
                                    cx,
                                );
                            }),
                    ),
            );
        let element = if is_package {
            deferred(
                div()
                    .id("sp-scripts-creator-backdrop")
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(px(12.0))
                    .bg(tokens.background.alpha(0.8))
                    .occlude()
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        UiInputRegistry::set_value(SCRIPTS_NEW_NAME_KEY, "", window, cx);
                        on_backdrop(SidePanelAction::ScriptsCloseNewItem, window, cx);
                    })
                    .child(card),
            )
            .into_any_element()
        } else {
            card.into_any_element()
        };
        if is_package {
            (Some(element), None)
        } else {
            (None, Some(element))
        }
    });

    let (package_modal, inline_creator) = match creator_panel {
        Some((modal, inline)) => (modal, inline),
        None => (None, None),
    };

    (package_modal, inline_creator)
}
