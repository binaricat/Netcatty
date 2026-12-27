use netcatty_domain::collation::compare;
use super::*;
mod reorder;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};

const SSH_RENDER_LIMIT: usize = 100;

fn ssh_host_matches(h: &KnownHostItem, query: &str) -> bool {
    query.is_empty()
        || h.hostname.to_lowercase().contains(query)
        || h.key_type.to_lowercase().contains(query)
}

fn rd_cert_matches(c: &RdCertItem, query: &str) -> bool {
    query.is_empty()
        || c.hostname.to_lowercase().contains(query)
        || c.details.issuer.to_lowercase().contains(query)
        || c.details.protocol.to_lowercase().contains(query)
        || c.port.to_string().contains(query)
        || c.subject.to_lowercase().contains(query)
        || c.sha256.to_lowercase().contains(query)
}

struct SshRowSnapshot {
    id: String,
    hostname: String,
    converted: bool,
}

struct CertRowSnapshot {
    id: String,
    hostname: String,
    port: u16,
    subject: String,
    sha256: String,
    details: CertificateDetails,
    copied: bool,
    is_expired: bool,
}

fn known_hosts_scrollbar(
    id: &'static str,
    handle: &UniformListScrollHandle,
    muted: Hsla,
) -> impl IntoElement {
    Scrollbar::vertical(handle)
        .id(id)
        .mode(ScrollbarMode::Always)
        .styles(move |styles| {
            styles
                .track(|s| s.bg(Hsla::transparent_black()))
                .thumb(move |s| {
                    s.bg(muted.alpha(0.32))
                        .width(px(4.0))
                        .inset(px(3.0))
                        .radius(px(2.0))
                })
        })
}

/// Format `host:port`, wrapping IPv6 literals in brackets (`RemoteDesktopCertList.tsx:134`).
pub fn format_host_port(host: &str, port: u16) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

pub fn truncate_fingerprint(fp: &str, max_len: usize) -> String {
    if fp.len() <= max_len {
        return fp.to_string();
    }
    let head = ((max_len.saturating_sub(1)) / 2).max(8);
    let tail = (max_len.saturating_sub(1).saturating_sub(head)).max(6);
    if head + tail >= fp.len() {
        fp.to_string()
    } else {
        format!("{}\u{2026}{}", &fp[..head], &fp[fp.len() - tail..])
    }
}

pub fn render_known_hosts_view<V: 'static>(input_owner: gpui_kit::WindowId,
    tokens: &NetcattyTokens,
    state: &KnownHostsState,
    viewport_width: f32,
    on_action: impl Fn(&mut V, KnownHostsAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let ui = to_ui_tokens(tokens);
    let fg = ui.foreground;
    let muted = ui.muted_foreground;
    let list_hover_bg = ui.secondary.alpha(0.60);
    // Electron `KnownHostsManager.tsx:762`: `grid-cols-2 sm:grid-cols-3 xl:grid-cols-4`.
    let grid_cols: u16 = if viewport_width >= 1280.0 {
        4
    } else if viewport_width >= 640.0 {
        3
    } else {
        2
    };

    let search_key = format!("{KH_SEARCH_PREFIX}{}", state.search_rev);
    let live_query = live_input_value(input_owner, &search_key, &state.search_query, cx);
    let query = live_query.trim().to_lowercase();

    let ssh_query = if query.is_empty() { String::new() } else { live_query.to_lowercase() };
    let mut ssh = reorder::visible(&state.ssh_hosts, &ssh_query);
    let ssh_count = ssh.len();
    let (filtered_ssh, filtered_certs, ssh_count, certs_count) =
        if state.active_tab == KnownHostsTab::SshKeys {
            match state.sort_mode {
                KnownHostsSortMode::Manual => netcatty_domain::host_tree::order::sort_hosts_by_saved_order(
                    &mut ssh, |h| h.order, |h| ("", &h.id),
                ),
                KnownHostsSortMode::Newest => ssh.sort_by_key(|h| std::cmp::Reverse(h.discovered_at)),
                KnownHostsSortMode::Oldest => ssh.sort_by_key(|h| h.discovered_at),
                KnownHostsSortMode::Az => {
                    ssh.sort_by(|a, b| compare(&a.hostname, &b.hostname));
                }
                KnownHostsSortMode::Za => {
                    ssh.sort_by(|a, b| compare(&b.hostname, &a.hostname));
                }
            }
            let ssh_count = ssh.len();
            ssh.truncate(SSH_RENDER_LIMIT);
            let certs_count = state.rd_certs.len();
            (ssh, Vec::new(), ssh_count, certs_count)
        } else {
            let mut certs: Vec<&RdCertItem> = if query.is_empty() {
                state.rd_certs.iter().collect()
            } else {
                state
                    .rd_certs
                    .iter()
                    .filter(|c| rd_cert_matches(c, &query))
                    .collect()
            };
            match state.sort_mode {
                KnownHostsSortMode::Manual | KnownHostsSortMode::Newest => certs.sort_by(|a,b| {
                    b.details.trusted.cmp(&a.details.trusted).then_with(||compare(&a.hostname,&b.hostname))
                }),
                KnownHostsSortMode::Oldest => certs.sort_by_key(|c| c.details.trusted),
                KnownHostsSortMode::Az => certs.sort_by(|a,b| compare(&a.hostname,&b.hostname).then(a.port.cmp(&b.port))),
                KnownHostsSortMode::Za => certs.sort_by(|a,b| compare(&b.hostname,&a.hostname).then(b.port.cmp(&a.port))),
            }
            let certs_count = state.rd_certs.len();
            (Vec::new(), certs, ssh_count, certs_count)
        };

    div()
        .id("vault-known-hosts-view")
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        // Official VaultPageHeader (`KnownHostsManager.tsx:626-763`)
        .child(toolbar::render_known_hosts_header(
            &ui,
            state,
            search_key,
            ssh_count,
            certs_count,
            on_action.clone(),
            cx,
        ))
        // Optional notice banner
        .when_some(state.notice.as_ref(), |el, msg| {
            el.child(
                div()
                    .mx(px(16.0))
                    .mt(px(10.0))
                    .px(px(12.0))
                    .py(px(8.0))
                    .rounded(px(RADIUS_MD))
                    .bg(ui.primary.alpha(0.10))
                    .border_1()
                    .border_color(ui.primary.alpha(0.28))
                    .text_size(px(12.0))
                    .text_color(fg)
                    .child(msg.clone()),
            )
        })
        // Scrollable Content
        .child(
            div()
                .id("kh-scroll")
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .child(if state.active_tab == KnownHostsTab::SshKeys {
                    if filtered_ssh.is_empty() {
                        let messages = netcatty_ui::i18n::Messages::current(cx);
                        let scan_label = messages.text("knownHosts.action.scanSystem");
                        let browse_label = messages.text("knownHosts.action.browseFile");
                        let weak_empty_scan = cx.entity().downgrade();
                        let cb_empty_scan = on_action.clone();
                        let weak_empty_imp = cx.entity().downgrade();
                        let cb_empty_imp = on_action.clone();
                        let actions = div()
                            .mt(px(20.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                NcButton::new("kh-empty-scan-btn", &ui)
                                    .variant(NcButtonVariant::Secondary)
                                    .size(NcButtonSize::Default)
                                    .icon(IconName::RefreshCw)
                                    .loading(state.is_scanning)
                                    .disabled(state.is_scanning)
                                    .accessibility_label(scan_label)
                                    .label(scan_label)
                                    .on_click(move |_, window, cx| {
                                        if let Some(view) = weak_empty_scan.upgrade() {
                                            let cb = cb_empty_scan.clone();
                                            view.update(cx, |v, cx| {
                                                cb(
                                                    v,
                                                    KnownHostsAction::ImportOpenSshKnownHosts,
                                                    window,
                                                    cx,
                                                );
                                            });
                                        }
                                    }),
                            )
                            .child(
                                NcButton::new("kh-empty-import-btn", &ui)
                                    .variant(NcButtonVariant::Outline)
                                    .size(NcButtonSize::Default)
                                    .icon(IconName::FolderOpen)
                                    .accessibility_label(browse_label)
                                    .label(browse_label)
                                    .on_click(move |_, window, cx| {
                                        if let Some(view) = weak_empty_imp.upgrade() {
                                            let cb = cb_empty_imp.clone();
                                            view.update(cx, |v, cx| {
                                                cb(
                                                    v,
                                                    KnownHostsAction::ImportFile,
                                                    window,
                                                    cx,
                                                );
                                            });
                                        }
                                    }),
                            )
                            .into_any_element();
                        div()
                            .size_full()
                            .p(px(16.0))
                            .child(render_empty_state(
                                &ui,
                                IconName::Shield,
                                messages.text("knownHosts.empty.title"),
                                messages.text("knownHosts.empty.desc"),
                                Some(actions),
                            ))
                            .into_any_element()
                    } else {
                        let is_grid = !state.list_mode;
                        let cols = if is_grid { grid_cols as usize } else { 1 };
                        let items: Rc<Vec<SshRowSnapshot>> = Rc::new(
                            filtered_ssh
                                .into_iter()
                                .map(|kh| SshRowSnapshot {
                                    id: kh.id.clone(),
                                    hostname: kh.hostname.clone(),
                                    converted: state.is_converted(kh),
                                })
                                .collect(),
                        );
                        let data_rows = items.len().div_ceil(cols);
                        let footer = (ssh_count > items.len()).then(|| {
                            netcatty_ui::i18n::Messages::current(cx).format(
                                "knownHosts.results.showingLimited",
                                &[("shown", &items.len().to_string()), ("total", &ssh_count.to_string())],
                            )
                        });
                        let row_count = data_rows + usize::from(footer.is_some());
                        let scroll = state.ssh_scroll.clone();
                        let weak_entity = cx.entity().downgrade();
                        let action_cb = on_action.clone();
                        let list_id = if is_grid {
                            "kh-ssh-grid-list"
                        } else {
                            "kh-ssh-row-list"
                        };
                        let can_reorder = query.is_empty();
                        let ssh_messages = netcatty_ui::i18n::Messages::current(cx);
                        let conv_label = ssh_messages.text("action.convertToHost");
                        let del_label = ssh_messages.text("action.remove");
                        let render_ssh_item = move |kh: &SshRowSnapshot| -> AnyElement {
                            let id_conv = kh.id.clone();
                            let id_del = kh.id.clone();
                            let id_dbg = kh.id.clone();
                            let converted = kh.converted;
                            let cb_conv = action_cb.clone();
                            let cb_del = action_cb.clone();
                            let weak_conv = weak_entity.clone();
                            let weak_del = weak_entity.clone();
                            let display_host = kh.hostname.clone();
                            let row_group = SharedString::from(format!("kh-row-grp-{}", kh.id));

                            // Official `KnownHostsManager.tsx:157-308`: 44x44 Server well,
                            // single-line hostname only (`text-sm font-semibold truncate`), and
                            // hover-reveal `ArrowRight` (hidden once converted) + `Trash` ghost actions.
                            let row_body = div()
                                .w_full()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(12.0))
                                .child(NcVaultEntityIcon::new(
                                    IconName::Server,
                                    NcEntityIconTone::Primary,
                                    &ui,
                                ))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .text_size(px(14.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(fg)
                                        .child(display_host),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(4.0))
                                        .flex_shrink_0()
                                        .opacity(0.0)
                                        .group_hover(row_group.clone(), |s| s.opacity(1.0))
                                        .when(!converted, |actions| {
                                            actions.child(
                                                div()
                                                    .id(SharedString::from(format!("kh-conv-tip-{}", kh.id)))
                                                    .tooltip(move |w, cx| {
                                                        netcatty_ui::controls::nc_tooltip_builder(conv_label, ui)(w, cx)
                                                    })
                                                    .child(
                                                        NcButton::new(
                                                            SharedString::from(format!("kh-conv-{}", kh.id)),
                                                            &ui,
                                                        )
                                                        .variant(NcButtonVariant::Ghost)
                                                        .size(NcButtonSize::IconSm)
                                                        .icon(IconName::ArrowRight)
                                                        .accessibility_label(conv_label)
                                                        .on_click(move |_, window, cx| {
                                                            if let Some(view) = weak_conv.upgrade() {
                                                                let cb = cb_conv.clone();
                                                                let id = id_conv.clone();
                                                                view.update(cx, |v, cx| {
                                                                    cb(
                                                                        v,
                                                                        KnownHostsAction::ConvertToHost(id),
                                                                        window,
                                                                        cx,
                                                                    );
                                                                });
                                                            }
                                                        }),
                                                    ),
                                            )
                                        })
                                        .child(
                                            div()
                                                .id(SharedString::from(format!("kh-del-tip-{}", kh.id)))
                                                .tooltip(move |w, cx| {
                                                    netcatty_ui::controls::nc_tooltip_builder(del_label, ui)(w, cx)
                                                })
                                                .child(
                                                    NcButton::new(
                                                        SharedString::from(format!("kh-del-{}", kh.id)),
                                                        &ui,
                                                    )
                                                    .variant(NcButtonVariant::Ghost)
                                                    .size(NcButtonSize::IconSm)
                                                    .icon(IconName::Trash)
                                                    .text_colors(ui.destructive, ui.destructive)
                                                    .accessibility_label(del_label)
                                                    .on_click(move |_, window, cx| {
                                                        if let Some(view) = weak_del.upgrade() {
                                                            let cb = cb_del.clone();
                                                            let id = id_del.clone();
                                                            view.update(cx, |v, cx| {
                                                                cb(
                                                                    v,
                                                                    KnownHostsAction::RequestDeleteSshHost(id),
                                                                    window,
                                                                    cx,
                                                                );
                                                            });
                                                        }
                                                    }),
                                                ),
                                        ),
                                );

                            let row = if is_grid {
                                div()
                                    .id(SharedString::from(format!("kh-item-{}", kh.id)))
                                    .group(row_group)
                                    .debug_selector(move || format!("kh-item-{id_dbg}"))
                                    .h(px(VAULT_GRID_CARD_HEIGHT))
                                    .when(converted, |el| el.opacity(0.60))
                                    .child(
                                        NcSoftCard::vault_item(&ui)
                                            .grid_hover_lift(format!("kh-item-lift-{}", kh.id))
                                            .p(12.0)
                                            .gap(0.0)
                                            .child(row_body),
                                    )
                            } else {
                                div()
                                    .id(SharedString::from(format!("kh-item-{}", kh.id)))
                                    .group(row_group)
                                    .debug_selector(move || format!("kh-item-{id_dbg}"))
                                    .w_full()
                                    .h(px(VAULT_LIST_ROW_HEIGHT))
                                    .px(px(12.0))
                                    .py(px(8.0))
                                    .rounded(px(VAULT_LIST_ROW_RADIUS))
                                    .flex()
                                    .items_center()
                                    .when(converted, |el| el.opacity(0.60))
                                    .hover(move |s| s.bg(list_hover_bg))
                                    .child(row_body)
                            };
                            row.when(can_reorder, |row| {
                                reorder::attach(row, kh, is_grid, ui, &weak_entity, &action_cb)
                            }).into_any_element()
                        };

                        div()
                            .relative()
                            .size_full()
                            .child(
                                uniform_list(list_id, row_count, move |range, _, _| {
                                    range
                                        .map(|row_ix| {
                                            if row_ix == data_rows {
                                                let height = if is_grid {
                                                    VAULT_GRID_CARD_HEIGHT + 12.
                                                } else {
                                                    VAULT_LIST_ROW_HEIGHT + 4.
                                                };
                                                return div()
                                                    .debug_selector(|| "kh-limited".into())
                                                    .w_full()
                                                    .h(px(height))
                                                    .pt(px(16.))
                                                    .text_center()
                                                    .text_size(px(14.))
                                                    .text_color(muted)
                                                    .child(footer.clone().unwrap_or_default())
                                                    .into_any_element();
                                            }
                                            if is_grid {
                                                let start = row_ix * cols;
                                                let end = (start + cols).min(items.len());
                                                div()
                                                    .w_full()
                                                    .pb(px(12.0))
                                                    .grid()
                                                    .grid_cols(grid_cols)
                                                    .gap(px(12.0))
                                                    .children(
                                                        items[start..end]
                                                            .iter()
                                                            .map(&render_ssh_item),
                                                    )
                                                    .into_any_element()
                                            } else {
                                                div()
                                                    .w_full()
                                                    .pb(px(4.0))
                                                    .child(render_ssh_item(&items[row_ix]))
                                                    .into_any_element()
                                            }
                                        })
                                        .collect::<Vec<_>>()
                                })
                                .track_scroll(&scroll)
                                .size_full()
                                .px(px(16.0))
                                .pt(px(16.0))
                                .pb(px(if is_grid { 4.0 } else { 12.0 })),
                            )
                            .child(known_hosts_scrollbar("kh-ssh-scrollbar", &scroll, muted))
                            .into_any_element()
                    }
                } else if filtered_certs.is_empty() {
                    let messages = netcatty_ui::i18n::Messages::current(cx);
                    let searching = !state.search_query.trim().is_empty() && !state.rd_certs.is_empty();
                    div()
                        .size_full()
                        .p(px(16.0))
                        .child(render_empty_state(
                            &ui,
                            IconName::ShieldCheck,
                            messages.text(if searching {
                                "knownHosts.certs.empty.searchTitle"
                            } else {
                                "knownHosts.certs.empty.title"
                            }),
                            messages.text(if searching {
                                "knownHosts.certs.empty.searchDesc"
                            } else {
                                "knownHosts.certs.empty.desc"
                            }),
                            None,
                        ))
                        .into_any_element()
                } else {
                    let is_grid = !state.list_mode;
                    // Certificate cards are wider than SSH items at every breakpoint.
                    let grid_cols = grid_cols - 1;
                    let m = netcatty_ui::i18n::Messages::current(cx);
                    let cols = if is_grid { grid_cols as usize } else { 1 };
                    let now_ms = chrono::Utc::now().timestamp_millis();
                    let items: Rc<Vec<CertRowSnapshot>> = Rc::new(
                        filtered_certs
                            .into_iter()
                            .map(|cert| CertRowSnapshot {
                                id: cert.id.clone(),
                                hostname: cert.hostname.clone(),
                                port: cert.port,
                                subject: cert.subject.clone(),
                                sha256: cert.sha256.clone(),
                                details: cert.details.clone(),
                                copied: state.copied_cert.as_ref().is_some_and(|(id,_)|id == &cert.id),
                                is_expired: cert.details.expiry.is_some_and(|ts| ts < now_ms),
                            })
                            .collect(),
                    );
                    let row_count = items.len().div_ceil(cols);
                    let scroll = state.cert_scroll.clone();
                    let weak_entity = cx.entity().downgrade();
                    let action_cb = on_action.clone();
                    let list_id = if is_grid {
                        "kh-cert-grid-list"
                    } else {
                        "kh-cert-row-list"
                    };
                    let render_cert_item = move |cert: &CertRowSnapshot| -> AnyElement {
                        let id_del = cert.id.clone();
                        let inspect_id = cert.id.clone();
                        let inspect = action_cb.clone();
                        let weak_open = weak_entity.clone();
                        let open = move |window: &mut Window, cx: &mut App| {
                            if let Some(view) = weak_open.upgrade() {
                                let inspect_cb = inspect.clone();
                                let id = inspect_id.clone();
                                view.update(cx, |v, cx| {
                                    let focus = std::array::from_fn(|_| cx.focus_handle());
                                    window.focus(&focus[0], cx);
                                    inspect_cb(
                                        v,
                                        KnownHostsAction::Inspect(Some((id, focus))),
                                        window,
                                        cx,
                                    );
                                });
                            }
                        };
                        let id_dbg = cert.id.clone();
                        let cb_del = action_cb.clone();
                        let weak_del = weak_entity.clone();
                        let fp = truncate_fingerprint(
                            &cert.sha256,
                            if is_grid { 26 } else { 44 },
                        );
                        let context_id = cert.id.clone();
                        let context_view = weak_entity.clone();
                        let context_action = action_cb.clone();
                        let copy_id = cert.id.clone();
                        let copy_view = weak_entity.clone();
                        let copy_action = action_cb.clone();
                        let cert_group = SharedString::from(format!("rdc-row-grp-{}", cert.id));
                        let show_subject = !is_grid && viewport_width >= 640. && !cert.subject.trim().is_empty();
                        let subtitle = div().min_w_0().flex().gap(px(8.)).overflow_hidden()
                            .text_size(px(if is_grid {11.} else {12.})).text_color(muted)
                            .child(div().min_w_0().truncate().font_family(MONO_FONT_FAMILY).child(fp))
                            .when(show_subject, |line| line.child(
                                div().min_w_0().truncate().opacity(0.8).child(format!("· {}",cert.subject.trim()))
                            ));

                        let row_body = div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(12.0))
                            .when(is_grid, |row| row.h(px(50.)))
                            .child(inspection::protocol_icon(&cert.details,36.,18.,&ui))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(6.0))
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .text_ellipsis()
                                                    .text_size(px(14.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(fg)
                                                    .child(format_host_port(&cert.hostname, cert.port)),
                                            )
                                            .child(inspection::protocol_badge(&cert.details,&ui))
                                            .when(cert.is_expired, |row| {
                                                row.child(certificate_menu::expired(m.text("knownHosts.certs.expired"),&ui))
                                            }),
                                    )
                                    .child(subtitle),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .opacity(0.0)
                                    .flex().gap(px(4.))
                                    .group_hover(cert_group.clone(), |s| s.opacity(1.0))
                                    .child(NcButton::new(SharedString::from(format!("rdc-copy-{}",cert.id)),&ui)
                                        .variant(NcButtonVariant::Ghost).size(NcButtonSize::IconSm)
                                        .icon(if cert.copied {IconName::Check} else {IconName::Copy})
                                        .accessibility_label(m.text(if cert.copied {"knownHosts.certs.copied"} else {"knownHosts.certs.action.copyFingerprint"}))
                                        .on_click(move|_,w,cx|{
                                            cx.stop_propagation();
                                            let _=copy_view.update(cx,|v,cx|copy_action(v,KnownHostsAction::CopyCertificate(copy_id.clone()),w,cx));
                                        }))
                                    .child(
                                        NcButton::new(
                                            SharedString::from(format!("rdc-del-{}", cert.id)),
                                            &ui,
                                        )
                                        .variant(NcButtonVariant::Ghost)
                                        .size(NcButtonSize::IconSm)
                                        .icon(IconName::Trash)
                                        .accessibility_label(m.text("knownHosts.certs.action.revoke"))
                                        .on_click(move |_, window, cx| {
                                            cx.stop_propagation();
                                            if let Some(view) = weak_del.upgrade() {
                                                let cb = cb_del.clone();
                                                let id = id_del.clone();
                                                view.update(cx, |v, cx| {
                                                    cb(
                                                        v,
                                                        KnownHostsAction::RequestDeleteRdCert(id),
                                                        window,
                                                        cx,
                                                    );
                                                });
                                            }
                                        }),
                                    ),
                            );

                        let key_open=open.clone();
                        let item=div()
                            .id(SharedString::from(format!("rdc-item-{}", cert.id)))
                            .group(cert_group).cursor_pointer().role(Role::Button)
                            .focusable().tab_index(0)
                            .on_key_down(move|e,w,cx|{
                                if matches!(e.keystroke.key.as_str(),"enter"|"space") {
                                    cx.stop_propagation();
                                    w.prevent_default();
                                    key_open(w,cx);
                                }
                            })
                            .on_click(move|_,w,cx|open(w,cx))
                            .on_mouse_down(MouseButton::Right,move|e,w,cx|{
                                cx.stop_propagation();
                                let _=context_view.update(cx,|v,cx|context_action(v,
                                    KnownHostsAction::CertificateMenu(Some((context_id.clone(),e.position))),w,cx));
                            })
                            .debug_selector(move || format!("rdc-item-{id_dbg}"));
                        if is_grid {
                            item
                                .h(px(76.0)).rounded(px(RADIUS_XL)).shadow(ui.soft_card_shadow())
                                .child(
                                    NcSoftCard::vault_item(&ui)
                                        .grid_hover_lift(format!("rdc-item-lift-{}", cert.id))
                                        .p(12.0)
                                        .gap(0.0)
                                        .child(row_body),
                                )
                                .into_any_element()
                        } else {
                            item
                                .w_full()
                                .h(px(VAULT_LIST_ROW_HEIGHT))
                                .px(px(12.0))
                                .py(px(8.0))
                                .rounded(px(VAULT_LIST_ROW_RADIUS))
                                .flex()
                                .items_center()
                                .hover(move |s| s.bg(list_hover_bg))
                                .child(row_body)
                                .into_any_element()
                        }
                    };

                    div()
                        .relative()
                        .size_full()
                        .child(
                            uniform_list(list_id, row_count, move |range, _, _| {
                                range
                                    .map(|row_ix| {
                                        if is_grid {
                                            let start = row_ix * cols;
                                            let end = (start + cols).min(items.len());
                                            div()
                                                .w_full()
                                                .pb(px(12.0))
                                                .grid()
                                                .grid_cols(grid_cols)
                                                .gap(px(12.0))
                                                .children(
                                                    items[start..end]
                                                        .iter()
                                                        .map(&render_cert_item),
                                                )
                                                .into_any_element()
                                        } else {
                                            div()
                                                .w_full()
                                                .child(render_cert_item(&items[row_ix]))
                                                .into_any_element()
                                        }
                                    })
                                    .collect::<Vec<_>>()
                            })
                            .track_scroll(&scroll)
                            .size_full()
                            .px(px(16.0))
                            .pt(px(16.0))
                            .pb(px(if is_grid { 4.0 } else { 12.0 })),
                        )
                        .child(known_hosts_scrollbar("kh-cert-scrollbar", &scroll, muted))
                        .into_any_element()
                }),
        )
        .when_some(state.cert_menu.as_ref(), |root,(id,point)| {
            root.child(certificate_menu::menu(id,*point,&ui,on_action.clone(),cx))
        })
        .when_some(state.inspecting.as_ref().and_then(|(id, focus)| {
            state.rd_certs.iter().find(|c| &c.id == id).map(|c| (c, focus))
        }), |root, (cert, focus)| {
            root.child(inspection::dialog(cert, state.copied_cert.as_ref().is_some_and(|(id,_)| *id == cert.id), focus, &ui, on_action.clone(), cx))
        })
        .when_some(
            state.pending_delete.as_ref().and_then(|pending| {
                use crate::chrome::vault::aside::VaultDeleteConfirmDialogProps;
                let messages = netcatty_ui::i18n::Messages::current(cx);
                match pending {
                    PendingKnownHostDelete::SshHost(id) => {
                        let kh = state.ssh_hosts.iter().find(|h| h.id == *id)?;
                        Some((
                            VaultDeleteConfirmDialogProps {
                                title: messages.format("vault.deleteConfirm.title", &[("name", &kh.hostname)]),
                                description: messages.text("vault.deleteConfirm.desc").into(),
                                confirm_label: messages.text("action.delete").into(),
                                disabled: false,
                            },
                            KnownHostsAction::DeleteSshHost(id.clone()),
                        ))
                    }
                    PendingKnownHostDelete::RdCert(id) => {
                        let cert = state.rd_certs.iter().find(|c| c.id == *id)?;
                        let endpoint = format_host_port(&cert.hostname, cert.port);
                        Some((
                            VaultDeleteConfirmDialogProps {
                                title: messages.format(
                                    "knownHosts.certs.revokeConfirm.title",
                                    &[("endpoint", &endpoint)],
                                ),
                                description: messages.text("knownHosts.certs.revokeConfirm.desc").into(),
                                confirm_label: messages.text("knownHosts.certs.action.revoke").into(),
                                disabled: false,
                            },
                            KnownHostsAction::DeleteRdCert(id.clone()),
                        ))
                    }
                    PendingKnownHostDelete::ClearAllRdCerts => {
                        if state.rd_certs.is_empty() {
                            return None;
                        }
                        let count = state.rd_certs.len().to_string();
                        Some((
                            VaultDeleteConfirmDialogProps {
                                title: messages.text("knownHosts.certs.clearAllConfirm.title").into(),
                                description: messages.format(
                                    "knownHosts.certs.clearAllConfirm.desc",
                                    &[("count", &count)],
                                ),
                                confirm_label: messages.text("knownHosts.certs.clearAll").into(),
                                disabled: false,
                            },
                            KnownHostsAction::ClearAllRdCerts,
                        ))
                    }
                }
            }),
            |root, (props, confirm_action)| {
                use crate::chrome::vault::aside::render_generic_vault_delete_confirm_dialog;
                let confirm_cb = on_action.clone();
                let cancel_cb = on_action.clone();
                root.child(render_generic_vault_delete_confirm_dialog(
                    tokens,
                    &props,
                    None,
                    move |v, w, cx| confirm_cb(v, confirm_action.clone(), w, cx),
                    move |v, w, cx| cancel_cb(v, KnownHostsAction::CancelDelete, w, cx),
                    cx,
                ))
            },
        )
}

pub(super) fn render_empty_state(
    ui: &UiTokens,
    icon: IconName,
    title: &'static str,
    subtitle: &'static str,
    actions: Option<AnyElement>,
) -> impl IntoElement {
    div()
        .py(px(64.0))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .text_color(ui.muted_foreground)
        .child(
            div()
                .w(px(64.0))
                .h(px(64.0))
                .mb(px(16.0))
                .rounded(px(16.0))
                .bg(ui.secondary.alpha(0.80))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(icon)
                        .size(px(32.0))
                        .text_color(ui.muted_foreground.alpha(0.60)),
                ),
        )
        .child(
            div()
                .mb(px(8.0))
                .text_size(px(17.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(ui.foreground)
                .child(title),
        )
        .child(
            div()
                .max_w(px(360.0))
                .text_center()
                .text_size(px(13.0))
                .text_color(ui.muted_foreground)
                .child(subtitle),
        )
        .when_some(actions, |el, row| el.child(row))
}


#[cfg(test)]
#[::core::prelude::v1::test]
fn remote_certificate_matches_all_electron_search_fields() {
    let mut details = CertificateDetails::default();
    details.protocol = "RDP".into();
    details.issuer = "CN=Équipe".into();
    let cert = RdCertItem {
        id: "rdp:lab.test:3389".into(), hostname: "LAB.test".into(), port: 3389,
        subject: "CN=Machine".into(), sha256: "AA:BB:CC".into(), expires: String::new(), details,
    };
    for q in ["", "lab", "rdp", "338", "cn=machine", "équipe", "bb:cc"] {
        assert!(rd_cert_matches(&cert, q), "{q}");
    }
    assert!(!rd_cert_matches(&cert, "vnc"));
}
