use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn append_password_auth_body<F>(
    mut card: gpui_kit::Stateful<Div>,
    allow_remember: bool,
    remember: bool,
    accent: Hsla,
    destructive: Hsla,
    auth_ui: &AuthDialogUiProps<'_>,
    colors: &TerminalChromeColors,
    messages: netcatty_ui::i18n::Messages,
    prompt_inputs: &[Entity<InputState>],
    prompt_revealed: &[bool],
    on_action: &F,
) -> gpui_kit::Stateful<Div>
where
    F: Fn(TerminalChromeAction, &mut Window, &mut App) + Clone + 'static,
{
    let allow_remember = &allow_remember;
    // 1:1 `TerminalAuthDialog.tsx:108-394` (`04b-050..058`)
    let _ = remember;
    let on_esc = on_action.clone();
    let on_cancel = on_action.clone();
    let on_tab_pw = on_action.clone();
    let on_tab_key = on_action.clone();
    let on_continue = on_action.clone();
    let on_save_continue = on_action.clone();
    let on_split_menu = on_action.clone();
    let on_id_dd = on_action.clone();
    let on_key_dd = on_action.clone();
    let on_mask = on_action.clone();
    let hover_bg = colors.toolbar_btn_hover;
    let is_key_tab = matches!(
        auth_ui.method,
        TerminalAuthMethod::Key | TerminalAuthMethod::Certificate
    );
    let emerald = hex_rgb(0x10b981);

    card = card.on_key_down(move |ev, window, cx| {
        if ev.keystroke.key.eq_ignore_ascii_case("escape") {
            cx.stop_propagation();
            on_esc(TerminalChromeAction::CancelConnection, window, cx);
        }
    });

    // 1. Segmented auth-method tabs (`Password` | `SSH Key`, `04b-050`)
    card = card.child(
        div()
            .w_full()
            .p(px(4.0))
            .rounded(px(12.0))
            .border_1()
            .border_color(colors.border.opacity(0.60))
            .bg(colors.toolbar_btn_hover.opacity(0.75))
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(
                div().debug_selector(|| "connection-auth-password-method".into())
                    .flex_1()
                    .py(px(6.0))
                    .rounded(px(8.0))
                    .bg(if !is_key_tab {
                        colors.surface_bg
                    } else {
                        colors.surface_bg.opacity(0.0)
                    })
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if !is_key_tab {
                        colors.surface_fg
                    } else {
                        colors.muted_fg
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(6.0))
                    .cursor_pointer()
                    .on_mouse_down(gpui_kit::MouseButton::Left, move |_, w, cx| {
                        cx.stop_propagation();
                        on_tab_pw(
                            TerminalChromeAction::SelectAuthMethod(
                                TerminalAuthMethod::Password,
                            ),
                            w,
                            cx,
                        );
                    })
                    .child(Icon::new(IconName::Lock).size(px(13.0)))
                    .child(messages.text("terminal.auth.password")),
            )
            .child(
                div().debug_selector(||"connection-auth-key-method".into())
                    .flex_1()
                    .py(px(6.0))
                    .rounded(px(8.0))
                    .bg(if is_key_tab {
                        colors.surface_bg
                    } else {
                        colors.surface_bg.opacity(0.0)
                    })
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if is_key_tab {
                        colors.surface_fg
                    } else {
                        colors.muted_fg
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(6.0))
                    .cursor_pointer()
                    .on_mouse_down(gpui_kit::MouseButton::Left, move |_, w, cx| {
                        cx.stop_propagation();
                        on_tab_key(
                            TerminalChromeAction::SelectAuthMethod(TerminalAuthMethod::Key),
                            w,
                            cx,
                        );
                    })
                    .child(Icon::new(IconName::Key).size(px(13.0)))
                    .child(messages.text("terminal.auth.sshKey")),
            ),
    );

    // 2. Auth retry error callout (`04b-051`)
    if let Some(retry_msg) = auth_ui.retry_message.filter(|m| !m.trim().is_empty()) {
        card = card.child(
            div().debug_selector(|| "connection-auth-retry-message".into())
                .w_full()
                .rounded(px(12.0))
                .border_1()
                .border_color(destructive.opacity(0.20))
                .bg(destructive.opacity(0.07))
                .px(px(12.0))
                .py(px(10.0))
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .h(px(20.0))
                        .w(px(20.0))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(destructive.opacity(0.12))
                        .text_color(destructive)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(Icon::new(IconName::Unplug).size(px(11.0))),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .text_xs()
                        .line_height(px(16.0))
                        .text_color(destructive.opacity(0.95))
                        .child(SharedString::from(retry_msg.to_string())),
                ),
        );
    }

    // 3. Editable Username input (`prompt_inputs[0]`, `04b-052`)
    let mut fields = div().flex().flex_col().gap(px(12.0));
    if let Some(username_inp) = prompt_inputs.first() {
        fields = fields.child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.surface_fg)
                        .child(messages.text("terminal.auth.username")),
                )
                .child(div().debug_selector(||"connection-username-input".into()).child(render_modal_input_field(username_inp, colors))),
        );
    }

    // 4. Method-specific inputs: Password + Saved Identity Picker (`04b-053`, `04b-054`)
    //    OR SSH Key / Certificate Selector + Passphrase (`04b-055`)
    if !is_key_tab {
        let mut pw_section = div().flex().flex_col().gap(px(6.0)).child(
            div()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(colors.surface_fg)
                .child(messages.text("terminal.auth.password")),
        );
        let revealed = prompt_revealed.get(1).copied().unwrap_or(false);
        if let Some(pw_inp) = prompt_inputs.get(1).or_else(|| prompt_inputs.first()) {
            let password_colors = TerminalChromeColors {
                border: if auth_ui.retry_message.is_some() { destructive.opacity(0.50) } else { colors.border },
                ..*colors
            };
            pw_section = pw_section.child(render_modal_password_field(
                pw_inp,
                revealed,
                &password_colors,
                move |w, cx| on_mask(TerminalChromeAction::TogglePromptMask(1), w, cx),
            ));
        }
        if !auth_ui.identities.is_empty() {
            let selected_id = auth_ui.selected_identity_id.and_then(|id| {
                auth_ui.identities.iter().find(|it| it.id == id)
            });
            pw_section = pw_section.child(
                div().debug_selector(||"connection-auth-identity-menu".into())
                    .w_full()
                    .px(px(10.0))
                    .py(px(7.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(if selected_id.is_some() {
                        accent
                    } else {
                        colors.border.opacity(0.65)
                    })
                    .bg(if selected_id.is_some() {
                        accent.opacity(0.06)
                    } else {
                        colors.surface_bg.opacity(0.50)
                    })
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .on_mouse_down(gpui_kit::MouseButton::Left, move |_, w, cx| {
                        cx.stop_propagation();
                        on_id_dd(TerminalChromeAction::ToggleAuthIdentityDropdown, w, cx);
                    })
                    .child(
                        div()
                            .h(px(24.0))
                            .w(px(24.0))
                            .flex_shrink_0()
                            .rounded(px(6.0))
                            .bg(accent.opacity(0.18))
                            .text_color(accent)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::new(IconName::User).size(px(12.0))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(if selected_id.is_some() {
                                colors.surface_fg
                            } else {
                                colors.muted_fg
                            })
                            .truncate()
                            .child(SharedString::from(
                                selected_id
                                    .map(|it| it.label.clone())
                                    .unwrap_or_else(|| "Use saved identity".to_string()),
                            )),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(colors.muted_fg)
                            .child(Icon::new(IconName::ChevronDown).size(px(14.0))),
                    ),
            );
            if auth_ui.identity_dropdown_open {
                let mut id_list = div()
                    .w_full()
                    .p(px(4.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.surface_bg)
                    .flex()
                    .flex_col()
                    .gap(px(2.0));
                for ident in auth_ui.identities {
                    let is_sel = auth_ui.selected_identity_id == Some(ident.id.as_str());
                    let id_pick = ident.id.clone();
                    let on_pick = on_action.clone();
                    id_list = id_list.child(
                        div().debug_selector({let id=ident.id.clone();move||format!("connection-auth-identity-{id}")})
                            .px(px(8.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .bg(if is_sel {
                                accent.opacity(0.12)
                            } else {
                                colors.surface_bg.opacity(0.0)
                            })
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover_bg))
                            .on_mouse_down(gpui_kit::MouseButton::Left, move |_, w, cx| {
                                cx.stop_propagation();
                                on_pick(
                                    TerminalChromeAction::SelectAuthIdentity(
                                        id_pick.clone(),
                                    ),
                                    w,
                                    cx,
                                );
                            })
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(colors.surface_fg)
                                            .truncate()
                                            .child(SharedString::from(ident.label.clone())),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.0))
                                            .text_color(colors.muted_fg)
                                            .truncate()
                                            .child(SharedString::from(
                                                ident.username.clone(),
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(10.0))
                                    .text_color(colors.muted_fg)
                                    .child("\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}"),
                            ),
                    );
                }
                pw_section = pw_section.child(id_list);
            }
        }
        fields = fields.child(pw_section);
    } else {
        // SSH Key / Certificate selector (`04b-055`)
        let mut key_section = div().flex().flex_col().gap(px(6.0)).child(
            div()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(colors.surface_fg)
                .child(messages.text("terminal.auth.selectKey")),
        );
        if auth_ui.keys.is_empty() {
            key_section = key_section.child(
                div()
                    .w_full()
                    .p(px(12.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(colors.border.opacity(0.65))
                    .text_xs()
                    .text_color(colors.muted_fg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(messages.text("terminal.auth.noKeysHint")),
            );
        } else {
            let selected_key = auth_ui
                .selected_key_id
                .and_then(|id| auth_ui.keys.iter().find(|k| k.id == id));
            let mut trigger = div().debug_selector(||"connection-auth-key-menu".into())
                .w_full()
                .px(px(10.0))
                .py(px(8.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(if selected_key.is_some() {
                    accent
                } else {
                    colors.border.opacity(0.65)
                })
                .bg(if selected_key.is_some() {
                    accent.opacity(0.06)
                } else {
                    colors.surface_bg.opacity(0.50)
                })
                .flex()
                .items_center()
                .gap(px(10.0))
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .on_mouse_down(gpui_kit::MouseButton::Left, move |_, w, cx| {
                    cx.stop_propagation();
                    on_key_dd(TerminalChromeAction::ToggleAuthKeyDropdown, w, cx);
                });
            if let Some(sk) = selected_key {
                let badge_tone = if sk.is_certificate { emerald } else { accent };
                trigger = trigger
                    .child(
                        div()
                            .h(px(28.0))
                            .w(px(28.0))
                            .flex_shrink_0()
                            .rounded(px(7.0))
                            .bg(badge_tone.opacity(0.18))
                            .text_color(badge_tone)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(if sk.is_certificate {
                                    IconName::BadgeCheck
                                } else {
                                    IconName::Key
                                })
                                .size(px(13.0)),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(colors.surface_fg)
                                    .truncate()
                                    .child(SharedString::from(sk.label.clone())),
                            )
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .text_color(colors.muted_fg)
                                    .child(SharedString::from(if sk.is_certificate {
                                        "Certificate".to_string()
                                    } else {
                                        sk.key_type.clone()
                                    })),
                            ),
                    );
            } else {
                trigger = trigger.child(
                    div()
                        .flex_1()
                        .text_xs()
                        .text_color(colors.muted_fg)
                        .child(messages.text("hostForm.auth.selectKey")),
                );
            }
            trigger = trigger.child(
                div()
                    .flex_shrink_0()
                    .text_color(colors.muted_fg)
                    .child(Icon::new(IconName::ChevronDown).size(px(14.0))),
            );
            key_section = key_section.child(trigger);

            if auth_ui.key_dropdown_open {
                let mut key_list = div()
                    .w_full()
                    .p(px(4.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.surface_bg)
                    .flex()
                    .flex_col()
                    .gap(px(2.0));
                for k in auth_ui.keys {
                    let is_sel = auth_ui.selected_key_id == Some(k.id.as_str());
                    let tone = if k.is_certificate { emerald } else { accent };
                    let kid = k.id.clone();
                    let on_pick = on_action.clone();
                    key_list = key_list.child(
                        div().debug_selector({let id=kid.clone();move||format!("connection-auth-key-{id}")})
                            .px(px(8.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .bg(if is_sel {
                                accent.opacity(0.12)
                            } else {
                                colors.surface_bg.opacity(0.0)
                            })
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover_bg))
                            .on_mouse_down(gpui_kit::MouseButton::Left, move |_, w, cx| {
                                cx.stop_propagation();
                                on_pick(
                                    TerminalChromeAction::SelectAuthKey(kid.clone()),
                                    w,
                                    cx,
                                );
                            })
                            .child(
                                div()
                                    .h(px(24.0))
                                    .w(px(24.0))
                                    .flex_shrink_0()
                                    .rounded(px(6.0))
                                    .bg(tone.opacity(0.18))
                                    .text_color(tone)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        Icon::new(if k.is_certificate {
                                            IconName::BadgeCheck
                                        } else {
                                            IconName::Key
                                        })
                                        .size(px(12.0)),
                                    ),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(colors.surface_fg)
                                            .truncate()
                                            .child(SharedString::from(k.label.clone())),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.0))
                                            .text_color(colors.muted_fg)
                                            .child(SharedString::from(if k.is_certificate {
                                                "Certificate".to_string()
                                            } else {
                                                k.key_type.clone()
                                            })),
                                    ),
                            ),
                    );
                }
                key_section = key_section.child(key_list);
            }
        }
        fields = fields.child(key_section);

        // Passphrase field for selected key
        let pp_revealed = prompt_revealed.get(1).copied().unwrap_or(false);
        if let Some(pp_inp) = prompt_inputs.get(1) {
            fields = fields.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.surface_fg)
                            .child(messages.text("terminal.auth.passphrase")),
                    )
                    .child(render_login_secret(
                        pp_inp,
                        pp_revealed,
                        colors,
                        !auth_ui.keys.iter().any(|key| Some(key.id.as_str()) == auth_ui.selected_key_id),
                        move |w, cx| {
                            on_mask(TerminalChromeAction::TogglePromptMask(1), w, cx)
                        },
                    )),
            );
        }
    }
    card = card.child(fields);

    // 5. Footer: Close + Split Primary CTA (`Continue` | chevron -> `Continue & Save`, `04b-058`)
    let valid = auth_ui.can_submit;
    let mut split_cta = div()
        .relative()
        .flex()
        .items_center()
        .rounded(px(6.4))
        .bg(accent)
        .text_color(hex_rgb(0xffffff))
        .child(
            div()
                .id("connection-auth-continue").debug_selector(||"connection-auth-continue".into())
                .h(px(30.0))
                .px(px(12.0))
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .when(valid, |el| el.cursor_pointer())
                .when(!valid, |el| el.opacity(0.5))
                .on_mouse_down(gpui_kit::MouseButton::Left, move |_, w, cx| {
                    cx.stop_propagation();
                    if !valid { return; }
                    on_continue(
                        TerminalChromeAction::SubmitAuth {
                            save_to_host: false,
                        },
                        w,
                        cx,
                    );
                })
                .child(messages.text("common.continue")).a11y_disabled(!valid),
        );
    if *allow_remember {
        split_cta = split_cta.child(
            div().id("connection-auth-save-menu").debug_selector(||"connection-auth-save-menu".into())
                .h(px(30.0))
                .px(px(8.0))
                .border_l_1()
                .border_color(hex_rgb(0xffffff).opacity(0.20))
                .flex()
                .items_center()
                .justify_center()
                .when(valid, |el| el.cursor_pointer())
                .when(!valid, |el| el.opacity(0.5))
                .on_mouse_down(gpui_kit::MouseButton::Left, move |_, w, cx| {
                    cx.stop_propagation();
                    if !valid { return; }
                    on_split_menu(TerminalChromeAction::ToggleAuthSubmitMenu, w, cx);
                })
                .child(Icon::new(IconName::ChevronDown).size(px(14.0))).a11y_disabled(!valid),
        );
    }

    let mut footer_col = div().flex().flex_col().gap(px(6.0)).pt(px(8.0)).child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(modal_btn(messages.text("common.close"), false, colors, move |w, cx| {
                on_cancel(TerminalChromeAction::CancelConnection, w, cx)
            }))
            .child(split_cta),
    );
    if *allow_remember && auth_ui.submit_menu_open && valid {
        footer_col = footer_col.child(
            div().flex().justify_end().child(
                div()
                    .w(px(176.0))
                    .p(px(4.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.surface_bg)
                    .shadow_md()
                    .child(
                        div().debug_selector(||"connection-auth-continue-save".into())
                            .w_full()
                            .px(px(10.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .text_xs()
                            .text_color(colors.surface_fg)
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover_bg))
                            .on_mouse_down(gpui_kit::MouseButton::Left, move |_, w, cx| {
                                cx.stop_propagation();
                                on_save_continue(
                                    TerminalChromeAction::SubmitAuth {
                                        save_to_host: true,
                                    },
                                    w,
                                    cx,
                                );
                            })
                            .child(messages.text("terminal.auth.continueSave")),
                    ),
            ),
        );
    }
    card = card.child(footer_col);
    card
}
