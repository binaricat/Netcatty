use super::*;
use netcatty_ui::controls::NcBadgeVariant;
use netcatty_ui::i18n::Messages;

pub(super) fn clear_jump_chain_state(s: &mut HostAsideInteractiveState) {
    s.jump_hops.clear();
    s.jump_overridden = !s.group_jump_hops.is_empty();
}

fn clear(owner: WindowId, cx: &mut App) {
    HostAsideInteractiveState::update(owner, cx, clear_jump_chain_state);
}

fn append(owner: WindowId, id: &str, cx: &mut App) {
    HostAsideInteractiveState::update(owner, cx, |s| {
        if !s.jump_hops.iter().any(|v| v == id)
            && s.host_choices
                .iter()
                .any(|host| host.available && host.id == id)
        {
            s.jump_overridden = true;
            s.jump_hops.push(id.to_owned());
        }
    });
}

pub(super) fn section<V: 'static>(
    owner: WindowId,
    draft: &HostAsideInteractiveState,
    ui: &UiTokens,
    action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> NcSectionCard {
    let m = Messages::current(cx);
    let hops = &draft.jump_hops;
    let inherited = !draft.jump_overridden && !hops.is_empty();
    let count = if hops.is_empty() {
        m.text("hostDetails.jumpHosts.direct").to_owned()
    } else {
        m.format(
            "hostDetails.jumpHosts.hops",
            &[("count", &hops.len().to_string())],
        )
    };
    let hint = m.text("vault.groups.details.inherited");
    let muted = UiTokens {
        foreground: ui.muted_foreground,
        ..*ui
    };
    let badge = div()
        .flex()
        .items_center()
        .gap(px(4.))
        .when(inherited, |row| {
            row.child(NcBadge::new(hint, &muted).variant(NcBadgeVariant::Outline))
        })
        .child(if hops.is_empty() {
            NcBadge::new(count.clone(), &muted).variant(NcBadgeVariant::Outline)
        } else {
            NcBadge::new(count.clone(), ui).variant(NcBadgeVariant::Secondary)
        })
        .when(
            draft.jump_overridden && hops.is_empty() && !draft.group_jump_hops.is_empty(),
            |row| {
                row.child(super::sub_panels::restore_jump_button(
                    "host-jump-inherit",
                    owner,
                    ui,
                    m,
                ))
            },
        );
    let open = std::rc::Rc::new(move |v: &mut V, w: &mut Window, cx: &mut Context<V>| {
        action(
            v,
            VaultAction::OpenHostAsideSubPanel(HostAsideSubPanel::JumpChain),
            w,
            cx,
        )
    });
    let key = open.clone();
    let hover = ui.secondary;
    let mut entry = div()
        .id("host-aside-open-jump-hosts")
        .debug_selector(|| "host-aside-open-jump-hosts".into())
        .w_full()
        .rounded(px(RADIUS_MD))
        .flex()
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .focusable()
        .tab_index(0)
        .role(Role::Button)
        .aria_label(m.text("hostDetails.jumpHosts.configure"))
        .on_click(cx.listener(move |v, _, w, cx| open(v, w, cx)))
        .on_key_down(cx.listener(move |v, e: &KeyDownEvent, w, cx| {
            if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                cx.stop_propagation();
                key(v, w, cx)
            }
        }));
    if hops.is_empty() {
        entry = entry
            .h(px(36.))
            .px(px(12.))
            .items_center()
            .gap(px(8.))
            .text_size(px(14.))
            .child(Icon::new(IconName::Plus).size(px(14.)))
            .child(m.text("hostDetails.jumpHosts.configure"));
    } else {
        let summary = if inherited {
            format!("{count} · {hint}")
        } else {
            count
        };
        entry = entry
            .flex_col()
            .p(px(8.))
            .gap(px(4.))
            .bg(ui.secondary.alpha(0.5))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .text_size(px(12.))
                    .text_color(ui.muted_foreground)
                    .child(Icon::new(IconName::Link2).size(px(14.)))
                    .child(div().flex_1().truncate().child(summary))
                    .when(!inherited, |row| {
                        row.child(
                            NcButton::new("host-jump-clear", ui)
                                .variant(NcButtonVariant::Ghost)
                                .size(NcButtonSize::IconXs)
                                .icon(IconName::X)
                                .accessibility_label(m.text("hostDetails.chain.clear"))
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    clear(owner, cx)
                                }),
                        )
                    }),
            )
            .children(hops.iter().take(5).enumerate().map(|(i, id)| {
                let text = draft
                    .host_choices
                    .iter()
                    .find(|h| &h.id == id)
                    .map(|h| {
                        if h.hostname == h.label || h.label.is_empty() {
                            h.hostname.clone()
                        } else {
                            format!("{} ({})", h.hostname, h.label)
                        }
                    })
                    .unwrap_or_else(|| id.clone());
                div()
                    .pl(px(20.))
                    .text_size(px(14.))
                    .truncate()
                    .child(format!("{}. {}", i + 1, text))
            }))
            .when(hops.len() > 5, |col| {
                col.child(
                    div()
                        .text_size(px(12.))
                        .text_color(ui.muted_foreground)
                        .child(format!("+{} …", hops.len() - 5)),
                )
            });
    }
    NcSectionCard::new(m.text("hostDetails.jumpHosts"), ui)
        .icon(IconName::Link2)
        .header_action(badge)
        .child(entry)
}

fn avatar(host: Option<&JumpHostChoice>) -> impl IntoElement {
    use crate::chrome::distro_avatar::{AvatarSize, render_host_distro_badge_with_override};
    render_host_distro_badge_with_override(
        host.and_then(|h| h.distro.as_deref()),
        Some("ssh"),
        host.and_then(|h| h.avatar),
        AvatarSize::Md,
    )
}

fn info(label: String, subtitle: Option<String>, ui: &UiTokens) -> Div {
    div()
        .min_w_0()
        .flex_1()
        .flex()
        .flex_col()
        .child(div().text_size(px(14.)).truncate().child(label))
        .when_some(subtitle, |d, v| {
            d.child(
                div()
                    .text_size(px(12.))
                    .text_color(ui.muted_foreground)
                    .truncate()
                    .child(v),
            )
        })
}

fn row(ui: &UiTokens, host: Option<&JumpHostChoice>) -> Div {
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(px(10.))
        .p(px(8.))
        .border_1()
        .border_color(ui.border.alpha(0.6))
        .bg(ui.card)
        .child(avatar(host))
}

pub(super) fn panel(
    owner: WindowId,
    draft: &HostAsideInteractiveState,
    aside: &HostAsideView<'_>,
    group_path: Option<&str>,
    ui: &UiTokens,
    cx: &mut App,
) -> AnyElement {
    let m = Messages::current(cx);
    let mut body = div().w_full().flex().flex_col().gap(px(16.));
    let mut chain = div().w_full().flex().flex_col().gap(px(8.));
    let hops = &draft.jump_hops;
    for (i, id) in hops.iter().enumerate() {
        let host = draft.host_choices.iter().find(|h| &h.id == id);
        let label = host
            .map(|h| if h.label.is_empty() { h.hostname.clone() } else { h.label.clone() })
            .unwrap_or_else(|| id.clone());
        let mut hop = row(ui, host).child(info(label, None, ui));
        if hops.len() > 1 {
            for (name, icon, next) in [
                ("up", IconName::ArrowUp, i.checked_sub(1)),
                ("down", IconName::ArrowDown, Some(i + 1)),
            ] {
                hop = hop.child(
                    NcButton::new(SharedString::from(format!("jump-{name}-{i}")), ui)
                        .variant(NcButtonVariant::Ghost)
                        .size(NcButtonSize::IconXs)
                        .icon(icon)
                        .disabled(next.is_none_or(|n| n >= hops.len()))
                        .on_click(move |_, _, cx| {
                            HostAsideInteractiveState::update(owner, cx, |s| {
                                if let Some(next) =
                                    next.filter(|&n| n < s.jump_hops.len() && i < s.jump_hops.len())
                                {
                                    s.jump_hops.swap(i, next);
                                    s.jump_overridden = true;
                                }
                            })
                        }),
                );
            }
        }
        chain = chain
            .child(
                hop.child(
                    NcButton::new(SharedString::from(format!("jump-del-{i}")), ui)
                        .variant(NcButtonVariant::Ghost)
                        .size(NcButtonSize::IconXs)
                        .icon(IconName::X)
                        .on_click(move |_, _, cx| {
                            HostAsideInteractiveState::update(owner, cx, |s| {
                                if i < s.jump_hops.len() {
                                    s.jump_hops.remove(i);
                                    s.jump_overridden =
                                        !s.jump_hops.is_empty() || !s.group_jump_hops.is_empty();
                                }
                            })
                        }),
                ),
            )
            .child(
                div()
                    .flex()
                    .justify_center()
                    .text_color(ui.muted_foreground)
                    .child(Icon::new(IconName::ArrowDown).size(px(16.))),
            );
    }
    let target = if let Some(path) = group_path {
        let name = UiInputRegistry::value(owner, KEY_GROUP_NAME, cx);
        if name.is_empty() { path.to_owned() } else { name }
    } else {
        let label = aside.label_input.read(cx).value().to_string();
        if label.is_empty() { aside.hostname_input.read(cx).value().to_string() } else { label }
    };
    let current = draft.host_choices.iter().find(|h| h.current);
    body = body.child(chain.child(row(ui, current).child(info(
        if target.is_empty() { m.text("hostDetails.chain.target").into() } else { target },
        Some(m.text("hostDetails.chain.target").into()),
        ui,
    ))));
    if draft.jump_overridden && hops.is_empty() && !draft.group_jump_hops.is_empty() {
        body = body.child(super::sub_panels::restore_jump_button(
            "jump-inherit",
            owner,
            ui,
            m,
        ));
    }
    let query = UiInputRegistry::value(owner, KEY_SUB_JUMP_NEW, cx).to_lowercase();
    let show_all = query.trim().is_empty();
    let candidates = draft
        .host_choices
        .iter()
        .filter(|h| h.available && !hops.contains(&h.id))
        .collect::<Vec<_>>();
    if !candidates.is_empty() {
        let matches = candidates
            .into_iter()
            .filter(|h| {
                show_all
                    || h.hostname.to_lowercase().contains(&query)
                    || h.label.to_lowercase().contains(&query)
            })
            .cloned()
            .collect::<Vec<_>>();
        let mut card = NcSectionCard::new(m.text("hostDetails.chain.availableHosts"), ui).child(
            NcRegisteredInput::new(KEY_SUB_JUMP_NEW, "", m.text("common.searchPlaceholder"), ui)
                .size(NcInputSize::Sm),
        );
        if !matches.is_empty() {
            const ROW_HEIGHT: usize = 52;
            const MAX_HEIGHT: usize = 256;
            let content_height = matches.len() * ROW_HEIGHT;
            let count = matches.len();
            let theme = *ui;
            let scroll = super::sub_panels::jump_candidate_scroll_handle(owner, cx);
            let list = uniform_list("jump-host-candidates-list", count, move |range, _, _| {
                range
                    .map(|i| {
                        let h = &matches[i];
                        let host_id = h.id.clone();
                        let key_id = h.id.clone();
                        let id = format!("jump-quick-{}", h.id);
                        div()
                            .id(SharedString::from(id.clone()))
                            .debug_selector(move || id.clone())
                            .role(Role::Button)
                            .aria_label(h.label.clone())
                            .focusable()
                            .tab_index(0)
                            .w_full()
                            .h(px(ROW_HEIGHT as f32))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .p(px(8.))
                            .rounded(px(8.))
                            .cursor_pointer()
                            .hover(move |s| s.bg(theme.secondary))
                            .child(avatar(Some(h)))
                            .child(info(h.label.clone(), Some(h.hostname.clone()), &theme))
                            .child(
                                Icon::new(IconName::Plus)
                                    .size(px(14.))
                                    .text_color(theme.muted_foreground),
                            )
                            .on_click(move |_, _, cx| append(owner, &host_id, cx))
                            .on_key_down(move |e, _, cx| {
                                if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                                    cx.stop_propagation();
                                    append(owner, &key_id, cx)
                                }
                            })
                    })
                    .collect()
            })
            .track_scroll(&scroll)
            .size_full();
            card = card.child(
                div()
                    .id("jump-host-candidates")
                    .debug_selector(|| "jump-host-candidates".into())
                    .relative()
                    .w_full()
                    .h(px(content_height.min(MAX_HEIGHT) as f32))
                    .overflow_hidden()
                    .child(list)
                    .when(content_height > MAX_HEIGHT, |d| {
                        d.child(
                            gpui_kit::component::scroll::Scrollbar::vertical(&scroll)
                                .id("jump-host-candidates-scrollbar"),
                        )
                    }),
            );
        }
        body = body.child(card);
    }
    if !hops.is_empty() {
        let danger = UiTokens {
            foreground: ui.destructive,
            ..*ui
        };
        body = body.child(
            NcButton::new("jump-clear", &danger)
                .variant(NcButtonVariant::Ghost)
                .size(NcButtonSize::Lg)
                .full_width()
                .label(m.text("hostDetails.chain.clear"))
                .on_click(move |_, _, cx| clear(owner, cx)),
        );
    }
    body.into_any_element()
}
