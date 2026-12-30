use super::aside_details_export::key_field;
use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn populate_export<V: 'static>(
    mut panel: NcAsidePanel,
    input_owner: gpui_kit::WindowId,
    ui: &UiTokens,
    state: &KeychainState,
    host_groups: &[crate::model::HostGroup],
    ungrouped_hosts: &[crate::model::HostEntry],
    idx: usize,
    rev: u64,
    messages: crate::chrome::i18n::Messages,
    on_action: impl Fn(&mut V, KeychainAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> NcAsidePanel {
    let key_opt = state.keys.get(idx);
    let k_loc = format!("{KEYCHAIN_FORM_PREFIX}{rev}.export.loc");
    let k_file = format!("{KEYCHAIN_FORM_PREFIX}{rev}.export.file");
    let k_script = format!("{KEYCHAIN_FORM_PREFIX}{rev}.export.script");

    let live_loc = live_input_value(input_owner, &k_loc, &state.export_location, cx);
    let live_file = live_input_value(input_owner, &k_file, &state.export_filename, cx);
    let candidates = ungrouped_hosts
        .iter()
        .chain(host_groups.iter().flat_map(|group| &group.hosts))
        .filter(|host| {
            !matches!(
                host.protocol,
                crate::model::HostProtocol::Serial
                    | crate::model::HostProtocol::Local
                    | crate::model::HostProtocol::Plugin
            )
        });
    let selected_host = candidates
        .clone()
        .find(|host| Some(&host.id) == state.export_host.as_ref());
    let effective_host = selected_host.map(|host| host.id.as_str());
    let key_pub = key_opt.map(|k| k.public_key.as_str());
    let has_pub = has_exportable_public_key(key_pub);
    let export_disabled = is_keychain_export_disabled(
        effective_host,
        &live_loc,
        &live_file,
        key_pub,
        state.is_exporting,
    );

    let loc_on_change =
        view_text_callback(cx, on_action.clone(), KeychainAction::SetExportLocation);
    let file_on_change =
        view_text_callback(cx, on_action.clone(), KeychainAction::SetExportFilename);
    let script_on_change =
        view_text_callback(cx, on_action.clone(), KeychainAction::SetExportScript);

    let focus_bg = ui.secondary.alpha(0.8);
    let weak_sel_open = cx.entity().downgrade();
    let cb_sel_open = on_action.clone();
    let weak_sel_open2 = cx.entity().downgrade();
    let cb_sel_open2 = on_action.clone();
    let weak_adv = cx.entity().downgrade();
    let cb_adv = on_action.clone();
    let weak_exp = cx.entity().downgrade();
    let on_exp = on_action.clone();
    let chosen_host = effective_host.map(str::to_owned);
    let chosen_key = key_opt.map(|key| key.id.clone());

    panel = panel
        .reveal_focused_rows(rev)
        .inline_shadow(false)
        .when_some(key_opt, |p, k| {
            let signed = state.key_certificates.get(&k.id).is_some_and(|s| !s.is_empty());
            let (icon, color) = if signed {
                (IconName::BadgeCheck, ui.emerald())
            } else {
                (IconName::Key, ui.primary)
            };
            p.child(
                div()
                    .w_full()
                    .flex_none()
                    .p(px(12.0))
                    .rounded(px(RADIUS_LG))
                    .bg(ui.card)
                    .border_1()
                    .border_color(ui.border.alpha(0.80))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex_none()
                            .w(px(40.0))
                            .h(px(40.0))
                            .rounded(px(RADIUS_MD))
                            .bg(color.alpha(0.15))
                            .text_color(color)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::new(icon).size(px(16.0))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .debug_selector(|| "keychain-export-label".into())
                                    .truncate()
                                    .text_size(px(14.0))
                                    .line_height(px(20.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(ui.foreground)
                                    .child(k.label.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .line_height(px(16.))
                                    .text_color(ui.muted_foreground)
                                    .child(
                                        messages.format("auth.keyType", &[("type", &k.key_type)]),
                                    ),
                            ),
                    ),
            )
        })
        .child(
            div()
                .w_full()
                .flex_none()
                .flex()
                .flex_col()
                .gap(px(16.0))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(px(14.))
                                        .line_height(px(20.))
                                        .text_color(ui.muted_foreground)
                                        .child(messages.text("keychain.export.exportTo")),
                                )
                                .child(
                                    div()
                                        .id("keychain-export-select-host-link")
                                        .focusable()
                                        .tab_index(0)
                                        .focus_visible(move |style| style.bg(focus_bg))
                                        .role(gpui_kit::Role::Button)
                                        .aria_label(messages.text("keychain.export.selectHost"))
                                        .debug_selector(|| {
                                            "keychain-export-select-host-link".into()
                                        })
                                        .cursor_pointer()
                                        .text_size(px(14.0))
                                        .line_height(px(20.))
                                        .text_color(ui.primary)
                                        .on_click(move |_, window, cx| {
                                            if let Some(view) = weak_sel_open.upgrade() {
                                                let cb = cb_sel_open.clone();
                                                view.update(cx, |v, cx| {
                                                    cb(
                                                        v,
                                                        KeychainAction::OpenExportPicker,
                                                        window,
                                                        cx,
                                                    );
                                                });
                                            }
                                        })
                                        .child(messages.text("keychain.export.selectHost")),
                                ),
                        )
                        .child(
                            div()
                                .id("keychain-export-host-display")
                                .focusable()
                                .tab_index(0)
                                .focus_visible(move |style| style.bg(focus_bg))
                                .role(gpui_kit::Role::Button)
                                .aria_label(messages.text("keychain.export.selectHost"))
                                .w_full()
                                .h(px(40.0))
                                .px(px(10.0))
                                .rounded(px(RADIUS_MD))
                                .bg(ui.muted.alpha(0.50))
                                .border_1()
                                .border_color(ui.border.alpha(0.65))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .text_size(px(14.0))
                                .text_color(if state.export_host.is_some() {
                                    ui.foreground
                                } else {
                                    ui.muted_foreground
                                })
                                .on_click(move |_, window, cx| {
                                    if let Some(view) = weak_sel_open2.upgrade() {
                                        let cb = cb_sel_open2.clone();
                                        view.update(cx, |v, cx| {
                                            cb(v, KeychainAction::OpenExportPicker, window, cx);
                                        });
                                    }
                                })
                                .child(
                                    div().min_w_0().truncate().child(selected_host.map(|host| host.label.clone()).unwrap_or_else(
                                        || messages.text("common.selectAHostPlaceholder").into(),
                                    )),
                                ),
                        ),
                )
                .child(
                    key_field(
                        messages.text("keychain.export.location"),
                        ui.muted_foreground,
                    )
                    .child(
                        VaultLiveInput::new(k_loc, state.export_location.clone(), ".ssh", ui)
                            .size(NcInputSize::HostField)
                            .on_change(loc_on_change),
                    ),
                )
                .child(
                    key_field(
                        messages.text("keychain.export.filename"),
                        ui.muted_foreground,
                    )
                    .child(
                        VaultLiveInput::new(
                            k_file,
                            state.export_filename.clone(),
                            "authorized_keys",
                            ui,
                        )
                        .size(NcInputSize::HostField)
                        .on_change(file_on_change),
                    ),
                )
                .child(export_note(
                    messages.format(
                        "keychain.export.note",
                        &[
                            ("unix", "UNIX"),
                            ("advanced", messages.text("common.advanced")),
                        ],
                    ),
                    ui,
                )),
        )
        .child(
            div()
                .w_full()
                .flex_none()
                .flex()
                .flex_col()
                .child(
                    div()
                        .id("keychain-export-advanced-toggle")
                        .focusable()
                        .tab_index(0)
                        .focus_visible(move |style| style.bg(focus_bg))
                        .debug_selector(|| "keychain-export-advanced-toggle".into())
                        .role(gpui_kit::Role::Button)
                        .aria_label(messages.text("common.advanced"))
                        .cursor_pointer()
                        .w_full()
                        .h(px(40.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::MEDIUM)
                        .child(messages.text("common.advanced"))
                        .child(
                            Icon::new(if state.export_advanced_open {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .size(px(16.0)),
                        )
                        .on_click(move |_, window, cx| {
                            if let Some(view) = weak_adv.upgrade() {
                                let cb = cb_adv.clone();
                                view.update(cx, |v, cx| {
                                    cb(v, KeychainAction::ToggleExportAdvanced, window, cx);
                                });
                            }
                        }),
                )
                .when(state.export_advanced_open, |card| {
                    card.child(
                        super::aside_generate_import::material_tab(key_field(
                            messages.text("keychain.export.script"), ui.muted_foreground,
                        ))
                            .mt(px(8.))
                            .child(
                                VaultLiveTextarea::new(
                                    k_script,
                                    state.export_script.clone(),
                                    messages.text("keychain.export.scriptPlaceholder"),
                                    ui,
                                )
                                .resize_vertical("keychain-export-script-resize", 180.)
                                .monospace(true)
                                .on_change(script_on_change),
                            ),
                    )
                }),
        )
        .when(!has_pub, |p| {
            p.child(export_note(
                messages
                    .text("keychain.export.missingPublicKeyNote")
                    .to_owned(),
                ui,
            ))
        })
        .child(
            div().w_full().flex_none().child(
                NcButton::new("keychain-confirm-export", ui)
                    .variant(NcButtonVariant::Default)
                    .height(px(44.))
                    .full_width()
                    .disabled(export_disabled)
                    .accessibility_label(messages.text("keychain.export.exportAndAttach"))
                    .label(if state.is_exporting {
                        messages.text("keychain.export.exporting")
                    } else {
                        messages.text("keychain.export.exportAndAttach")
                    })
                    .on_click(move |_, window, cx| {
                        let (Some(host_id), Some(key_id)) =
                            (chosen_host.clone(), chosen_key.clone())
                        else {
                            return;
                        };
                        if let Some(view) = weak_exp.upgrade() {
                            let cb = on_exp.clone();
                            view.update(cx, |v, cx| {
                                cb(
                                    v,
                                    KeychainAction::ConfirmExport { key_id, host_id },
                                    window,
                                    cx,
                                );
                            });
                        }
                    }),
            ),
        );
    panel
}
