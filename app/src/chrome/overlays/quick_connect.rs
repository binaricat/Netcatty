use super::*;
use gpui_kit::base::A11yDisabledExt as _;

pub(crate) fn quick_connect_warning(
    warnings: &[String],
    messages: crate::chrome::i18n::Messages,
) -> Div {
    let options = warnings.join(", ");
    let label = messages.format("quickConnect.warning.unparsedOptions", &[("options", &options)]);
    div()
        .debug_selector(|| label.clone())
        .w_full()
        .rounded(px(8.))
        .px(px(12.))
        .py(px(8.))
        .border_1()
        .border_color(rgb(0xf59e0b).opacity(0.30))
        .bg(rgb(0xf59e0b).opacity(0.10))
        .text_xs()
        .text_color(rgb(0xd97706))
        .child(label)
}

#[allow(clippy::too_many_arguments)]
pub fn render_quick_connect_wizard<V: 'static>(
    tokens: &NetcattyTokens,
    state: &QuickConnectState,
    endpoint: &Entity<InputState>,
    username: &Entity<InputState>,
    password: &Entity<InputState>,
    domain: &Entity<InputState>,
    ports: &[Entity<InputState>],
    keys: &[QuickConnectKeyOption],
    identities: &[QuickConnectIdentityOption],
    on_action: impl Fn(&mut V, OverlayAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    use OverlayAction::*;
    let messages = crate::chrome::i18n::Messages::current(cx);
    let active = tokens.primary;
    let border = tokens.border;
    let muted = tokens.muted_foreground;
    let hover = tokens.secondary;
    let host = endpoint.read(cx).value().trim().to_owned();
    let selected_identity = identities.iter().find(|i| Some(&i.id) == state.selected_identity_id.as_ref());
    let usable = is_quick_connect_identity_usable(selected_identity, keys, state.protocol);
    let can_proceed = state.can_proceed(
        &host,
        &username.read(cx).value(),
        &password.read(cx).value(),
        keys,
        identities,
    );
    let first = state.step == QuickConnectStep::Protocol;
    let split = state.step == QuickConnectStep::Auth;
    let button =
        |id: String, label: String, action: OverlayAction, selected: bool, enabled: bool| {
            let on_click = on_action.clone();
            let footer = id == "qc-back" || id == "qc-next";
            let back = id == "qc-back" && !first;
            let detach = id == "qc-detach";
            let method = matches!(id.as_str(), "qc-password-mode" | "qc-key-mode");
            let add = id == "qc-add-key";
            let joined = id == "qc-next" && split;
            let button = div()
                .debug_selector(|| id.clone())
                .id(SharedString::from(id.clone()))
                .role(Role::Button)
                .aria_label(label.clone())
                .h(px(if footer {
                    40.
                } else if detach || method || add {
                    36.
                } else {
                    32.
                }))
                .px(px(if footer { 16. } else { 10. }))
                .when(id == "qc-footer-add-key", |b| b.mr(px(8.)))
                .when(joined, |b| b.rounded_l(px(8.)))
                .when(!joined, |b| b.rounded(px(8.)))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(14.))
                .line_height(px(20.))
                .font_weight(FontWeight::MEDIUM)
                .when(back, |b| {
                    b.gap(px(8.))
                        .child(Icon::new(IconName::ArrowLeft).size(px(14.)))
                })
                .when(method || add, |b| {
                    b.w_full().gap(px(8.)).child(Icon::new(match id.as_str() {
                        "qc-password-mode" => IconName::Lock,
                        "qc-key-mode" => IconName::Key,
                        _ => IconName::Plus,
                    }).size(px(14.)))
                })
                .when(method, |b| b.aria_selected(selected))
                .child(label)
                .bg(if selected {
                    active
                } else if detach || add || method {
                    tokens.background
                } else {
                    hover
                })
                .when(detach || add, |b| {
                    b.w_full().border_1().border_color(border.alpha(0.75))
                })
                .text_color(if joined && !enabled {
                    tokens.primary_foreground.alpha(0.5)
                } else if selected {
                    tokens.primary_foreground
                } else {
                    tokens.foreground
                })
                .when(method && !selected, |b| b.bg(transparent_black()).text_color(muted)
                    .hover(move |s| s.bg(hover).text_color(tokens.foreground)))
                .when(!enabled && !joined, |button| button.opacity(0.5));
            if enabled {
                button
                    .focusable()
                    .tab_index(0)
                    .cursor_pointer()
                    .when(!method || selected, |b| b.hover(|style| style.opacity(0.85)))
                    .focus(move |style| style.border_1().border_color(active))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        cx.stop_propagation();
                        on_click(view, action.clone(), window, cx);
                    }))
                    .into_any_element()
            } else {
                button.a11y_disabled(true).into_any_element()
            }
        };
    let field = |label: &str, input: &Entity<InputState>| {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.))
            .text_sm()
            .child(label.to_owned())
            .child(Input::new(input))
    };
    let mut body = div()
        .id("quick-connect-steps")
        .w_full()
        .max_h(relative(0.84))
        .min_h_0()
        .overflow_y_scroll()
        .px(px(24.))
        .py(px(16.))
        .flex()
        .flex_col()
        .gap(px(12.));
    match state.step {
        QuickConnectStep::Protocol => {
            if state.target_hostname.is_empty() {
                body = body.child(field(messages.text("hostForm.field.hostname"), endpoint));
            }
            body = body.child(
                div()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .mb(px(4.))
                    .flex_shrink_0()
                    .font_weight(FontWeight::MEDIUM)
                    .child(messages.text("protocolSelect.chooseProtocol")),
            );
            for (i, &(proto, name, prefix, _)) in QUICK_CONNECT_PROTOCOLS.iter().enumerate() {
                let on_select = on_action.clone();
                let selected = proto == state.protocol;
                let colors = protocol_colors(proto);
                let subtitle = if prefix.ends_with("://") {
                    format!("{prefix}{host}")
                } else {
                    format!("{prefix} {host}")
                };
                let group = SharedString::from(format!("qc-{}", proto.as_str()));
                let mut title = div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(16.))
                    .line_height(px(24.))
                    .text_color(if selected { tokens.foreground } else { muted })
                    .group_hover(group.clone(), |s| s.text_color(tokens.foreground))
                    .font_weight(if selected {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .child(name);
                if matches!(proto, HostProtocol::Rdp | HostProtocol::Vnc) {
                    title = title.child(
                        div()
                            .rounded_full()
                            .px(px(6.))
                            .line_height(px(16.))
                            .border_1()
                            .border_color(colors.accent.alpha(0.2))
                            .bg(colors.badge_bg)
                            .text_color(colors.badge_fg)
                            .text_size(px(10.))
                            .child(if proto == HostProtocol::Rdp {
                                "Remote Desktop"
                            } else {
                                "RFB Desktop"
                            }),
                    );
                }
                let mut row = div()
                    .debug_selector(|| format!("qc-{}", proto.as_str()))
                    .id(group.clone())
                    .group(group)
                    .role(Role::Button)
                    .aria_label(name)
                    .focusable()
                    .tab_index(0)
                    .focus(move |style| style.border_color(active))
                    .w_full()
                    .min_h(px(68.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(16.))
                    .rounded(px(12.))
                    .border_2()
                    .border_color(if selected { active } else { border.alpha(0.6) })
                    .when(selected, |el| {
                        el.shadow(vec![BoxShadow::new(px(0.), px(0.), active.alpha(0.30))
                            .spread_radius(px(1.))])
                    })
                    .when(!selected, |el| {
                        el.hover(move |s| s.bg(hover.alpha(0.5)).border_color(border))
                    })
                    .bg(if selected {
                        // GPUI shadows also paint under the card. Keep the ring out of the tint.
                        tokens.background.blend(active.alpha(0.12))
                    } else {
                        tokens.background
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(move |v, _, w, cx| {
                        on_select(v, QuickConnectSetProtocol(proto), w, cx)
                    }))
                    .child(
                        div()
                            .size(px(40.))
                            .rounded(px(8.))
                            .bg(if selected {
                                colors.accent
                            } else {
                                colors.badge_bg
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(render_protocol_icon(
                                proto,
                                18.,
                                if selected {
                                    rgb(0xffffff).into()
                                } else {
                                    colors.accent
                                },
                            )),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .child(title)
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(12.))
                                    .line_height(px(16.))
                                    .font_family(MONO_FONT_FAMILY)
                                    .text_color(if selected {
                                        tokens.foreground.alpha(0.75)
                                    } else {
                                        muted
                                    })
                                    .child(subtitle),
                            ),
                    );
                if proto == HostProtocol::Vnc && selected {
                    if let Some(display) = format_vnc_display_number(state.port) {
                        row = row.child(
                            div()
                                .text_size(px(11.))
                                .line_height(px(16.))
                                .font_family(MONO_FONT_FAMILY)
                                .rounded(px(4.))
                                .px(px(6.))
                                .py(px(2.))
                                .border_1()
                                .border_color(colors.accent.alpha(0.25))
                                .bg(colors.accent.alpha(0.12))
                                .text_color(colors.badge_fg)
                                .child(display),
                        );
                    }
                }
                body = body.child(
                    row.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .flex_none()
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(16.))
                                    .text_color(muted)
                                    .child(messages.text("protocolSelect.port")),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("qc-port-{}", proto.as_str())))
                                    .w(px(78.))
                                    .debug_selector(move || format!("qc-port-{}", proto.as_str()))
                                    .on_click(|_, _, cx| cx.stop_propagation())
                                    .child(
                                        Input::new(&ports[i])
                                            .min_h(px(28.))
                                            .max_h(px(28.))
                                            .rounded(px(8.))
                                            .px(px(6.))
                                            .text_center()
                                            .text_size(px(12.))
                                            .font_family(MONO_FONT_FAMILY),
                                    ),
                            ),
                    ),
                );
            }
            if state.protocol != HostProtocol::Telnet && !identities.is_empty() {
                use netcatty_ui::controls::{NcCombobox, NcComboboxOption};
                if let Some(input) = &state.identity_search {
                    let options = identities.iter().map(|id| {
                        NcComboboxOption::new(id.id.clone(), id.label.clone())
                            .sublabel(id.username.clone()).icon(IconName::User)
                    }).collect();
                    let dispatch = {
                        let listener = on_action.clone();
                        let owner = cx.weak_entity();
                        move |action, window: &mut Window, cx: &mut App| {
                            let _ = owner.update(cx, |v, cx| listener(v, action, window, cx));
                        }
                    };
                    let open = dispatch.clone();
                    let highlight = dispatch.clone();
                    let select = dispatch.clone();
                    let label = messages.text("quickConnect.identity.label");
                    let hint = if let Some(selected) = selected_identity {
                        messages.format("quickConnect.identity.selectedHint",
                            &[("username", selected.username.as_str())])
                    } else {
                        messages.text("quickConnect.identity.hint").to_owned()
                    };
                    let picker = NcCombobox::new("qc-identities", input, options, &crate::ui_bridge::to_ui_tokens(tokens))
                        .in_dialog().icon(IconName::User).height(40.)
                        .aria_label(label.to_owned())
                        .clearable(true)
                        .selected(state.selected_identity_id.clone().unwrap_or_default())
                        .input_text(input.read(cx).value())
                        .searching(state.identity_searching)
                        .active_index(state.identity_active)
                        .open(state.identity_dropdown_open)
                        .empty_text(messages.text("quickConnect.identity.empty").to_owned())
                        .on_open_change(move |value, w, cx| open(QuickConnectSetIdentityDropdown(value), w, cx))
                        .on_active_change(move |index, w, cx| highlight(QuickConnectHighlightIdentity(index), w, cx))
                        .on_select(move |id, w, cx| select(QuickConnectSelectIdentity(Some(id.to_string())), w, cx))
                        .on_clear(move |_, w, cx| dispatch(QuickConnectSelectIdentity(None), w, cx));
                    body = body.child(div().w_full().flex().flex_col().flex_none().gap(px(12.)).pt(px(12.))
                        .child(div().text_size(px(14.)).line_height(px(20.)).font_weight(FontWeight::MEDIUM).text_color(tokens.foreground).child(label))
                        .child(picker)
                        .child(div().mt(px(4.)).text_size(px(12.)).line_height(px(16.)).text_color(muted).child(hint)));
                }
            }
        }
        QuickConnectStep::Username => {
            body = body.child(field(messages.text("terminal.auth.username"), username));
            if state.protocol == HostProtocol::Rdp {
                body = body.child(field(messages.text("quickConnect.rdp.domain"), domain));
            }
        }
        QuickConnectStep::KnownHost => {
            if let Some((kind, fingerprint)) = &state.known_host_info {
                body = body.child(format!("{kind}  {fingerprint}"));
            }
        }
        QuickConnectStep::Auth => {
            if state.selected_identity_id.is_some() {
                let mut panel = div().rounded(px(12.)).p(px(16.)).bg(active.alpha(0.05))
                    .border_1().border_color(active.alpha(0.4)).flex().flex_col().gap(px(12.));
                if let Some(identity) = selected_identity {
                    let method = messages.text(match identity.auth_method {
                        QuickConnectAuthMethod::Password => "quickConnect.identity.method.password",
                        QuickConnectAuthMethod::Key => "quickConnect.identity.method.key",
                        QuickConnectAuthMethod::Certificate => "quickConnect.identity.method.certificate",
                    });
                    panel = panel.child(div().flex().items_center().gap(px(12.))
                        .child(div().flex().items_center().justify_center().size(px(36.))
                            .rounded(px(8.)).bg(active.alpha(0.15))
                            .child(Icon::new(IconName::User).size(px(18.)).text_color(active)))
                        .child(div().flex_1().min_w_0()
                            .child(div().truncate().text_size(px(16.)).line_height(px(24.)).font_weight(FontWeight::MEDIUM).child(identity.label.clone()))
                            .child(div().truncate().text_size(px(12.)).line_height(px(16.)).text_color(muted).child(format!("{} · {method}", identity.username)))));
                }
                if !usable {
                    panel = panel.child(div().debug_selector(|| "qc-unavailable".into())
                        .text_size(px(12.)).line_height(px(16.)).text_color(tokens.destructive)
                        .child(messages.text("quickConnect.identity.unavailable")));
                }
                body = body.child(panel.child(button(
                    "qc-detach".into(),
                    messages.text("quickConnect.identity.useCustom").into(),
                    QuickConnectDetachIdentity,
                    false,
                    true,
                )));
            } else {
                if matches!(
                    state.protocol,
                    HostProtocol::Ssh | HostProtocol::Et | HostProtocol::Mosh | HostProtocol::Telnet
                ) {
                    body = body.child(
                        div()
                            .id("qc-auth-tabs")
                            .debug_selector(|| "qc-auth-tabs".into())
                            .w_full()
                            .p(px(4.))
                            .rounded(px(8.))
                            .border_1().border_color(border.alpha(0.60))
                            .bg(tokens.secondary.alpha(0.80))
                            .flex()
                            .gap(px(4.))
                            .child(
                                div().flex_1().child(button(
                                    "qc-password-mode".into(),
                                    messages.text("terminal.auth.password").into(),
                                    QuickConnectSetAuthMethod(QuickConnectAuthMethod::Password),
                                    state.auth_method == QuickConnectAuthMethod::Password,
                                    true,
                                )),
                            )
                            .child(
                                div().flex_1().child(button(
                                    "qc-key-mode".into(),
                                    messages.text("terminal.auth.sshKey").into(),
                                    QuickConnectSetAuthMethod(QuickConnectAuthMethod::Key),
                                    state.auth_method != QuickConnectAuthMethod::Password,
                                    true,
                                )),
                            ),
                    );
                }
                if state.auth_method == QuickConnectAuthMethod::Password {
                    let on_eye = on_action.clone();
                    body = body.child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .text_sm()
                            .child(messages.text("terminal.auth.passwordLabel"))
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(div().flex_1().min_w_0().child(Input::new(password)))
                                    .child(
                                        div()
                                            .id("qc-show-password")
                                            .debug_selector(|| "qc-show-password".into())
                                            .role(Role::Button).focusable().tab_index(0)
                                            .aria_label(messages.text("terminal.auth.password"))
                                            .w(px(32.))
                                            .h(px(32.))
                                            .rounded(px(6.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .text_color(muted)
                                            .hover(move |s| s.bg(hover).text_color(tokens.foreground))
                                            .on_click(cx.listener(move |v, _, w, cx| {
                                                cx.stop_propagation();
                                                on_eye(v, QuickConnectToggleShowPassword, w, cx);
                                            }))
                                            .child(
                                                Icon::new(if state.show_password {
                                                    IconName::EyeOff
                                                } else {
                                                    IconName::Eye
                                                })
                                                .size(px(16.)),
                                            ),
                                    ),
                            ),
                    );
                    if state.protocol == HostProtocol::Vnc {
                        body = body
                            .child(div().text_xs().text_color(muted).child(messages.text("quickConnect.vnc.passwordHint")))
                            .child(button(
                                "qc-vnc-username".into(),
                                messages.text("quickConnect.vnc.optionalUsername").into(),
                                QuickConnectToggleVncUsername,
                                false,
                                true,
                            ));
                        if state.vnc_username_open {
                            body = body
                                .child(div().debug_selector(|| "qc-optional-username-input".into()).child(Input::new(username)))
                                .child(div().text_xs().text_color(muted).child(messages.text("quickConnect.vnc.optionalUsernameHint")));
                        }
                    }
                } else {
                    let usable_keys: Vec<_> =
                        keys.iter().filter(|key| !key.certificate).collect();
                    if usable_keys.is_empty() {
                        body = body.child(
                            div()
                                .id("qc-keys-empty")
                                .debug_selector(|| "qc-keys-empty".into())
                                .w_full()
                                .p(px(12.))
                                .rounded(px(8.))
                                .border_1().border_dashed()
                                .border_color(border.alpha(0.60))
                                .text_center()
                                .text_sm()
                                .text_color(muted)
                                .child(messages.text("terminal.auth.noKeysHint")),
                        );
                    } else {
                        let background = tokens.background;
                        let row_h = 68.0_f32;
                        let key_count = usable_keys.len();
                        let list_h = (key_count as f32 * row_h - 8.).min(192.0);
                        let key_rows: std::rc::Rc<Vec<(String, String, String, bool)>> = std::rc::Rc::new(
                            usable_keys
                                .into_iter()
                                .map(|key| {
                                    (
                                        key.id.clone(),
                                        key.label.clone(),
                                        format!("Type {}", key.key_type),
                                        state.selected_key_id.as_ref() == Some(&key.id),
                                    )
                                })
                                .collect(),
                        );
                        let view_weak = cx.entity().downgrade();
                        let on_pick_key = on_action.clone();
                        let fg = tokens.foreground;
                        let primary_fg = tokens.primary_foreground;
                        let list = div()
                            .id("qc-keys-list")
                            .debug_selector(|| "qc-keys-list".into())
                            .w_full()
                            .h(px(list_h))
                            .overflow_hidden()
                            .child(
                                uniform_list("qc-keys-virtual-list", key_count, move |range, _, _| {
                                    range
                                        .map(|ix| {
                                            let (key_id, label, kind, selected) = &key_rows[ix];
                                            let dom_id = format!("qc-key-{key_id}");
                                            let key_id_click = key_id.clone();
                                            let view = view_weak.clone();
                                            let on_click = on_pick_key.clone();
                                            let selected = *selected;
                                            div()
                                                .w_full()
                                                .h(px(row_h))
                                                .child(
                                                    div()
                                                        .debug_selector({
                                                            let id = dom_id.clone();
                                                            move || id.clone()
                                                        })
                                                        .id(SharedString::from(dom_id))
                                                        .role(Role::Button)
                                                        .aria_selected(selected)
                                                        .aria_label(format!("{label}, {kind}"))
                                                        .w_full().h(px(60.)).px(px(12.))
                                                        .rounded(px(8.)).border_2()
                                                        .border_color(if selected { active } else { border.alpha(0.6) })
                                                        .bg(if selected { background.blend(active.alpha(0.12)) } else { background.alpha(0.6) })
                                                        .flex().items_center().gap(px(12.))
                                                        .focusable().tab_index(0).cursor_pointer()
                                                        .when(!selected, |b| b.hover(move |s| s.bg(hover.alpha(0.5)).border_color(border)))
                                                        .focus(move |style| style.border_color(active))
                                                        .on_click(move |_, window, cx| {
                                                            cx.stop_propagation();
                                                            let _ = view.update(cx, |v, cx| {
                                                                on_click(
                                                                    v,
                                                                    QuickConnectSelectKey(
                                                                        key_id_click.clone(),
                                                                    ),
                                                                    window,
                                                                    cx,
                                                                );
                                                            });
                                                        })
                                                        .child(div().size(px(32.)).flex_shrink_0().rounded(px(8.))
                                                            .flex().items_center().justify_center()
                                                            .bg(if selected { active } else { active.alpha(0.10) })
                                                            .text_color(if selected { primary_fg } else { active })
                                                            .child(Icon::new(IconName::Key).size(px(14.))))
                                                        .child(div().min_w_0().flex_1().flex().flex_col()
                                                            .child(div().truncate().text_size(px(14.)).line_height(px(20.))
                                                                .font_weight(FontWeight::MEDIUM).text_color(fg).child(label.clone()))
                                                            .child(div().truncate().text_size(px(12.)).line_height(px(16.))
                                                                .text_color(muted).child(kind.clone()))),
                                                )
                                        })
                                        .collect()
                                })
                                .size_full(),
                            );
                        body = body.child(list);
                    }
                    body = body.child(button(
                        "qc-add-key".into(),
                        messages.text("quickConnect.addKey").into(),
                        QuickConnectAddKey,
                        false,
                        true,
                    ));
                }
            }
        }
    }
    if let Some(error) = &state.error {
        body = body.child(
            div()
                .text_sm()
                .text_color(tokens.destructive)
                .child(error.clone()),
        );
    }
    let empty_key_auth = state.step == QuickConnectStep::Auth
        && state.selected_identity_id.is_none()
        && state.auth_method != QuickConnectAuthMethod::Password
        && !keys.iter().any(|k| !k.certificate);
    let mut footer = div()
        .w_full()
        .flex_none().border_t_1()
        .border_color(border.alpha(0.50))
        .px(px(24.))
        .py(px(16.))
        .flex()
        .items_center()
        .child(button(
            "qc-back".into(),
            messages.text(if first { "common.close" } else { "common.back" }).into(),
            if first {
                QuickConnectClose
            } else {
                QuickConnectBack
            },
            false,
            true,
        ))
        .child(div().flex_1());
    if empty_key_auth {
        footer = footer.child(button(
            "qc-footer-add-key".into(),
            messages.text("quickConnect.addKey").into(),
            QuickConnectAddKey,
            false,
            true,
        ));
    }
    footer = footer.child(button(
        "qc-next".into(),
        messages.text(if first && usable {
            "quickConnect.identity.connect"
        } else {
            "common.continue"
        }).into(),
        QuickConnectContinue,
        true,
        can_proceed,
    ));
    let save_trigger_bounds = std::rc::Rc::new(std::cell::Cell::new(None::<Bounds<Pixels>>));
    if state.step == QuickConnectStep::Auth {
        let measured_trigger = save_trigger_bounds.clone();
        let on_save_toggle = on_action.clone();
        footer = footer.child(
            div()
                .id("qc-save-menu")
                .role(Role::Button)
                .aria_label(messages.text("terminal.auth.continueSave"))
                .aria_expanded(state.save_menu_open)
                .when(can_proceed, |button| {
                    button.focusable().tab_index(0)
                        .focus(move |style| style.border_1().border_color(tokens.primary_foreground))
                })
                .relative()
                .child(canvas(move |bounds, _, _| measured_trigger.set(Some(bounds)), |_, _, _, _| {}).absolute().inset_0().size_full())
                .debug_selector(|| "qc-save-menu".into())
                .h(px(40.))
                .w(px(31.))
                .rounded_r(px(8.))
                .border_l_1().border_color(tokens.primary_foreground.alpha(0.2))
                .bg(active)
                .text_color(if can_proceed { tokens.primary_foreground } else { tokens.primary_foreground.alpha(0.5) })
                .flex()
                .items_center()
                .justify_center()
                .when(can_proceed, |v| {
                    v.cursor_pointer()
                        .hover(|s| s.opacity(0.85))
                        .on_click(cx.listener(move |v, _, w, cx| {
                            cx.stop_propagation();
                            on_save_toggle(v, QuickConnectToggleSaveMenu, w, cx);
                        }))
                })
                .child(Icon::new(IconName::ChevronDown).size(px(14.)))
                .a11y_disabled(!can_proceed),
        );
    }
    let endpoint_label = format_host_port(&host, state.port);
    let title = messages.format("quickConnect.connectTitle", &[("host", &endpoint_label)]);
    let username = username.read(cx).value();
    let destination = if username.is_empty() {
        endpoint_label
    } else {
        format!("{username}@{endpoint_label}")
    };
    let subtitle = format!("{} {destination}", state.protocol.as_str().to_ascii_uppercase());
    let esc = on_action.clone();
    let dismiss_menus_on_card = on_action.clone();
    let on_hdr_close = on_action.clone();
    let mut card = div()
        .id("quick-connect-dialog")
        .role(Role::Dialog)
        .aria_label(title.clone())
        .debug_selector(|| "quick-connect-dialog".into())
        .relative()
        .w(px(560.))
        .max_w(relative(0.9))
        .max_h(relative(0.95))
        .rounded(px(16.))
        .bg(tokens.background)
        .border_1()
        .border_color(border)
        .shadow(vec![
            BoxShadow::new(px(0.), px(25.), gpui_kit::black().opacity(0.25))
                .blur_radius(px(25.)).spread_radius(px(-12.)),
            BoxShadow::new(px(0.), px(12.), gpui_kit::black().opacity(0.15))
                .blur_radius(px(12.)).spread_radius(px(-8.)),
        ])
        .flex()
        .flex_col()
        .overflow_hidden()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_key_down(cx.listener(move |v, ev: &KeyDownEvent, w, cx| {
            if ev.keystroke.key == "escape" {
                cx.stop_propagation();
                esc(v, QuickConnectDismissMenus, w, cx)
            }
        }))
        .child(
            div()
                .flex_none().px(px(24.))
                .py(px(16.))
                .border_b_1()
                .border_color(border.alpha(0.50))
                .flex()
                .items_center()
                .gap(px(8.))
                .child(Icon::new(IconName::Plug).size(px(18.)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().truncate().text_size(px(16.)).line_height(px(24.)).font_weight(FontWeight::SEMIBOLD).child(title))
                        .when(!first, |header| header.child(div().truncate().text_size(px(12.)).line_height(px(16.)).font_family(MONO_FONT_FAMILY).text_color(muted).child(subtitle))),
                )
                // Official `QuickConnectWizard.tsx:787-799`: header `X` (`h-8 w-8`) renders ONLY when `step !== 'protocol'`.
                .when(!first, |hdr| {
                    hdr.child(
                        div()
                            .id("qc-close")
                            .role(Role::Button)
                            .aria_label(messages.text("common.close"))
                            .focusable()
                            .tab_index(0)
                            .focus(move |style| style.border_1().border_color(active))
                            .debug_selector(|| "qc-close".into())
                            .w(px(32.))
                            .h(px(32.))
                            .rounded(px(6.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(muted)
                            .hover(move |s| s.bg(hover).text_color(tokens.foreground))
                            .on_click(cx.listener(move |v, _, w, cx| {
                                cx.stop_propagation();
                                on_hdr_close(v, QuickConnectClose, w, cx);
                            }))
                            .child(Icon::new(IconName::X).size(px(16.))),
                    )
                }),
        )
        .when(!state.warnings.is_empty(), |card| {
            card.child(div().w_full().px(px(24.)).pb(px(8.)).flex_shrink_0()
                .child(quick_connect_warning(&state.warnings, messages)))
        })
        .child(body)
        .child(footer);
    if state.save_menu_open {
        let on_save_connect = on_action.clone();
        card = card.child(
            div()
                .id("qc-save-dropdown")
                .role(Role::Menu)
                .debug_selector(|| "qc-save-dropdown".into())
                .absolute()
                .bottom(px(60.))
                .right(px(24.))
                .w(px(176.))
                .p(px(4.))
                .rounded(px(8.))
                .bg(tokens.popover)
                .border_1()
                .border_color(border)
                .shadow_lg()
                .on_mouse_down_out(cx.listener(move |v, ev: &MouseDownEvent, w, cx| {
                    if !save_trigger_bounds.get().is_some_and(|b| b.contains(&ev.position)) {
                        dismiss_menus_on_card(v, QuickConnectDismissMenus, w, cx);
                    }
                }))
                .child(
                    div()
                        .id("qc-save")
                        .role(Role::MenuItem)
                        .aria_label(messages.text("terminal.auth.continueSave"))
                        .debug_selector(|| "qc-save".into())
                        .w_full()
                        .h(px(32.))
                        .px(px(10.))
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .text_sm()
                        .text_color(tokens.foreground)
                        .when(!can_proceed, |v| v.opacity(0.45))
                        .when(can_proceed, |v| {
                            v.cursor_pointer()
                                .hover(move |s| s.bg(hover))
                                .on_click(cx.listener(move |v, _, w, cx| {
                                    cx.stop_propagation();
                                    on_save_connect(v, QuickConnectConnect { save: true }, w, cx);
                                }))
                                .focusable()
                                .tab_index(0)
                        })
                        .child(messages.text("terminal.auth.continueSave"))
                        .a11y_disabled(!can_proceed),
                ),
        );
    }
    deferred(QuickConnectOverlay(card.into_any_element())).with_priority(Z_DIALOG)
}

// The wizard can open above any tab. Center against the full window, even
// when the body hosting the overlay starts below the tab strip.
#[derive(IntoElement)]
struct QuickConnectOverlay(AnyElement);

impl RenderOnce for QuickConnectOverlay {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let viewport = window.viewport_size();
        anchored().position(point(px(0.), px(0.))).child(
            div()
                .id("quick-connect-backdrop")
                .w(viewport.width)
                .h(viewport.height)
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(self.0)
                .with_animation(
                    "quick-connect-fade-in",
                    gpui_kit::Animation::new(std::time::Duration::from_millis(200))
                        .with_easing(gpui_kit::ease_out_quint()),
                    |el, delta| el.opacity(delta),
                ),
        )
    }
}
