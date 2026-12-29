use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_cert_dialog<V: 'static>(
    tokens: &NetcattyTokens,
    ui_tokens: &UiTokens,
    session_id: &str,
    protocol: HostProtocol,
    hostname: &str,
    port: u16,
    cert: &PendingCertificatePrompt,
    previous_fingerprint: Option<&str>,
    copied: bool,
    on_action: impl Fn(&mut V, RemoteDesktopAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &Context<V>,
) -> impl IntoElement {
    let rd_messages = netcatty_ui::i18n::Messages::current(cx);
    let is_changed = previous_fingerprint.is_some();
    let normalized_fp = known_certs::normalize_cert_fingerprint(&cert.fingerprint_sha256);
    let display_fp = if normalized_fp.is_empty() {
        cert.fingerprint_sha256.clone()
    } else {
        normalized_fp
    };

    let cert_protocol = if protocol == HostProtocol::Rdp {
        known_certs::CertProtocol::Rdp
    } else {
        known_certs::CertProtocol::Vnc
    };
    let host_owned = hostname.to_string();
    let fp_copy = display_fp.clone();
    let fp_trust = display_fp.clone();
    let subj_trust = cert.subject.clone();
    let cert_details = get_pending_cert_details(session_id).unwrap_or_default();
    let issuer_trust = cert_details.issuer.clone();
    let valid_from_trust = cert_details.valid_from.clone();
    let valid_to_trust = cert_details.valid_to.clone();
    let issuer_display = cert_details
        .issuer
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "—".to_string());
    let valid_from_display = cert_details
        .valid_from
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "—".to_string());
    let valid_to_display = cert_details
        .valid_to
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "—".to_string());
    let sans_display = if cert_details.sans.is_empty() {
        "—".to_string()
    } else {
        cert_details.sans.join(", ")
    };

    let sid_copy = session_id.to_string();
    let weak_copy = cx.weak_entity();
    let weak_reject = cx.weak_entity();
    let weak_once = cx.weak_entity();
    let weak_always = cx.weak_entity();

    let on_reject = on_action.clone();
    let on_once = on_action.clone();
    let on_always = on_action;

    let title = if is_changed {
        "Certificate Fingerprint Changed"
    } else {
        "Verify Remote Desktop Certificate"
    };
    let desc = if is_changed {
        format!(
            "The TLS certificate presented by {hostname}:{port} does not match the previously trusted fingerprint. This could indicate a server renewal or a man-in-the-middle attack."
        )
    } else {
        format!(
            "First time connecting to {} server {hostname}:{port}. Verify the SHA-256 certificate fingerprint before sending credentials.",
            protocol.badge_label()
        )
    };

    let footer = div()
        .border_t_1()
        .border_color(tokens.border)
        .px(px(16.))
        .py(px(12.))
        .justify_end()
        .flex_wrap()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(
            NcButton::new("rd-cert-reject", ui_tokens)
                .variant(NcButtonVariant::Ghost)
                .size(NcButtonSize::Sm)
                .label("Reject")
                .on_click(move |_, w, cx| {
                    let _ = weak_reject.update(cx, |v, cx| {
                        on_reject(v, RemoteDesktopAction::CertificateDecision(false), w, cx);
                    });
                }),
        )
        .child(
            NcButton::new("rd-cert-accept-once", ui_tokens)
                .variant(NcButtonVariant::Outline)
                .size(NcButtonSize::Sm)
                .label("Accept Once")
                .on_click(move |_, w, cx| {
                    let _ = weak_once.update(cx, |v, cx| {
                        on_once(v, RemoteDesktopAction::CertificateDecision(true), w, cx);
                    });
                }),
        )
        .child(
            NcButton::new("rd-cert-trust-always", ui_tokens)
                .variant(if is_changed {
                    NcButtonVariant::Destructive
                } else {
                    NcButtonVariant::Default
                })
                .size(NcButtonSize::Sm)
                .icon(IconName::ShieldCheck)
                .label(if is_changed {
                    "Update & Trust Always"
                } else {
                    "Trust Always"
                })
                .on_click(move |_, w, cx| {
                    let now_ms = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_millis() as u64)
                        .unwrap_or(0);
                    if known_certs::app_known_certs(cx)
                        .write()
                        .trust(
                            cert_protocol,
                            &host_owned,
                            port,
                            &fp_trust,
                            Some(subj_trust.clone()),
                            issuer_trust.clone(),
                            valid_from_trust.clone(),
                            valid_to_trust.clone(),
                            now_ms,
                        )
                        .is_none()
                    {
                        return;
                    }
                    cx.refresh_windows();
                    let _ = weak_always.update(cx, |v, cx| {
                        on_always(v, RemoteDesktopAction::CertificateDecision(true), w, cx);
                    });
                }),
        );
    let body = div().p(px(20.)).flex().flex_col().gap(px(12.))
        .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(title))
        .child(div().text_size(px(12.)).line_height(px(17.)).whitespace_normal()
            .text_color(tokens.muted_foreground).child(desc))
        // Protocol-branded 2-part header + tinted status callout card (`RemoteDesktopCertDialog.tsx:64-155`, `rdplug-093`)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .w(px(32.0))
                                        .h(px(32.0))
                                        .rounded(px(8.0))
                                        .bg(if matches!(protocol, HostProtocol::Vnc) {
                                            Hsla::from(rgb(0x14B8A6)).alpha(0.14)
                                        } else {
                                            Hsla::from(rgb(0x3B82F6)).alpha(0.14)
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(render_protocol_icon(
                                            protocol,
                                            16.0,
                                            if matches!(protocol, HostProtocol::Vnc) {
                                                Hsla::from(rgb(0x14B8A6))
                                            } else {
                                                Hsla::from(rgb(0x3B82F6))
                                            },
                                        )),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .child(render_protocol_badge(protocol))
                                        .child(
                                            div()
                                                .font_family(MONO_FONT_FAMILY)
                                                .text_size(px(11.5))
                                                .text_color(tokens.muted_foreground)
                                                .child(format!("{hostname}:{port}")),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .w(px(32.0))
                                .h(px(32.0))
                                .rounded(px(999.0))
                                .border_2()
                                .border_color(if is_changed {
                                    tokens.destructive.alpha(0.35)
                                } else {
                                    ui_tokens.amber().alpha(0.35)
                                })
                                .bg(if is_changed {
                                    tokens.destructive.alpha(0.12)
                                } else {
                                    ui_tokens.amber().alpha(0.12)
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    Icon::new(if is_changed {
                                        IconName::ShieldAlert
                                    } else {
                                        IconName::Shield
                                    })
                                    .size(px(16.0))
                                    .text_color(if is_changed {
                                        tokens.destructive
                                    } else {
                                        ui_tokens.amber()
                                    }),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .p(px(10.0))
                        .rounded(px(RADIUS_MD))
                        .border_1()
                        .border_color(if is_changed {
                            tokens.destructive.alpha(0.35)
                        } else {
                            ui_tokens.amber().alpha(0.30)
                        })
                        .bg(if is_changed {
                            tokens.destructive.alpha(0.08)
                        } else {
                            ui_tokens.amber().alpha(0.08)
                        })
                        .child(
                            div()
                                .w(px(28.0))
                                .h(px(28.0))
                                .rounded(px(8.0))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(if is_changed {
                                    tokens.destructive.alpha(0.14)
                                } else {
                                    ui_tokens.amber().alpha(0.14)
                                })
                                .child(
                                    Icon::new(if is_changed {
                                        IconName::ShieldAlert
                                    } else {
                                        IconName::ShieldCheck
                                    })
                                    .size(px(15.0))
                                    .text_color(if is_changed {
                                        tokens.destructive
                                    } else {
                                        ui_tokens.amber()
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(tokens.foreground)
                                .child(if is_changed {
                                    "Remote certificate fingerprint changed since last trusted connection."
                                } else {
                                    "Verify the remote certificate fingerprint before trusting this host."
                                }),
                        ),
                ),
        )
        // Previously trusted fingerprint diff box when changed (`rdplug-065` / `rdplug-093`)
        .when_some(previous_fingerprint, |dlg, prev_fp| {
            dlg.child(
                div()
                    .p(px(10.0))
                    .rounded(px(RADIUS_MD))
                    .border_1()
                    .border_color(tokens.destructive.alpha(0.35))
                    .bg(tokens.destructive.alpha(0.10))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens.destructive)
                            .child(Icon::new(IconName::TriangleAlert).size(px(13.0)))
                            .child("Previously Trusted SHA-256"),
                    )
                    .child(
                        div()
                            .font_family(MONO_FONT_FAMILY)
                            .text_size(px(11.0))
                            .text_color(tokens.destructive)
                            .child(prev_fp.to_string()),
                    ),
            )
        })
        // Presented SHA-256 fingerprint + Copy button
        .child(
            div()
                .p(px(10.0))
                .rounded(px(RADIUS_MD))
                .bg(tokens.secondary.alpha(0.45))
                .border_1()
                .border_color(tokens.border.alpha(0.70))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(tokens.muted_foreground)
                                .child(
                                    Icon::new(IconName::Shield)
                                        .size(px(13.0))
                                        .text_color(tokens.primary),
                                )
                                .child("Presented SHA-256 Fingerprint"),
                        )
                        .child(
                            NcButton::new("rd-cert-copy-fp", ui_tokens)
                                .variant(NcButtonVariant::Ghost)
                                .size(NcButtonSize::Xs)
                                .icon(if copied { IconName::Check } else { IconName::Copy })
                                .label(if copied { rd_messages.text("remoteDesktop.ai.audit.copied") } else { rd_messages.text("action.copy") })
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        fp_copy.clone(),
                                    ));
                                    mutate_session_ui(&sid_copy, cx, |s| s.cert_copied = true);
                                    let _ = weak_copy.update(cx, |_, cx| cx.notify());
                                }),
                        ),
                )
                .child(
                    div()
                        .font_family(MONO_FONT_FAMILY)
                        .text_size(px(11.0))
                        .text_color(tokens.foreground)
                        .child(display_fp),
                ),
        )
        // Certificate metadata grid (`Subject`, `Issuer`, `Valid From`, `Valid To`, `SANs`) (`rdplug-065`/`093`)
        .child({
            let meta_row = |label: &'static str, value: String| {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .w(px(88.0))
                            .flex_shrink_0()
                            .text_color(tokens.muted_foreground)
                            .child(label),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(MONO_FONT_FAMILY)
                            .text_color(tokens.foreground)
                            .child(value),
                    )
            };
            div()
                .p(px(10.0))
                .rounded(px(RADIUS_MD))
                .border_1()
                .border_color(tokens.border.alpha(0.60))
                .bg(tokens.background.alpha(0.60))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .text_size(px(11.0))
                .child(meta_row(rd_messages.text("knownHosts.certs.detail.subject"), cert.subject.clone()))
                .child(meta_row(rd_messages.text("knownHosts.certs.detail.issuer"), issuer_display))
                .child(meta_row(rd_messages.text("knownHosts.certs.detail.validFrom"), valid_from_display))
                .child(meta_row(rd_messages.text("knownHosts.certs.detail.validTo"), valid_to_display))
                .child(meta_row("SANs", sans_display))
        });
    let id = format!("rd-tls-cert-prompt-{session_id}");
    div()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id.clone())
        .absolute()
        .inset_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .occlude()
        .p(px(16.))
        .bg(ui_tokens.background.alpha(0.8))
        .text_color(tokens.foreground)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .id("rd-cert-card")
                .w_full()
                .max_w(px(512.))
                .max_h(relative(1.))
                .overflow_y_scroll()
                .rounded(px(12.))
                .shadow(ui_tokens.dialog_shadow())
                .border_1()
                .border_color(tokens.border.alpha(0.8))
                .bg(ui_tokens.card)
                .child(body)
                .child(footer),
        )
}

// ============================================================================
// Runtime Auth Dialog (`RemoteDesktopAuthDialog.tsx`)
// ============================================================================

#[derive(IntoElement)]
pub(super) struct RemoteDesktopAuthDialog {
    pub(super) fullscreen: bool,
    pub(super) focus_auth: bool,
    pub(super) session_id: String,
    pub(super) protocol: HostProtocol,
    pub(super) host_title: String,
    pub(super) hostname: String,
    pub(super) port: u16,
    pub(super) initial_username: String,
    pub(super) initial_domain: String,
    pub(super) show_vnc_username: bool,
    pub(super) error_message: Option<String>,
    pub(super) focus_handle: FocusHandle,
    pub(super) tokens: UiTokens,
    pub(super) on_toggle_vnc_username: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    pub(super) on_cancel: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    pub(super) on_submit: Rc<dyn Fn(String, String, String, &mut Window, &mut App) + 'static>,
}

impl RenderOnce for RemoteDesktopAuthDialog {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let rd_messages = netcatty_ui::i18n::Messages::current(cx);
        let input_owner = window.window_handle().window_id();
        let user_key = format!("rd.auth.{}.username", self.session_id);
        let domain_key = format!("rd.auth.{}.domain", self.session_id);
        let pass_key = format!("rd.auth.{}.password", self.session_id);
        let is_rdp = self.protocol == HostProtocol::Rdp;
        let proto = self.protocol;

        let first = !UiInputRegistry::contains(input_owner, &pass_key, cx);
        let user_entity = UiInputRegistry::ensure(
            &user_key,
            &self.initial_username,
            if is_rdp {
                "Administrator"
            } else {
                rd_messages.text("hostDetails.username.placeholder")
            },
            window,
            cx,
        );
        let domain_entity =
            UiInputRegistry::ensure(&domain_key, &self.initial_domain, "CORP", window, cx);
        let pass_entity = UiInputRegistry::ensure_masked(&pass_key, "", "", window, cx);
        let has_auth_error = self.error_message.is_some();

        if first {
            if is_rdp {
                UiInputRegistry::on_input_change(&user_key, window, cx, |_, cx| {
                    cx.refresh_windows()
                });
            }
            if self.focus_auth {
                UiInputRegistry::focus(
                    if is_rdp && self.initial_username.is_empty() {
                        &user_key
                    } else {
                        &pass_key
                    },
                    window,
                    cx,
                );
            }
        }
        let t = self.tokens;
        let accent: Hsla = rgb(if is_rdp { BLUE_500 } else { TEAL_500 }).into();
        let protocol = if is_rdp { "RDP" } else { "VNC" };
        let endpoint_hint = format!("{} ({}:{})", self.host_title, self.hostname, self.port);
        let header = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(20.))
            .py(px(16.))
            .border_b_1()
            .border_color(t.border)
            .child(
                div()
                    .relative()
                    .size(px(40.))
                    .flex_shrink_0()
                    .rounded(px(12.))
                    .bg(accent.alpha(0.14))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(render_protocol_icon(proto, 20., accent))
                    .child(
                        div()
                            .absolute()
                            .right(px(-4.))
                            .bottom(px(-4.))
                            .size(px(16.))
                            .rounded_full()
                            .border_1()
                            .border_color(t.card)
                            .bg(t.primary)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(IconName::KeyRound)
                                    .size(px(9.))
                                    .text_color(t.primary_foreground),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if is_rdp {
                                "RDP Credentials"
                            } else {
                                "VNC Password"
                            })
                            .child(
                                div()
                                    .rounded_full()
                                    .bg(accent.alpha(0.13))
                                    .text_color(accent)
                                    .px(px(6.))
                                    .text_size(px(10.))
                                    .line_height(px(16.))
                                    .child(protocol),
                            ),
                    )
                    .child(
                        div()
                            .id("rd-auth-endpoint")
                            .role(Role::Label)
                            .aria_label(endpoint_hint.clone())
                            .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(endpoint_hint.clone()).build(w, cx))
                            .truncate()
                            .font_family(MONO_FONT_FAMILY)
                            .text_size(px(11.))
                            .line_height(px(16.))
                            .text_color(t.muted_foreground)
                            .child(format!(
                                "{} · {}:{}",
                                self.host_title, self.hostname, self.port
                            ))
                            .test_support(),
                    ),
            );
        let field = |icon,
                     label: &'static str,
                     selector: &'static str,
                     input: &Entity<gpui_kit::component::input::InputState>| {
            let target = input.clone();
            div().flex().flex_col().gap(px(6.)).child(
                div()
                    .id(selector)
                    .debug_selector(move || selector.to_string())
                    .cursor_text()
                    .on_click(move |_, window, cx| {
                        target.update(cx, |editor, cx| editor.focus(window, cx));
                    })
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .line_height(px(20.))
                    .child(Icon::new(icon).size(px(12.)).text_color(t.muted_foreground))
                    .child(label),
            )
        };
        let submit_disabled =
            is_auth_submit_disabled(proto, &UiInputRegistry::value(input_owner, &user_key, cx));
        let cancel = self.on_cancel;
        let submit = move |window: &mut Window, cx: &mut App| {
            let username = if is_rdp || self.show_vnc_username {
                UiInputRegistry::value(input_owner, &user_key, cx)
            } else {
                String::new()
            };
            if is_auth_submit_disabled(proto, &username) {
                return;
            }
            let domain = if is_rdp {
                UiInputRegistry::value(input_owner, &domain_key, cx)
            } else {
                String::new()
            };
            let password = UiInputRegistry::value(input_owner, &pass_key, cx);
            (self.on_submit)(username, password, domain, window, cx);
        };
        let on_cancel_btn = cancel.clone();
        let on_submit = submit.clone();
        let on_toggle_vnc = self.on_toggle_vnc_username;
        let toggle_key = on_toggle_vnc.clone();
        let vnc_label = "Username (for macOS Screen Sharing / VeNCrypt)";
        let (cancel_focus, connect_focus) = window
            .use_keyed_state(
                SharedString::from(format!("rd-auth-buttons-{}", self.session_id)),
                cx,
                |_, cx| (cx.focus_handle().tab_stop(true), cx.focus_handle().tab_stop(true)),
            )
            .read(cx)
            .clone();
        let footer = div()
            .px(px(20.))
            .py(px(12.))
            .border_t_1()
            .border_color(t.border)
            .flex()
            .justify_end()
            .items_center()
            .gap(px(8.))
            .child(
                NcButton::new("rd-auth-cancel", &self.tokens)
                    .accessibility_label(rd_messages.text("common.cancel"))
                    .track_focus(&cancel_focus)
                    .variant(NcButtonVariant::Ghost)
                    .size(NcButtonSize::Sm)
                    .label(rd_messages.text("common.cancel"))
                    .on_click(move |_, window, cx| on_cancel_btn(window, cx)),
            )
            .child(
                NcButton::new("rd-auth-submit", &self.tokens)
                    .accessibility_label(rd_messages.text("common.connect"))
                    .when(!submit_disabled, |button| button.track_focus(&connect_focus))
                    .variant(NcButtonVariant::Default)
                    .size(NcButtonSize::Sm)
                    .icon(IconName::KeyRound)
                    .label(rd_messages.text("common.connect"))
                    .disabled(submit_disabled)
                    .on_click(move |_, window, cx| on_submit(window, cx)),
            );
        let body = div()
            .flex()
            .flex_col()
            .px(px(20.))
            .py(px(16.))
            .gap(px(12.))
            // Destructive error alert banner (`RemoteDesktopAuthDialog.tsx:127-136`)
            .when_some(self.error_message, |dlg, err| {
                dlg.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .px(px(12.0))
                        .py(px(10.0))
                        .rounded(px(RADIUS_XL))
                        .border_1()
                        .border_color(self.tokens.destructive.alpha(0.25))
                        .bg(self.tokens.destructive.alpha(0.08))
                        .text_size(px(12.0))
                        .text_color(self.tokens.destructive)
                        .child(
                            div()
                                .size(px(20.0))
                                .flex_shrink_0()
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(t.destructive.alpha(0.15))
                                .child(Icon::new(IconName::Unplug).size(px(11.0))),
                        )
                        .child(div().min_w_0().line_height(px(16.)).whitespace_normal().child(err)),
                )
            })
            .when(is_rdp, |dlg| {
                dlg.child(
                    field(
                        IconName::User,
                        rd_messages.text("hostDetails.username.placeholder"),
                        "rd-auth-username-label",
                        &user_entity,
                    )
                    .child(NcInput::new(&user_entity, &t).aria_label(rd_messages.text("hostDetails.username.placeholder"))),
                )
                .child(
                    field(
                        IconName::Building2,
                        rd_messages.text("hostDetails.rdp.domain"),
                        "rd-auth-domain-label",
                        &domain_entity,
                    )
                    .child(NcInput::new(&domain_entity, &t).aria_label(rd_messages.text("hostDetails.rdp.domain"))),
                )
            })
            // VNC: collapsible optional Username toggle (`showVncUsername`)
            .when(!is_rdp, |dlg| {
                dlg.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id("rd-auth-vnc-user-toggle")
                                .debug_selector(|| "rd-auth-vnc-user-toggle".into())
                                .role(Role::Button)
                                .aria_label(vnc_label)
                                .aria_expanded(self.show_vnc_username)
                                .focusable()
                                .tab_index(0)
                                .cursor_pointer()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(4.0))
                                .text_size(px(12.0))
                                .text_color(self.tokens.muted_foreground)
                                .hover(move |style| style.text_color(t.foreground))
                                .focus_visible(move |style| style.bg(t.secondary).text_color(t.foreground))
                                .on_key_down(move |event: &KeyDownEvent, w, cx| {
                                    if matches!(event.keystroke.key.as_str(), "enter" | "return" | "space") {
                                        // Enter on the disclosure must never submit credentials.
                                        cx.stop_propagation();
                                        toggle_key(w, cx);
                                    }
                                })
                                .on_click(move |_, w, cx| on_toggle_vnc(w, cx))
                                .child(
                                    Icon::new(if self.show_vnc_username {
                                        IconName::ChevronDown
                                    } else {
                                        IconName::ChevronRight
                                    })
                                    .size(px(13.0)),
                                )
                                .child(Icon::new(IconName::User).size(px(12.0)))
                                .child(vnc_label),
                        )
                        .when(self.show_vnc_username, |el| {
                            el.child(
                                div()
                                    .debug_selector(|| "rd-auth-vnc-username".into())
                                    .child(NcInput::new(&user_entity, &self.tokens)
                                        .aria_label(rd_messages.text("hostDetails.username.placeholder"))),
                            )
                        }),
                )
            })
            .child(
                field(
                    IconName::Lock,
                    rd_messages.text("hostDetails.password.placeholder"),
                    "rd-auth-password-label",
                    &pass_entity,
                )
                .debug_selector(|| "rd-auth-password-field".into())
                .child(NcInput::new(&pass_entity, &t)
                    .aria_label(rd_messages.text("hostDetails.password.placeholder"))
                    .mask_toggle(true)
                    .error(has_auth_error)),
            )
            // Session-only privacy hint (`RemoteDesktopAuthDialog.tsx:219-228`)
            .child(
                div()
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(RADIUS_MD))
                    .bg(self.tokens.secondary.alpha(0.45))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .text_size(px(11.0))
                    .text_color(self.tokens.muted_foreground)
                    .child(
                        Icon::new(IconName::Lock)
                            .size(px(11.0))
                            .text_color(rgb(EMERALD_500)),
                    )
                    .line_height(px(16.5))
                    .child(div().min_w_0().flex_1().whitespace_normal().child(
                        "Credentials are used only for this session and are not saved to disk.",
                    )),
            );
        let id = format!("rd-auth-dialog-{}", self.session_id);
        div()
            .id(SharedString::from(id.clone()))
            .debug_selector(move || id.clone())
            .role(Role::Dialog)
            .aria_label("Authentication Required")
            .absolute()
            .inset_0()
            .top(px(if self.fullscreen {
                0.
            } else {
                TERMINAL_TOPBAR_HEIGHT
            }))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .occlude()
            .bg(t.background.alpha(0.8))
            .text_color(t.foreground)
            .p(px(16.))
            .track_focus(&self.focus_handle)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_key_down(move |ev: &KeyDownEvent, window, cx| {
                match ev.keystroke.key.as_str() {
                    "escape" => cancel(window, cx),
                    "enter" | "return" | "space" if cancel_focus.is_focused(window) => cancel(window, cx),
                    "space" if connect_focus.is_focused(window) && !submit_disabled => submit(window, cx),
                    "enter" | "return" => submit(window, cx),
                    _ => return,
                }
                cx.stop_propagation();
            })
            .child(
                div()
                    .id("rd-auth-card")
                    .w_full()
                    .max_w(px(384.))
                    .max_h(relative(1.))
                    .overflow_y_scroll()
                    .rounded(px(12.))
                    .shadow(t.dialog_shadow())
                    .border_1()
                    .border_color(t.border.alpha(0.8))
                    .bg(t.card)
                    .child(header)
                    .child(body)
                    .child(footer),
            )
    }
}

// ============================================================================
// Connecting & Disconnected Overlays (`RemoteDesktopPane.tsx:2005-2283`)
// ============================================================================
