use super::*;

pub(super) fn menu<V: 'static>(
    id: &str,
    position: Point<Pixels>,
    ui: &UiTokens,
    action: impl Fn(&mut V, KnownHostsAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    use KnownHostsAction::*;
    let m = netcatty_ui::i18n::Messages::current(cx);
    let inspect = action.clone();
    let copy = action.clone();
    let revoke = action.clone();
    let open_id = id.to_owned();
    let copy_id = open_id.clone();
    let delete_id = open_id.clone();
    let entries = vec![
        NcContextMenuEntry::item("rdc-ctx-inspect", m.text("knownHosts.certs.action.inspect"))
            .with_icon(IconName::Eye)
            .with_shortcut("Enter")
            .on_click(cx.listener(move |v, _, w, cx| {
                let focus = std::array::from_fn(|_| cx.focus_handle());
                w.focus(&focus[0], cx);
                inspect(v, Inspect(Some((open_id.clone(), focus))), w, cx);
            })),
        NcContextMenuEntry::item(
            "rdc-ctx-copy",
            m.text("knownHosts.certs.action.copyFingerprint"),
        )
        .with_icon(IconName::Copy)
        .on_click(cx.listener(move |v, _, w, cx| copy(v, CopyCertificate(copy_id.clone()), w, cx))),
        NcContextMenuEntry::item("rdc-ctx-revoke", m.text("knownHosts.certs.action.revoke"))
            .with_icon(IconName::Trash)
            .destructive()
            .on_click(cx.listener(move |v, _, w, cx| {
                revoke(v, RequestDeleteRdCert(delete_id.clone()), w, cx)
            })),
    ];
    let view = cx.weak_entity();
    deferred(
        anchored()
            .position(position)
            .snap_to_window_with_margin(px(10.))
            .child(
                NcContextMenu::new("rdc-menu", entries, ui).on_close(move |w, cx| {
                    let _ = view.update(cx, |v, cx| action(v, CertificateMenu(None), w, cx));
                }),
            ),
    )
    .with_priority(netcatty_ui::overlay::Z_CONTEXT_MENU)
}

pub(super) fn expired(label: &'static str, ui: &UiTokens) -> Div {
    let amber = Hsla::from(rgb(0xf59e0b));
    div()
        .flex()
        .items_center()
        .gap(px(2.))
        .rounded(px(6.))
        .border_1()
        .border_color(amber.alpha(0.4))
        .bg(amber.alpha(0.12))
        .px(px(6.))
        .text_size(px(10.))
        .line_height(px(16.))
        .font_weight(FontWeight::MEDIUM)
        .flex_shrink_0()
        .text_color(rgb(if ui.is_dark { 0xfbbf24 } else { 0xd97706 }))
        .child(Icon::new(IconName::TriangleAlert).size(px(10.)))
        .child(label)
}
