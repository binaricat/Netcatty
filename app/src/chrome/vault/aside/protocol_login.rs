use super::*;

pub(super) fn render(input_owner: gpui_kit::WindowId,
    identity: &'static str,
    user: &'static str,
    password: &'static str,
    standalone: Option<&HostAsideView<'_>>,
    draft: &HostAsideInteractiveState,
    ui: &UiTokens,
    cx: &App,
) -> Div {
    let messages = netcatty_ui::i18n::Messages::current(cx);
    let selected = standalone
        .map(|_| draft.selected_identity_id.clone().unwrap_or_default())
        .unwrap_or_else(|| UiInputRegistry::value(input_owner, identity, cx));
    let direct = standalone.is_some();
    let username = standalone
        .map(|a| a.username_input.clone())
        .or_else(|| UiInputRegistry::input(input_owner, user, cx));
    let pass = standalone
        .map(|a| a.password_input.clone())
        .or_else(|| UiInputRegistry::input(input_owner, password, cx));
    let rows = div().w_full().flex().flex_col().gap(px(8.));
    if !selected.is_empty() {
        let label = draft
            .known_identities
            .iter()
            .find(|(id, _, _)| id == &selected)
            .map(|(_, label, username)| {
                if identity == KEY_TELNET_IDENTITY { format!("{username} - {label}") } else { label.to_owned() }
            })
            .unwrap_or_else(|| messages.text("hostDetails.identity.missing").into());
        let saved = draft
            .ssh_login_identities
            .iter()
            .find(|i| i.id == selected)
            .cloned();
        let domain = standalone
            .filter(|_| identity == KEY_RDP_IDENTITY)
            .map(|a| a.domain_input.clone());
        return rows.child(
            div()
                .h(px(40.))
                .px(px(12.))
                .rounded_lg()
                .border_1()
                .border_color(ui.border.alpha(0.6))
                .flex()
                .items_center()
                .gap(px(8.))
                .child(Icon::new(IconName::User).size(px(16.)))
                .child(div().flex_1().min_w_0().truncate().child(label))
                .child(
                    NcButton::new(SharedString::from(format!("{identity}-clear")), ui)
                        .variant(NcButtonVariant::Ghost)
                        .size(NcButtonSize::IconSm)
                        .icon(IconName::X)
                        .accessibility_label(messages.text("common.clear"))
                        .on_click(move |_, w, cx| {
                            UiInputRegistry::set_value(identity, "", w, cx);
                            if direct {
                                if let Some(saved) = &saved {
                                    if let Some(field) =
                                        username.as_ref().filter(|v| v.read(cx).value().is_empty())
                                    {
                                        field.update(cx, |s, cx| {
                                            s.set_value(saved.username.clone(), w, cx)
                                        });
                                    }
                                    if let Some((field, value)) = domain
                                        .as_ref()
                                        .filter(|v| v.read(cx).value().is_empty())
                                        .zip(saved.domain.as_ref())
                                    {
                                        field.update(cx, |s, cx| s.set_value(value.clone(), w, cx));
                                    }
                                }
                                HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |s| {
                                    s.selected_identity_id = Some(String::new())
                                });
                            }
                        }),
                ),
        );
    }
    let query = username
        .as_ref()
        .map(|s| s.read(cx).value().trim_matches(netcatty_domain::collation::js_whitespace).to_lowercase())
        .unwrap_or_default();
    let opts = draft
        .ssh_login_identities
        .iter()
        .filter(|i| i.matches(&query, true))
        .map(|i| i.option(messages))
        .collect::<Vec<_>>();
    let has_matches = !opts.is_empty();
    let select_pass = pass.clone();
    let direct_domain = standalone
        .filter(|_| identity == KEY_RDP_IDENTITY)
        .map(|a| a.domain_input.clone());
    let input = match username {
        Some(input) if draft.ssh_login_identities.iter().any(|i| i.matches("", true)) => {
            let focus = input.clone();
            let menu = match identity {
                KEY_RDP_IDENTITY => AsideOpenMenu::RdpIdentity,
                KEY_VNC_IDENTITY => AsideOpenMenu::VncIdentity,
                _ => AsideOpenMenu::TelnetIdentity,
            };
            NcCombobox::new(user, &input, opts, ui)
                .height(40.)
                .suggestions(messages.text("hostDetails.identity.suggestions"))
                .option_icon_badge(rgb(netcatty_ui::tokens::GREEN_500).into())
                .clearable(false)
                .searching(false)
                .open(has_matches && draft.open_menu == Some(menu))
                .active_index(draft.identity_active_row)
                .on_active_change(move |i, _, cx| {
                    HostAsideInteractiveState::update(input_owner, cx, |s| s.identity_active_row = i)
                })
                .on_open_change(move |open, window, cx| {
                    if open {
                        let handle = focus.read(cx).focus_handle(cx);
                        window.focus(&handle, cx);
                    }
                    HostAsideInteractiveState::update(input_owner, cx, |s| {
                        s.open_menu = open.then_some(menu);
                        s.identity_active_row = -1;
                    })
                })
                .on_select(move |id, w, cx| {
                    let draft = HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx);
                    if identity == KEY_RDP_IDENTITY {
                        if let Some(domain) = draft
                            .ssh_login_identities
                            .iter()
                            .find(|i| i.id == id.as_str())
                            .and_then(|i| i.domain.as_ref()).filter(|d| !d.is_empty())
                        {
                            if let Some(field) = &direct_domain {
                                field.update(cx, |v, cx| v.set_value(domain.clone(), w, cx));
                            }
                            UiInputRegistry::set_value(KEY_RDP_DOMAIN, domain, w, cx);
                        }
                    }
                    if direct {
                        if let Some(saved) = draft
                            .ssh_login_identities
                            .iter()
                            .find(|i| i.id == id.as_str())
                        {
                            input.update(cx, |v, cx| v.set_value(saved.username.clone(), w, cx));
                        }
                        if let Some(field) = &select_pass {
                            field.update(cx, |v, cx| v.set_value("", w, cx));
                        }
                        HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |s| {
                            s.selected_identity_id = Some(id.to_string())
                        });
                    }
                    UiInputRegistry::set_value(identity, &id, w, cx);
                    UiInputRegistry::set_value(user, "", w, cx);
                    UiInputRegistry::set_value(password, "", w, cx);
                    HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |s| s.open_menu = None);
                })
                .into_any_element()
        }
        Some(input) => NcInput::new(&input, ui)
            .size(NcInputSize::HostField)
            .into_any_element(),
        _ => NcRegisteredInput::new(
            user,
            "",
            messages.text("hostDetails.username.placeholder"),
            ui,
        )
        .size(NcInputSize::HostField)
        .into_any_element(),
    };
    let rows = rows.child(input);
    if let Some(pass) = pass {
        let entered = !pass.read(cx).value().is_empty();
        rows.child(
            NcInput::new(&pass, ui)
                .size(NcInputSize::HostField)
                .mask_toggle(true),
        )
        .when(entered && direct, move |rows| {
            rows.child(help_setting_row(
                ui,
                messages.text("hostDetails.password.save"),
                None,
                NcSwitch::new("host-aside-save-password", draft.save_password, ui).on_change(
                    move |value, _, cx| {
                        HostAsideInteractiveState::update(input_owner, cx, |s| s.save_password = value)
                    },
                ),
            ))
        })
        .when(
            entered && !direct && identity != KEY_TELNET_IDENTITY,
            |rows| {
                rows.child(
                    div()
                        .px(px(4.))
                        .text_xs()
                        .text_color(ui.muted_foreground)
                        .child(messages.text("hostDetails.companion.credentials.manualHint")),
                )
            },
        )
    } else {
        rows.child(
            NcRegisteredInput::new(
                password,
                "",
                messages.text("hostDetails.password.placeholder"),
                ui,
            )
            .size(NcInputSize::HostField)
            .masked(true)
            .mask_toggle(true),
        )
    }
}
