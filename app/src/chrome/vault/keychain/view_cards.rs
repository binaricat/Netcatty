use super::*;

#[derive(Clone)]
pub(super) struct KeyCardPalette {
    pub ui: UiTokens,
    pub rtl: bool,
    pub can_reorder: bool,
    pub export_open: bool,
    pub fg: Hsla,
    pub muted: Hsla,
    pub list_hover_bg: Hsla,
    pub key_well_bg: Hsla,
    pub key_well_fg: Hsla,
    pub cert_well_bg: Hsla,
    pub cert_well_fg: Hsla,
    pub ident_well_bg: Hsla,
    pub ident_well_fg: Hsla,
}

#[derive(Clone)]
pub(super) struct KeySnapshot {
    pub idx: usize,
    pub id: String,
    pub label: String,
    pub key_type: String,
    pub has_cert: bool,
    pub is_selected: bool,
}

#[derive(Clone)]
pub(super) struct IdentSnapshot {
    pub idx: usize,
    pub id: String,
    pub label: String,
    pub auth_kind: String,
    pub is_selected: bool,
}

// Chromium keeps a clipped first glyph when even an ellipsis cannot fit.
// Give each line room to shape it, then clip to the true flex column.
fn card_caption(palette: &KeyCardPalette, title: String, subtitle: String) -> Div {
    let line = |min_width| {
        div()
            .min_w(px(min_width))
            .overflow_hidden()
            .whitespace_nowrap()
            .when(!palette.rtl, |el| el.text_ellipsis())
            .when(palette.rtl, |el| el.text_right().text_ellipsis_start())
    };
    div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(
            line(28.)
                .text_size(px(14.))
                .line_height(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(palette.fg)
                .child(title),
        )
        .child(
            line(14.)
                .font_family(MONO_FONT_FAMILY)
                .text_size(px(11.))
                .line_height(px(16.5))
                .text_color(palette.muted)
                .child(subtitle),
        )
}

// KeyCard.tsx routes both the pencil and the context menu through openKeyEdit.
// Unlike Back, these actions replace a suspended draft even for the same ID.
pub(super) fn edit_key_card<V: 'static>(
    idx: usize,
    export_open: bool,
    weak: WeakEntity<V>,
    dispatch: impl Fn(&mut V, KeychainAction, &mut Window, &mut Context<V>) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    move |_, window, cx| {
        cx.stop_propagation();
        if let Some(view) = weak.upgrade() {
            view.update(cx, |v, cx| {
                if export_open {
                    dispatch(v, KeychainAction::CloseAside, window, cx);
                }
                dispatch(v, KeychainAction::OpenAside(KeychainAside::Edit(idx)), window, cx);
            });
        }
    }
}

pub(super) fn render_key_or_cert_item<V: 'static>(
    item: &KeySnapshot,
    is_grid: bool,
    palette: &KeyCardPalette,
    weak: &WeakEntity<V>,
    on_action: &(impl Fn(&mut V, KeychainAction, &mut Window, &mut Context<V>) + Clone + 'static),
) -> AnyElement {
    let ui = palette.ui;
    let list_hover_bg = palette.list_hover_bg;

    let KeySnapshot {
        idx,
        id,
        label,
        key_type,
        has_cert,
        is_selected,
    } = item;
    let idx = *idx;
    let has_cert = *has_cert;
    let is_selected = *is_selected;
    let (card_well_bg, card_well_fg) = if has_cert {
        (palette.cert_well_bg, palette.cert_well_fg)
    } else {
        (palette.key_well_bg, palette.key_well_fg)
    };
    let weak_ctx = weak.clone();
    let cb_ctx = on_action.clone();
    let weak_open = weak.clone();
    let cb_open = on_action.clone();
    let card_group = SharedString::from(format!("kc-key-card-{id}"));
    let inner = div()
        .w_full()
        .when(is_grid, |row| row.px(px(1.)))
        .flex()
        .flex_row()
        .when(palette.rtl, |row| row.flex_row_reverse())
        .items_center()
        .gap(px(12.0))
        .child(
            div()
                .w(px(44.0))
                .h(px(44.0))
                .flex_shrink_0()
                .rounded(px(RADIUS_XL))
                .bg(card_well_bg)
                .text_color(card_well_fg)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(if has_cert {
                        IconName::BadgeCheck
                    } else {
                        IconName::Key
                    })
                    .size(px(16.0))
                    .text_color(card_well_fg),
                ),
        )
        .child(card_caption(palette, label.clone(), format!("Type {key_type}")))
        .child(
            div()
                .opacity(0.0)
                .group_hover(card_group.clone(), |s| s.opacity(1.0))
                .child(
                    NcButton::new(SharedString::from(format!("kc-edit-key-{id}")), &ui)
                        .variant(NcButtonVariant::Ghost)
                        .size(NcButtonSize::IconSm)
                        .icon(IconName::Pencil)
                        .on_click(edit_key_card(
                            idx, palette.export_open, weak.clone(), on_action.clone(),
                        )),
                ),
        );
    let on_right_click = move |ev: &MouseDownEvent, w: &mut Window, cx: &mut App| {
        cx.stop_propagation();
        if let Some(view) = weak_ctx.upgrade() {
            let cb = cb_ctx.clone();
            let pos = (f32::from(ev.position.x), f32::from(ev.position.y));
            view.update(cx, |v, cx| {
                cb(
                    v,
                    KeychainAction::OpenContextMenu(KeychainContextMenu {
                        target: KeychainContextTarget::Key(idx),
                        position: pos,
                    }),
                    w,
                    cx,
                );
            });
        }
    };
    let on_left_click = move |_: &ClickEvent, w: &mut Window, cx: &mut App| {
        UiInputRegistry::remove_prefix(
            w.window_handle().window_id(),
            KEYCHAIN_FORM_PREFIX,
            cx,
        );
        if let Some(view) = weak_open.upgrade() {
            let cb = cb_open.clone();
            view.update(cx, |v, cx| {
                cb(
                    v,
                    KeychainAction::OpenAside(KeychainAside::ViewPublic(idx)),
                    w,
                    cx,
                );
            });
        }
    };
    if is_grid {
        div()
            .id(SharedString::from(format!("kc-key-{}", id)))
            .map(|row| super::reorder::attach(row, id, label, false, is_grid, palette, weak, on_action))
            .group(card_group)
            .role(Role::Button)
            .aria_label(label.clone())
            .min_h(px(VAULT_GRID_CARD_HEIGHT))
            .shadow(ui.soft_card_shadow())
            .rounded(px(RADIUS_XL))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Right, on_right_click)
            .on_click(on_left_click)
            .child(
                NcSoftCard::vault_item(&ui)
                    .grid_hover_lift(format!("kc-key-lift-{idx}"))
                    .p(11.0)
                    .gap(0.0)
                    .child(inner),
            )
            .into_any_element()
    } else {
        div()
            .id(SharedString::from(format!("kc-key-{}", id)))
            .map(|row| super::reorder::attach(row, id, label, false, is_grid, palette, weak, on_action))
            .group(card_group)
            .role(Role::Button)
            .aria_label(label.clone())
            .w_full()
            .h(px(VAULT_LIST_ROW_HEIGHT))
            .px(px(12.0))
            .py(px(8.0))
            .rounded(px(VAULT_LIST_ROW_RADIUS))
            .cursor_pointer()
            .flex()
            .items_center()
            .when(is_selected, |el| el.bg(ui.primary.alpha(0.10)))
            .when(!is_selected, |el| el.hover(move |s| s.bg(list_hover_bg)))
            .on_mouse_down(MouseButton::Right, on_right_click)
            .on_click(on_left_click)
            .child(inner)
            .into_any_element()
    }
}

pub(super) fn render_identity_item<V: 'static>(
    ident: &IdentSnapshot,
    is_grid: bool,
    palette: &KeyCardPalette,
    weak: &WeakEntity<V>,
    on_action: &(impl Fn(&mut V, KeychainAction, &mut Window, &mut Context<V>) + Clone + 'static),
) -> AnyElement {
    let ui = palette.ui;
    let list_hover_bg = palette.list_hover_bg;
    let idx = ident.idx;
    let is_selected = ident.is_selected;
    let card_group = SharedString::from(format!("kc-ident-card-{}", ident.id));

    let weak_edit = weak.clone();
    let cb_edit = on_action.clone();
    let weak_ctx = weak.clone();
    let cb_ctx = on_action.clone();
    let weak_open = weak.clone();
    let cb_open = on_action.clone();

    let inner = div()
        .w_full()
        .when(is_grid, |row| row.px(px(1.)))
        .flex()
        .flex_row()
        .when(palette.rtl, |row| row.flex_row_reverse())
        .items_center()
        .gap(px(12.0))
        .child(
            div()
                .w(px(44.0))
                .h(px(44.0))
                .flex_shrink_0()
                .rounded(px(RADIUS_XL))
                .bg(palette.ident_well_bg)
                .text_color(palette.ident_well_fg)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(IconName::User)
                        .size(px(18.0))
                        .text_color(palette.ident_well_fg),
                ),
        )
        .child(card_caption(palette, ident.label.clone(), ident.auth_kind.clone()))
        .child(
            div()
                .opacity(0.0)
                .group_hover(card_group.clone(), |s| s.opacity(1.0))
                .child(
                    NcButton::new(
                        SharedString::from(format!("kc-edit-ident-{}", ident.id)),
                        &ui,
                    )
                    .variant(NcButtonVariant::Ghost)
                    .size(NcButtonSize::IconSm)
                    .icon(IconName::Pencil)
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        UiInputRegistry::remove_prefix(
                            window.window_handle().window_id(),
                            KEYCHAIN_FORM_PREFIX,
                            cx,
                        );
                        if let Some(view) = weak_edit.upgrade() {
                            let cb = cb_edit.clone();
                            view.update(cx, |v, cx| {
                                cb(
                                    v,
                                    KeychainAction::OpenAside(KeychainAside::Identity(Some(idx))),
                                    window,
                                    cx,
                                );
                            });
                        }
                    }),
                ),
        );

    let on_right_click = move |ev: &MouseDownEvent, w: &mut Window, cx: &mut App| {
        cx.stop_propagation();
        if let Some(view) = weak_ctx.upgrade() {
            let cb = cb_ctx.clone();
            let pos = (f32::from(ev.position.x), f32::from(ev.position.y));
            view.update(cx, |v, cx| {
                cb(
                    v,
                    KeychainAction::OpenContextMenu(KeychainContextMenu {
                        target: KeychainContextTarget::Identity(idx),
                        position: pos,
                    }),
                    w,
                    cx,
                );
            });
        }
    };
    let on_left_click = move |_: &ClickEvent, w: &mut Window, cx: &mut App| {
        UiInputRegistry::remove_prefix(w.window_handle().window_id(), KEYCHAIN_FORM_PREFIX, cx);
        if let Some(view) = weak_open.upgrade() {
            let cb = cb_open.clone();
            view.update(cx, |v, cx| {
                cb(
                    v,
                    KeychainAction::OpenAside(KeychainAside::Identity(Some(idx))),
                    w,
                    cx,
                );
            });
        }
    };

    if is_grid {
        div()
            .id(SharedString::from(format!("kc-ident-{}", ident.id)))
                    .map(|row| super::reorder::attach(row, &ident.id, &ident.label, true, is_grid, palette, weak, on_action))
            .group(card_group)
            .role(Role::Button)
            .aria_label(ident.label.clone())
            .min_h(px(VAULT_GRID_CARD_HEIGHT))
            .shadow(ui.soft_card_shadow())
            .rounded(px(RADIUS_XL))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Right, on_right_click)
            .on_click(on_left_click)
            .child(
                NcSoftCard::vault_item(&ui)
                    .grid_hover_lift(format!("kc-ident-lift-{idx}"))
                    .p(11.0)
                    .gap(0.0)
                    .child(inner),
            )
            .into_any_element()
    } else {
        div()
            .id(SharedString::from(format!("kc-ident-{}", ident.id)))
                    .map(|row| super::reorder::attach(row, &ident.id, &ident.label, true, is_grid, palette, weak, on_action))
            .group(card_group)
            .role(Role::Button)
            .aria_label(ident.label.clone())
            .w_full()
            .h(px(VAULT_LIST_ROW_HEIGHT))
            .px(px(12.0))
            .py(px(8.0))
            .rounded(px(VAULT_LIST_ROW_RADIUS))
            .cursor_pointer()
            .flex()
            .items_center()
            .when(is_selected, |el| el.bg(ui.primary.alpha(0.10)))
            .when(!is_selected, |el| el.hover(move |s| s.bg(list_hover_bg)))
            .on_mouse_down(MouseButton::Right, on_right_click)
            .on_click(on_left_click)
            .child(inner)
            .into_any_element()
    }
}
