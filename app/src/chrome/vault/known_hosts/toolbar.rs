use super::*;

pub(super) fn render_known_hosts_header<V: 'static>(
    ui: &UiTokens,
    state: &KnownHostsState,
    search_key: String,
    ssh_count: usize,
    certs_count: usize,
    on_action: impl Fn(&mut V, KnownHostsAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let ui = *ui;
    let fg = ui.foreground;
    let muted = ui.muted_foreground;

    let search_on_change =
        view_text_callback(cx, on_action.clone(), KnownHostsAction::SetSearchQuery);

    let weak_mode = cx.entity().downgrade();
    let on_mode = on_action.clone();
    let weak_sort = cx.entity().downgrade();
    let on_sort = on_action.clone();
    let weak_scan = cx.entity().downgrade();
    let on_scan = on_action.clone();
    let weak_imp = cx.entity().downgrade();
    let on_imp = on_action.clone();
    let weak_clear_certs = cx.entity().downgrade();
    let on_clear_certs = on_action.clone();

    let messages = netcatty_ui::i18n::Messages::current(cx);
    let ssh_tab_label = messages.text("knownHosts.tabs.ssh");
    let rdp_tab_label = messages.text("knownHosts.tabs.remoteDesktopCerts");
    let search_placeholder = messages.text("knownHosts.search.placeholder");
    let tabs = div()
        .flex()
        .items_center()
        .h(px(40.))
        .p(px(4.))
        .gap(px(2.))
        .rounded(px(6.))
        .bg(ui.secondary.alpha(0.7))
        .flex_shrink_0()
        .children(
            [
                (
                    KnownHostsTab::SshKeys,
                    "kh-tab-switcher-ssh",
                    ssh_tab_label,
                    ssh_count,
                ),
                (
                    KnownHostsTab::RemoteDesktopCerts,
                    "kh-tab-switcher-rdp",
                    rdp_tab_label,
                    certs_count,
                ),
            ]
            .into_iter()
            .map(|(tab, id, label, count)| {
                let active = state.active_tab == tab;
                let cb = on_action.clone();
                let key_cb = on_action.clone();
                div()
                    .id(id)
                    .debug_selector(move || id.into())
                    .role(Role::Tab)
                    .aria_selected(active)
                    .focusable()
                    .tab_index(0)
                    .on_key_down(cx.listener(move |v, e: &KeyDownEvent, w, cx| {
                        if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                            w.prevent_default();
                            cx.stop_propagation();
                            key_cb(v, KnownHostsAction::SelectTab(tab), w, cx);
                        }
                    }))
                    .aria_label(label)
                    .h(px(32.))
                    .px(px(10.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .whitespace_nowrap()
                    .text_color(muted)
                    .hover(move |s| s.text_color(fg))
                    .when(active, |el| el.bg(ui.background).shadow_sm().text_color(fg))
                    .on_click(cx.listener(move |v, _, w, cx| {
                        cb(v, KnownHostsAction::SelectTab(tab), w, cx)
                    }))
                    .child(label)
                    .child(
                        div()
                            .rounded_full()
                            .px(px(6.))
                            .bg(ui.secondary)
                            .text_color(muted)
                            .font_features(tabular_numbers())
                            .text_size(px(10.))
                            .child(count.to_string()),
                    )
            }),
        );
    netcatty_ui::vault::vault_toolbar(ui.border)
        .id("kh-page-header")
        // Left/middle: Real NcInput search + segmented tabs
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .id("kh-search-box")
                        .flex_1()
                        .min_w(px(160.0))
                        .max_w(px(320.0))
                        .child(
                            VaultLiveInput::new(
                                search_key,
                                state.search_query.clone(),
                                search_placeholder,
                                &ui,
                            )
                            .size(NcInputSize::VaultSearch)
                            .cleanable(true)
                            .on_change(search_on_change),
                        ),
                )
                .child(tabs),
        )
        // View Mode + Sort icon buttons (`KnownHostsManager.tsx:677-715`)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .flex_shrink_0()
                .child(crate::chrome::vault::aside::choice::view_mode_menu(
                    "kh-mode-toggle",
                    state.list_mode,
                    &ui,
                    move |w, cx| {
                        if let Some(view) = weak_mode.upgrade() {
                            view.update(cx, |v, cx| {
                                on_mode(v, KnownHostsAction::ToggleListMode, w, cx)
                            });
                        }
                    },
                ))
                .child(sort_menu(state.sort_mode, ui, move |mode, w, cx| {
                    if let Some(view) = weak_sort.upgrade() {
                        view.update(cx, |v, cx| {
                            on_sort(v, KnownHostsAction::SetSortMode(mode), w, cx)
                        });
                    }
                }))
                .child(div().w(px(1.)).h(px(20.)).bg(ui.border)),
        )
        // Tab-specific right buttons (`vaultHeaderSecondaryButtonClass`)
        .child(if state.active_tab == KnownHostsTab::SshKeys {
            let scan_label = messages.text("knownHosts.action.scanSystem");
            let import_label = messages.text("knownHosts.action.importFile");
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .flex_shrink_0()
                .child(
                    NcButton::new("kh-scan-btn", &ui)
                        .variant(NcButtonVariant::VaultHeader)
                        .size(NcButtonSize::Default)
                        .icon(IconName::RefreshCw)
                        .loading(state.is_scanning)
                        .disabled(state.is_scanning)
                        .accessibility_label(scan_label)
                        .label(scan_label)
                        .on_click(move |_, window, cx| {
                            if let Some(view) = weak_scan.upgrade() {
                                let cb = on_scan.clone();
                                view.update(cx, |v, cx| {
                                    cb(v, KnownHostsAction::ImportOpenSshKnownHosts, window, cx);
                                });
                            }
                        }),
                )
                .child(
                    NcButton::new("kh-import-btn", &ui)
                        .variant(NcButtonVariant::VaultHeader)
                        .size(NcButtonSize::Default)
                        .icon(IconName::Import)
                        .accessibility_label(import_label)
                        .label(import_label)
                        .on_click(move |_, window, cx| {
                            if let Some(view) = weak_imp.upgrade() {
                                let cb = on_imp.clone();
                                view.update(cx, |v, cx| {
                                    cb(v, KnownHostsAction::ImportFile, window, cx);
                                });
                            }
                        }),
                )
                .into_any_element()
        } else {
            use gpui_kit::base::A11yDisabledExt as _;
            let has_certs = !state.rd_certs.is_empty();
            let dest = ui.destructive;
            let clear_all_label = messages.text("knownHosts.certs.clearAll");
            div()
                .id("kh-clear-certs-btn")
                .debug_selector(|| "kh-clear-certs-btn".into())
                .role(Role::Button)
                .aria_label(clear_all_label)
                .h(px(40.0))
                .px(px(12.0))
                .rounded(px(RADIUS_MD))
                .bg(netcatty_ui::vault::toolbar_fill(ui.foreground, false))
                .text_color(dest)
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .when(has_certs, |el| {
                    el.focusable()
                        .tab_index(0)
                        .cursor_pointer()
                        .hover(move |s| s.bg(dest.alpha(0.10)))
                        .on_click(move |_, window, cx| {
                            if let Some(view) = weak_clear_certs.upgrade() {
                                let cb = on_clear_certs.clone();
                                view.update(cx, |v, cx| {
                                    cb(v, KnownHostsAction::RequestClearAllRdCerts, window, cx);
                                });
                            }
                        })
                })
                .when(!has_certs, |el| el.opacity(0.5))
                .child(Icon::new(IconName::Trash).size(px(14.0)))
                .child(clear_all_label)
                .a11y_disabled(!has_certs)
                .into_any_element()
        })
}

fn sort_menu(
    current: KnownHostsSortMode,
    ui: UiTokens,
    pick: impl Fn(KnownHostsSortMode, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    use KnownHostsSortMode::*;
    use gpui_kit::base::{Popover, PopoverState};
    let id = "kh-sort-toggle";
    let pick = Rc::new(pick);
    Popover::new(id)
        .anchor(Anchor::TopRight)
        .trigger_with(move |_, _, _| {
            div()
                .id(SharedString::from(format!("{id}-trigger")))
                .debug_selector(move || id.into())
                .role(Role::Button)
                .size(px(40.))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(2.))
                .rounded(px(6.))
                .cursor_pointer()
                .text_color(ui.muted_foreground)
                .hover(move |s| s.bg(ui.secondary).text_color(ui.foreground))
                .child(Icon::new(current.icon()).size(px(16.)))
                .child(Icon::new(IconName::ChevronDown).size(px(10.)))
                .into_any_element()
        })
        .content(move |_, _, cx| {
            let owner = cx.weak_entity();
            let m = crate::chrome::i18n::Messages::current(cx);
            div()
                .w(px(176.))
                .p(px(4.))
                .rounded(px(6.))
                .bg(ui.popover)
                .border_1()
                .border_color(ui.border)
                .shadow(ui.popover_shadow())
                .flex()
                .flex_col()
                .gap(px(2.))
                .children(
                    [
                        (Manual, "manual", "sort.manual"),
                        (Az, "az", "sort.az"),
                        (Za, "za", "sort.za"),
                        (Newest, "newest", "sort.newest"),
                        (Oldest, "oldest", "sort.oldest"),
                    ]
                    .into_iter()
                    .map(|(value, key, label)| {
                        let owner = owner.clone();
                        let pick = pick.clone();
                        let selector = format!("{id}-{key}");
                        div()
                            .id(SharedString::from(selector.clone()))
                            .debug_selector(move || selector)
                            .role(Role::Button)
                            .aria_label(m.text(label))
                            .h(px(36.))
                            .w_full()
                            .px(px(10.))
                            .gap(px(8.))
                            .flex()
                            .items_center()
                            .rounded(px(5.))
                            .cursor_pointer()
                            .text_size(px(14.))
                            .text_color(ui.popover_foreground)
                            .when(value == current, |el| el.bg(ui.secondary))
                            .hover(move |s| s.bg(ui.secondary))
                            .on_click(move |_, w, cx| {
                                let _ =
                                    owner.update(cx, |p: &mut PopoverState, cx| p.dismiss(w, cx));
                                if current != value {
                                    pick(value, w, cx);
                                }
                            })
                            .child(Icon::new(value.icon()).size(px(14.)))
                            .child(m.text(label))
                    }),
                )
        })
}
