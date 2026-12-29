use super::*;
use crate::theme::NetcattyTokens;
use gpui_kit::base::A11yDisabledExt as _;
use netcatty_transport::types::PortForwardStatus;

struct Row {
    tab: String,
    id: String,
    label: String,
    status: &'static str,
}

impl Panel {
    fn session_row(
        &self,
        row: Row,
        active: bool,
        grouped: bool,
        t: &NetcattyTokens,
        m: Messages,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = t.muted_foreground;
        let hover = t.muted;
        let color: Hsla = rgb(match row.status {
            "connected" => 0x10b981,
            "connecting" => 0xf59e0b,
            _ => 0xf43f5e,
        })
        .into();
        let status = m.text(match row.status {
            "connected" => "tray.status.connected",
            "connecting" => "tray.status.connecting",
            _ => "tray.status.disconnected",
        });
        let group = SharedString::from(format!("tray-row-{}", row.id));
        let label = row.label.clone();
        let choose = self
            .button(
                format!("tray-session-{}", row.id),
                label.clone(),
                Action::Jump(row.tab.clone(), row.id.clone()),
                cx,
            )
            .min_w_0()
            .flex_1()
            .flex()
            .items_center()
            .px(px(8.))
            .py(px(if grouped { 4. } else { 6. }))
            .gap(px(8.))
            .child(div().size(px(8.)).flex_shrink_0().rounded_full().bg(color))
            .child(div().min_w_0().flex_1().truncate().child(label.clone()))
            .child(div().text_size(px(12.)).text_color(muted).child(status))
            .tooltip(move |w, cx| {
                gpui_kit::component::tooltip::Tooltip::new(label.clone()).build(w, cx)
            });
        let close = self
            .button(
                format!("tray-end-{}", row.id),
                m.text("tray.closeSession").into(),
                Action::End(row.tab, row.id),
                cx,
            )
            .size(px(24.))
            .mr(px(if grouped { 4. } else { 6. }))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.))
            .text_color(muted)
            .hover({
                let destructive = t.destructive;
                move |d| d.bg(destructive.opacity(0.1)).text_color(destructive)
            })
            .opacity(0.)
            .group_hover(group.clone(), |s| s.opacity(1.))
            .focus_visible(|s| s.opacity(1.))
            .child(Icon::new(IconName::X).size(px(12.)));
        div()
            .group(group)
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .rounded(px(6.))
            .when(active, |d| d.bg(hover.opacity(0.6)))
            .hover(move |d| d.bg(hover))
            .when(row.status != "connected", |d| d.text_color(muted))
            .child(choose)
            .child(close)
            .into_any_element()
    }

    fn verification(
        &self,
        modal: &SftpModalState,
        t: &NetcattyTokens,
        m: Messages,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let SftpModalState::HostKeyVerification {
            request,
            hostname,
            port,
            key_type,
            fingerprint,
            disputed,
            previous_fingerprint,
            ..
        } = modal
        else {
            return None;
        };
        let changed = *disputed || previous_fingerprint.is_some();
        let title = m.text(if *disputed {
            "terminal.hostKey.disputedTitle"
        } else if changed {
            "terminal.hostKey.changedTitle"
        } else {
            "terminal.hostKey.unknownTitle"
        });
        let title_color = if changed { t.destructive } else { t.foreground };
        let fingerprint_line = |prefix: String, value: String, changed: bool| {
            div()
                .mt(px(6.))
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(4.))
                .text_size(px(10.))
                .line_height(px(16.))
                .text_color(t.muted_foreground)
                .child(
                    div()
                        .when(changed, |d| {
                            d.text_color(t.destructive).font_weight(FontWeight::MEDIUM)
                        })
                        .child(prefix),
                )
                .child(
                    div()
                        .min_w_0()
                        .font_family(netcatty_ui::prelude::MONO_FONT_FAMILY)
                        .text_size(px(11.))
                        .text_color(t.foreground.opacity(0.9))
                        .child(value),
                )
        };
        let action =
            |id: &str, key: &'static str, accept: bool, save: bool, cx: &mut Context<Self>| {
                let label = m.text(key);
                self.button(
                    id.into(),
                    label.into(),
                    Action::VerifyHost {
                        request: *request,
                        accept,
                        save,
                    },
                    cx,
                )
                .min_w_0()
                .h(px(24.))
                .px(px(6.))
                .text_size(px(10.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .justify_center()
                .when(!accept, |d| {
                    d.hover({
                        let bg = t.muted;
                        move |s| s.bg(bg)
                    })
                })
                .when(accept && !save, |d| d.border_1().border_color(t.border))
                .when(save, |d| {
                    d.flex_1().bg(t.primary).text_color(t.primary_foreground)
                })
                .child(div().min_w_0().truncate().child(label))
            };
        Some(
            div()
                .id("tray-verify-host")
                .debug_selector(|| "tray-verify-host".into())
                .flex_shrink_0()
                .px(px(12.))
                .py(px(8.))
                .bg(if changed {
                    t.destructive.opacity(0.08)
                } else {
                    t.muted.opacity(0.45)
                })
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(title_color)
                        .child(title),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.))
                        .text_color(t.muted_foreground)
                        .child(format!("{hostname}:{port}")),
                )
                .child(fingerprint_line(
                    m.format(
                        "terminal.hostKey.fingerprintLabel",
                        &[("keyType", key_type)],
                    ),
                    fingerprint.clone(),
                    false,
                ))
                .when_some(previous_fingerprint.clone(), |d, value| {
                    d.child(fingerprint_line(
                        m.text("terminal.hostKey.savedFingerprintLabel").into(),
                        value,
                        true,
                    ))
                })
                .child(
                    div()
                        .mt(px(8.))
                        .flex()
                        .gap(px(4.))
                        .child(action(
                            "tray-verify-close",
                            "common.close",
                            false,
                            false,
                            cx,
                        ))
                        .child(action(
                            "tray-verify-once",
                            "common.continue",
                            true,
                            false,
                            cx,
                        ))
                        .child(action(
                            "tray-verify-save",
                            if changed {
                                "terminal.hostKey.updateAndContinue"
                            } else {
                                "terminal.hostKey.addAndContinue"
                            },
                            true,
                            true,
                            cx,
                        )),
                )
                .into_any_element(),
        )
    }

    fn icon_button(
        &self,
        id: &str,
        label: &str,
        icon: IconName,
        action: Action,
        t: &NetcattyTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let hover = t.muted;
        let label = label.to_owned();
        self.button(id.into(), label.clone(), action, cx)
            .p(px(4.))
            .rounded(px(6.))
            .text_color(t.muted_foreground)
            .hover(move |d| d.bg(hover))
            .tooltip(move |w, cx| {
                gpui_kit::component::tooltip::Tooltip::new(label.clone()).build(w, cx)
            })
            .child(Icon::new(icon).size(px(14.)))
    }
}

impl Render for Panel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(locked) = self.lock.as_mut().and_then(|lock| lock.render_if_locked(w, cx)) {
            return locked;
        }
        let mut body = div()
            .id("tray-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(8.))
            .flex()
            .flex_col()
            .gap(px(12.));
        let Some(owner) = self.owner.as_ref().and_then(WeakEntity::upgrade) else {
            // Keep Open / Close / Quit available without starting a hidden session.
            let tokens = cx.global::<Tray>().appearance.read(cx).tokens();
            return self.frame(&tokens, body, true, None, None, cx);
        };
        let m = Messages::current(cx);
        let shell = owner.read(cx);
        if shell.app_locked {
            return div().size_full().into_any_element();
        }
        let tokens = shell.appearance.read(cx).tokens();
        let t = &tokens;
        let mut groups = Vec::new();
        let mut current = None;
        for tab in &shell.tabs {
            let mut rows = Vec::new();
            if let Some(ws) = shell.workspace_controller.get_workspace(&tab.id) {
                let ws = ws.read(cx);
                for id in ws.root.collect_session_ids() {
                    if let Some(session) = shell.workspace_controller.sessions.get_session(&id) {
                        let session = session.read(cx);
                        let status = match session.status {
                            netcatty_terminal::SessionStatus::Connected => "connected",
                            netcatty_terminal::SessionStatus::Connecting
                            | netcatty_terminal::SessionStatus::Reconnecting => "connecting",
                            _ => "disconnected",
                        };
                        rows.push(Row {
                            tab: tab.id.clone(),
                            id,
                            label: session.label.clone(),
                            status,
                        });
                    }
                }
            } else if tab.kind.remote_desktop_protocol().is_some() {
                let status = match tab.status {
                    SessionStatus::Connected => "connected",
                    SessionStatus::Connecting => "connecting",
                    _ => "disconnected",
                };
                rows.push(Row {
                    tab: tab.id.clone(),
                    id: tab.id.clone(),
                    label: tab.title.clone(),
                    status,
                });
            }
            if rows.len() == 1 && tab.id == shell.active_tab_id {
                current = Some((tab.id.clone(), rows[0].id.clone(), rows[0].label.clone()));
            }
            let is_group = rows.len() > 1;
            rows.retain(|row| row.status != "disconnected");
            if !rows.is_empty() {
                groups.push((tab.id.clone(), tab.title.clone(), is_group, rows));
            }
        }
        groups.sort_by_key(|(_, _, is_group, _)| !is_group);
        let active_tab = shell.active_tab_id.clone();
        let forwards = &shell.vault_subpages.port_forwarding;
        let rules = forwards
            .rules
            .iter()
            .map(|r| {
                let status = forwards
                    .live
                    .get(&r.id)
                    .map(|s| s.status)
                    .unwrap_or(if r.active {
                        PortForwardStatus::Active
                    } else {
                        PortForwardStatus::Inactive
                    });
                let text = if !r.label.is_empty() {
                    r.label.clone()
                } else if let Some(remote) = &r.remote_target {
                    format!("{} → {}", r.local_port, remote)
                } else {
                    format!("SOCKS:{}", r.local_port)
                };
                (r.id.clone(), text, status)
            })
            .collect::<Vec<_>>();
        let challenge = shell.port_auth.visible_modal().cloned();
        let verification = challenge.as_ref().and_then(|modal| self.verification(modal, t, m, cx));
        let auth = owner.update(cx, |shell, cx| {
            let state = shell.port_auth.state()?;
            state
                .visible_modal()
                .filter(|v| !matches!(v, SftpModalState::HostKeyVerification { .. }))
                .map(|modal| {
                    crate::chrome::sftp::modals::render_sftp_modal(
                        t,
                        state,
                        modal,
                        |s: &mut NetcattyShell, action, _, cx| {
                            if !s.app_locked {
                                s.port_auth.apply(action);
                                cx.notify();
                            }
                        },
                        cx,
                    )
                    .into_any_element()
                })
        });
        let muted = t.muted_foreground;
        let hover = t.muted;
        let heading = |title: String| {
            div()
                .px(px(8.))
                .py(px(4.))
                .text_size(px(12.))
                .text_color(muted)
                .child(title)
        };
        let empty = groups.is_empty() && rules.is_empty();
        if !groups.is_empty() {
            let mut section = div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(heading(m.text("tray.sessions").into()));
            for (tab, title, grouped, rows) in groups {
                let active = tab == active_tab;
                if grouped {
                    let collapsed = self.collapsed.contains(&tab);
                    section = section.child(
                        self.button(
                            format!("tray-group-{tab}"),
                            title.clone(),
                            Action::Group(tab.clone()),
                            cx,
                        )
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .px(px(8.))
                        .py(px(6.))
                        .rounded(px(6.))
                        .aria_expanded(!collapsed)
                        .when(active, |d| d.bg(hover))
                        .hover(move |d| d.bg(hover))
                        .child(
                            Icon::new(if collapsed {
                                IconName::ChevronRight
                            } else {
                                IconName::ChevronDown
                            })
                            .size(px(14.)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .font_weight(FontWeight::MEDIUM)
                                .truncate()
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(muted)
                                .child(rows.len().to_string()),
                        ),
                    );
                    if collapsed {
                        continue;
                    }
                }
                let mut list = div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .when(grouped, |d| d.ml(px(16.)));
                for row in rows {
                    list = list.child(self.session_row(row, active && !grouped, grouped, t, m, cx));
                }
                section = section.child(list);
            }
            body = body.child(section);
        }
        if let Some((tab, sid, label)) = current {
            body = body.child(
                div().child(heading("Current".into())).child(
                    self.button(
                        "tray-current".into(),
                        label.clone(),
                        Action::Jump(tab, sid),
                        cx,
                    )
                    .w_full()
                    .h(px(32.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .child(label),
                ),
            );
        }
        if !rules.is_empty() {
            let mut section = div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(heading(m.text("tray.portForwarding").into()));
            for (id, label, status) in rules {
                let (key, color, disabled) = match status {
                    PortForwardStatus::Active => ("tray.status.active", 0x10b981, false),
                    PortForwardStatus::Connecting | PortForwardStatus::Reconnecting => {
                        ("tray.status.connecting", 0xf59e0b, true)
                    }
                    PortForwardStatus::Error => ("tray.status.error", 0xf43f5e, false),
                    PortForwardStatus::Inactive => ("tray.status.inactive", 0x71717a, false),
                };
                let row = self
                    .button(
                        format!("tray-forward-{id}"),
                        label.clone(),
                        Action::Forward(id, status != PortForwardStatus::Active),
                        cx,
                    )
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(6.))
                    .when(disabled, |d| d.opacity(0.6))
                    .when(!disabled, |d| d.hover(move |s| s.bg(hover)))
                    .child(div().size(px(8.)).rounded_full().bg(rgb(color)))
                    .child(div().min_w_0().flex_1().truncate().child(label))
                    .child(
                        div()
                            .text_color(muted)
                            .text_size(px(12.))
                            .child(m.text(key)),
                    );
                section = section.child(if disabled {
                    row.a11y_disabled(true).into_any_element()
                } else {
                    row.into_any_element()
                });
            }
            body = body.child(section);
        }
        self.frame(t, body, empty, verification, auth, cx)
    }
}

impl Panel {
    fn frame(
        &self, t: &NetcattyTokens, mut body: Stateful<Div>, empty: bool,
        verification: Option<AnyElement>, auth: Option<AnyElement>, cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = t.muted_foreground;
        let m = Messages::current(cx);
        if empty {
            body = body.child(
                div()
                    .id("tray-empty")
                    .debug_selector(|| "tray-empty".into())
                    .py(px(32.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(div().text_size(px(24.)).mb(px(8.)).child("😴"))
                    .child(m.text("tray.empty.title"))
                    .child(
                        div()
                            .mt(px(4.))
                            .text_size(px(12.))
                            .text_color(muted.opacity(0.6))
                            .child(m.text("tray.empty.subtitle")),
                    ),
            );
        }
        div()
            .id("tray-panel-root")
            .debug_selector(|| "tray-panel-root".into())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|p, e: &KeyDownEvent, w, cx| {
                if e.keystroke.key == "escape" {
                    p.act(Action::Close, w, cx);
                    cx.stop_propagation();
                }
            }))
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(10.))
            .border_1()
            .border_color(t.border.opacity(0.6))
            .bg(t.background.opacity(0.95))
            .text_color(t.foreground)
            .text_size(px(14.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(8.))
                    .border_b_1()
                    .border_color(t.border.opacity(0.6))
                    .child(crate::chrome::app_logo(20., 3.75, t.primary))
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::MEDIUM)
                            .child("Netcatty"),
                    )
                    .child(self.icon_button(
                        "tray-open-main",
                        m.text("tray.openMainWindow"),
                        IconName::Maximize,
                        Action::Main,
                        t,
                        cx,
                    ))
                    .child(self.icon_button(
                        "tray-close",
                        m.text("common.close"),
                        IconName::X,
                        Action::Close,
                        t,
                        cx,
                    )),
            )
            .children(verification)
            .child(body)
            .child(
                div()
                    .px(px(12.))
                    .py(px(8.))
                    .border_t_1()
                    .border_color(t.border.opacity(0.6))
                    .child(
                        self.button(
                            "tray-quit".into(),
                            m.text("tray.quit").into(),
                            Action::Quit,
                            cx,
                        )
                        .w_full()
                        .px(px(8.))
                        .py(px(6.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .rounded(px(6.))
                        .text_color(muted)
                        .hover({
                            let color = t.destructive;
                            move |s| s.bg(color.opacity(0.1)).text_color(color)
                        })
                        .child(Icon::new(IconName::Power).size(px(14.)))
                        .child(m.text("tray.quit")),
                    ),
            )
            .children(auth)
            .into_any_element()
    }
}
