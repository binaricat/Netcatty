use super::view_cards::{
    IdentSnapshot, KeyCardPalette, KeySnapshot, render_identity_item, render_key_or_cert_item,
};
use super::*;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use std::hash::{Hash, Hasher};
use std::rc::Rc;

enum KeychainVisualRow {
    SearchNoResults,
    SectionHeader {
        title: &'static str,
        count: usize,
        top_gap: bool,
    },
    KeysEmpty,
    KeyGridRow {
        start: usize,
        end: usize,
        is_last: bool,
    },
    IdentGridRow {
        start: usize,
        end: usize,
        is_last: bool,
    },
}

impl KeychainVisualRow {
    fn kind_tag(&self) -> u8 {
        match self {
            Self::SearchNoResults => 1,
            Self::SectionHeader { top_gap: false, .. } => 2,
            Self::SectionHeader { top_gap: true, .. } => 3,
            Self::KeysEmpty => 4,
            Self::KeyGridRow { is_last: false, .. } => 5,
            Self::KeyGridRow { is_last: true, .. } => 6,
            Self::IdentGridRow { is_last: false, .. } => 7,
            Self::IdentGridRow { is_last: true, .. } => 8,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_keychain_scroll_body<V: 'static>(
    _tokens: &NetcattyTokens,
    ui: &UiTokens,
    state: &KeychainState,
    fg: Hsla,
    muted: Hsla,
    list_hover_bg: Hsla,
    grid_cols: u16,
    live_query: &str,
    filtered_keys: Vec<(usize, &SshKeyEntry)>,
    filtered_identities: Vec<(usize, &IdentityEntry)>,
    total_key_items: usize,
    _total_store_items: usize,
    show_search_no_results: bool,
    show_keys_section: bool,
    show_identities_section: bool,
    key_well_bg: Hsla,
    key_well_fg: Hsla,
    cert_well_bg: Hsla,
    cert_well_fg: Hsla,
    ident_well_bg: Hsla,
    ident_well_fg: Hsla,
    on_action: impl Fn(&mut V, KeychainAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let is_grid = !state.list_mode;
    let cols = if is_grid {
        (grid_cols.max(1)) as usize
    } else {
        1
    };

    let mut key_items: Vec<KeySnapshot> = Vec::with_capacity(
        if show_keys_section {
            filtered_keys.len()
        } else {
            0
        },
    );
    if show_keys_section {
        for (idx, k) in filtered_keys {
            let is_selected = matches!(
                state.aside,
                Some(KeychainAside::ViewPublic(i))
                    | Some(KeychainAside::ExportToHost(i))
                    if i == idx
            );
            key_items.push(KeySnapshot {
                idx,
                id: k.id.clone(),
                label: k.label.clone(),
                key_type: k.key_type.clone(),
                has_cert: state.key_certificates.contains_key(&k.id),
                is_selected,
            });
        }
    }

    key_items.sort_by_key(|item| {
        state.key_ranks.get(&item.id).copied().unwrap_or(usize::MAX)
    });
    let messages = crate::chrome::i18n::Messages::current(cx);
    let ident_items: Vec<IdentSnapshot> = if show_identities_section {
        filtered_identities
            .into_iter()
            .map(|(idx, ident)| IdentSnapshot {
                idx,
                id: ident.id.clone(),
                label: if ident.label.is_empty() { "Add a label...".into() } else { ident.label.clone() },
                auth_kind: messages.text(match (
                    state.identity_passwords.get(&ident.id).is_some_and(|p| !p.is_empty()),
                    if state.identity_linked_key_ids.get(&ident.id).is_some_and(|id| !id.is_empty()) {
                        if ident.auth_kind == "Certificate" { "Certificate" } else { "SSH Key" }
                    } else { "Password" },
                ) {
                    (true, "Certificate") => "keychain.identity.summary.passwordAndCertificate",
                    (true, "SSH Key") => "keychain.identity.summary.passwordAndKey",
                    (true, _) => "keychain.identity.summary.password",
                    (false, "Certificate") => "keychain.identity.summary.certificate",
                    (false, "SSH Key") => "keychain.identity.summary.key",
                    _ => "keychain.identity.summary.none",
                }).to_owned(),
                is_selected: matches!(
                    state.aside,
                    Some(KeychainAside::Identity(Some(i))) if i == idx
                ),
            })
            .collect()
    } else {
        Vec::new()
    };

    let mut rows: Vec<KeychainVisualRow> = Vec::new();
    if show_keys_section {
        rows.push(KeychainVisualRow::SectionHeader {
            title: messages.text("keychain.section.keys"),
            count: total_key_items,
            top_gap: false,
        });
        if show_search_no_results {
            rows.push(KeychainVisualRow::SearchNoResults);
        } else if total_key_items == 0 {
            rows.push(KeychainVisualRow::KeysEmpty);
        } else {
            let row_count = key_items.len().div_ceil(cols);
            for row_ix in 0..row_count {
                let start = row_ix * cols;
                let end = (start + cols).min(key_items.len());
                rows.push(KeychainVisualRow::KeyGridRow {
                    start,
                    end,
                    is_last: row_ix + 1 == row_count,
                });
            }
        }
    }
    if show_identities_section {
        rows.push(KeychainVisualRow::SectionHeader {
            title: messages.text("keychain.section.identities"),
            count: ident_items.len(),
            top_gap: show_keys_section,
        });
        if show_search_no_results {
            rows.push(KeychainVisualRow::SearchNoResults);
        }
        let row_count = ident_items.len().div_ceil(cols);
        for row_ix in 0..row_count {
            let start = row_ix * cols;
            let end = (start + cols).min(ident_items.len());
            rows.push(KeychainVisualRow::IdentGridRow {
                start,
                end,
                is_last: row_ix + 1 == row_count,
            });
        }
    }

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for row in &rows {
        row.kind_tag().hash(&mut hasher);
    }
    let layout_sig = (rows.len(), grid_cols, is_grid, hasher.finish());
    let est_row_h = if is_grid {
        VAULT_GRID_CARD_HEIGHT + 12.0
    } else {
        VAULT_LIST_ROW_HEIGHT
    };
    if state.body_scroll.item_count() != rows.len()
        || state.body_list_layout.get() != layout_sig
    {
        state
            .body_scroll
            .reset_with_uniform_height(rows.len(), px(est_row_h));
        state.body_list_layout.set(layout_sig);
    }

    let palette = KeyCardPalette {
        rtl: messages.is_rtl(),
        can_reorder: trim_key_field(live_query).is_empty(),
        export_open: matches!(state.aside, Some(KeychainAside::ExportToHost(_))),
        ui: *ui,
        fg,
        muted,
        list_hover_bg,
        key_well_bg,
        key_well_fg,
        cert_well_bg,
        cert_well_fg,
        ident_well_bg,
        ident_well_fg,
    };
    let rows = Rc::new(rows);
    let key_items = Rc::new(key_items);
    let ident_items = Rc::new(ident_items);
    let weak = cx.entity().downgrade();
    let list_state = state.body_scroll.clone();
    let thumb_inset = if state.aside.is_some() { 7. } else { 3. };

    div()
        .id("keychain-body-scroll")
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_hidden()
        .child(
            gpui_kit::list(list_state.clone(), move |ix, _, _| match &rows[ix] {
                KeychainVisualRow::SearchNoResults => div()
                    .debug_selector(|| "keychain-no-results".into())
                    .w_full().h(px(160.)).flex().items_center().justify_center()
                    .text_size(px(14.)).text_color(palette.muted)
                    .child(messages.text("common.noResultsFound")).into_any_element(),
                KeychainVisualRow::SectionHeader {
                    title,
                    count,
                    top_gap,
                } => div()
                    .w_full()
                    .when(*top_gap, |el| el.pt(px(24.0)))
                    .pb(px(12.0))
                    .flex()
                    .flex_row()
                    .when(messages.is_rtl(), |row| row.flex_row_reverse())
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(16.0)).line_height(px(24.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(palette.muted)
                            .child(*title),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(palette.muted)
                            .child(messages.format("keychain.count.items", &[("count", &count.to_string())])),
                    )
                    .into_any_element(),
                KeychainVisualRow::KeysEmpty => {
                    let action = |id: &'static str, label: &'static str, icon, variant, aside| {
                        let weak = weak.clone();
                        let callback = on_action.clone();
                        let label = messages.text(label);
                        NcButton::new(id, &palette.ui)
                            .variant(variant)
                            .size(NcButtonSize::Default)
                            .font_size(px(14.))
                            .icon(icon)
                            .icon_size(px(14.))
                            .gap_px(px(8.))
                            .label(label)
                            .accessibility_label(label)
                            .on_click(move |_, window, cx| {
                                UiInputRegistry::remove_prefix(
                                    window.window_handle().window_id(),
                                    KEYCHAIN_FORM_PREFIX,
                                    cx,
                                );
                                if let Some(view) = weak.upgrade() {
                                    view.update(cx, |v, cx| {
                                        callback(v, KeychainAction::OpenAside(aside), window, cx)
                                    });
                                }
                            })
                    };
                    div()
                        .debug_selector(|| "keychain-empty".into())
                        .w_full()
                        .h(px(256.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .size(px(64.))
                                .rounded(px(16.))
                                .bg(palette.ui.secondary.alpha(0.8))
                                .flex()
                                .items_center()
                                .justify_center()
                                .mb(px(16.))
                                .child(Icon::new(IconName::Shield).size(px(32.)).text_color(palette.muted.opacity(0.6))),
                        )
                        .child(
                            div()
                                .text_size(px(18.))
                                .line_height(px(28.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(palette.fg)
                                .mb(px(8.))
                                .child(messages.text("keychain.empty.title")),
                        )
                        .child(
                            div()
                                .max_w(px(384.))
                                .text_center()
                                .text_size(px(14.))
                                .line_height(px(20.))
                                .text_color(palette.muted)
                                .mb(px(16.))
                                .child(messages.text("keychain.empty.desc")),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .when(messages.is_rtl(), |row| row.flex_row_reverse())
                                .gap(px(8.))
                                .child(action(
                                    "kc-empty-imp", "common.import", IconName::Upload,
                                    NcButtonVariant::Secondary, KeychainAside::Import,
                                ))
                                .child(action(
                                    "kc-empty-gen", "common.generate", IconName::Plus,
                                    NcButtonVariant::Default, KeychainAside::Generate,
                                )),
                        )
                        .into_any_element()
                }
                KeychainVisualRow::KeyGridRow {
                    start,
                    end,
                    is_last,
                } => {
                    let row_pb = if !*is_last && is_grid { 12.0 } else { 0.0 };
                    if is_grid {
                        netcatty_ui::vault::grid_row(
                            key_items[*start..*end].iter().map(|item| {
                                    render_key_or_cert_item(
                                        item,
                                        true,
                                        &palette,
                                        &weak,
                                        &on_action,
                                    )
                                }).collect(),
                            grid_cols as usize, messages.is_rtl(),
                        ).pb(px(row_pb)).into_any_element()
                    } else {
                        div()
                            .w_full()
                            .pb(px(row_pb))
                            .child(render_key_or_cert_item(
                                &key_items[*start],
                                false,
                                &palette,
                                &weak,
                                &on_action,
                            ))
                            .into_any_element()
                    }
                }
                KeychainVisualRow::IdentGridRow {
                    start,
                    end,
                    is_last,
                } => {
                    let row_pb = if !*is_last && is_grid { 12.0 } else { 0.0 };
                    if is_grid {
                        netcatty_ui::vault::grid_row(
                            ident_items[*start..*end].iter().map(|ident| {
                                    render_identity_item(
                                        ident,
                                        true,
                                        &palette,
                                        &weak,
                                        &on_action,
                                    )
                                }).collect(),
                            grid_cols as usize, messages.is_rtl(),
                        ).pb(px(row_pb)).into_any_element()
                    } else {
                        div()
                            .w_full()
                            .pb(px(row_pb))
                            .child(render_identity_item(
                                &ident_items[*start],
                                false,
                                &palette,
                                &weak,
                                &on_action,
                            ))
                            .into_any_element()
                    }
                }
            })
            .size_full()
            .p(px(12.0)),
        )
        .child(
            Scrollbar::vertical(&list_state)
                .id("keychain-body-scrollbar")
                .mode(ScrollbarMode::Always)
                .styles(move |styles| {
                    styles
                        .track(|s| s.bg(Hsla::transparent_black()))
                        .thumb(move |s| {
                            s.bg(muted.alpha(0.32))
                                .width(px(4.0))
                                .inset(px(thumb_inset))
                                .radius(px(2.0))
                        })
                }),
        )
        .into_any_element()
}
