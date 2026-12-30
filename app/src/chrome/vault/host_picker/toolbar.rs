use super::*;
use crate::chrome::vault::{VaultAction, VaultDropdown, render_sort_menu, sort_mode_icon};
use netcatty_ui::overlay::Z_DIALOG_POPOVER;

pub(super) fn render<V: 'static>(
    p: &TargetPicker,
    revision: u64,
    rows: &[(&str, &HostEntry)],
    search: VaultLiveInput,
    ui: UiTokens,
    m: Messages,
    callback: impl Fn(&mut V, TargetAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> Vec<AnyElement> {
    let mut bar = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(16.))
        .py(px(12.))
        .border_b_1()
        .border_color(ui.border.alpha(0.6))
        .flex_shrink_0();
    if !p.embedded {
        bar = bar.child(control(
            &ui,
            "snippet-target-new-host".into(),
            m.text("selectHost.newHost").into(),
            Some(IconName::Plus),
            true,
            TargetAction::NewHost,
            callback.clone(),
            cx,
        ));
    }
    bar = bar.child(div().flex_1().min_w_0().max_w(px(320.)).child(search));
    let mut buttons = div().ml_auto().flex().gap(px(4.)).flex_shrink_0();
    for (sort, menu, id, label, icon) in [
        (
            false,
            VaultDropdown::TagFilter,
            "snippet-target-tags",
            "monitor.tags",
            IconName::Tag,
        ),
        (
            true,
            VaultDropdown::Sort,
            "snippet-target-sort",
            "monitor.sort",
            sort_mode_icon(p.sort),
        ),
    ] {
        let open = p.menu == Some(sort);
        let click = callback.clone();
        let focus = p.toolbar_focus[usize::from(sort)].get_or_init(|| cx.focus_handle().tab_stop(true)).clone();
        buttons =
            buttons.child(
                div()
                    .relative()
                    .size(px(32.))
                    .child(p.anchors.track(menu, open))
                    .child(
                        div()
                            .id(id)
                            .debug_selector(move || id.to_owned())
                            .role(Role::Button)
                            .aria_label(m.text(label))
                            .aria_expanded(open)
                            .tooltip({
                                let tip = m.text(label).to_string();
                                move |window, cx| {
                                    netcatty_ui::controls::nc_tooltip_builder(&tip, ui)(window, cx)
                                }
                            })
                            .test_support()
                            .track_focus(&focus)
                            .tab_index(0)
                            .size_full()
                            .rounded(px(8.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(if !sort && !p.tags.is_empty() {
                                ui.primary
                            } else {
                                ui.foreground
                            })
                            .hover(move |s| s.bg(ui.accent.alpha(0.50)))
                            .cursor_pointer()
                            .on_click(cx.listener(move |v, _, w, cx| {
                                focus.focus(w, cx);
                                click(v, TargetAction::Menu(sort), w, cx)
                            }))
                            .child(Icon::new(icon).size(px(if sort { 16. } else { 14. })))
                            .child(
                                Icon::new(if open {
                                    IconName::ChevronUp
                                } else {
                                    IconName::ChevronDown
                                })
                                .size(px(10.)),
                            ),
                    ),
            );
    }
    let mut elements = vec![bar.child(buttons).into_any_element()];
    if !p.path.is_empty() {
        let mut crumbs = div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .gap(px(4.))
            .px(px(12.))
            .pt(px(12.))
            .text_size(px(12.));
        let mut prefix = String::new();
        let parts = std::iter::once(("", m.text("vault.hosts.allHosts")))
            .chain(p.path.split('/').map(|part| (part, part)));
        for (part, name) in parts {
            if !part.is_empty() {
                if !prefix.is_empty() {
                    prefix.push('/');
                }
                prefix.push_str(part);
                crumbs = crumbs.child(
                    Icon::new(IconName::ChevronRight)
                        .size(px(12.))
                        .text_color(ui.muted_foreground.opacity(0.5)),
                );
            }
            let path = prefix.clone();
            let click = callback.clone();
            let id = if path.is_empty() {
                "snippet-target-root".to_owned()
            } else {
                format!("snippet-target-crumb-{path}")
            };
            crumbs = crumbs.child(
                div()
                    .id(SharedString::from(id.clone()))
                    .debug_selector(move || id.clone())
                    .text_color(if path == p.path {
                        ui.foreground
                    } else {
                        ui.primary
                    })
                    .cursor_pointer()
                    .hover(|s| s.underline())
                    .on_click(cx.listener(move |v, _, w, cx| {
                        click(v, TargetAction::Path(path.clone()), w, cx)
                    }))
                    .child(name.to_owned()),
            );
        }
        elements.push(crumbs.into_any_element());
    }
    let Some(sort) = p.menu else { return elements };
    let menu = if sort {
        VaultDropdown::Sort
    } else {
        VaultDropdown::TagFilter
    };
    let anchors = p.anchors.clone();
    let Some(rect) = anchors.buttons[menu as usize].get() else {
        return elements;
    };
    let dismiss = callback.clone();
    let mut panel = div()
        .id("snippet-target-menu")
        .debug_selector(|| "snippet-target-menu".into())
        .occlude()
        .w(px(if sort { 176. } else { 256. }))
        .rounded(px(8.))
        .max_h((anchors.viewport[menu as usize].get() - rect.bottom() - px(12.)).max(px(32.)))
        .overflow_y_scroll()
        .p(px(4.))
        .bg(ui.popover)
        .text_color(ui.popover_foreground)
        .border_1()
        .border_color(ui.border.alpha(0.6))
        .shadow_md()
        .flex()
        .flex_col()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .on_mouse_down_out(cx.listener(move |v, e: &MouseDownEvent, w, cx| {
            if !anchors.buttons[menu as usize]
                .get()
                .is_some_and(|r| r.contains(&e.position))
            {
                dismiss(v, TargetAction::DismissMenu, w, cx)
            }
        }));
    if sort {
        panel = panel.child(render_sort_menu(
            &ui,
            p.sort,
            move |v, a, w, cx| {
                if let VaultAction::SetSortMode(sort) = a {
                    callback(v, TargetAction::Sort(sort), w, cx)
                }
            },
            cx,
        ));
    } else {
        let mut tags: Vec<_> = rows
            .iter()
            .flat_map(|(_, host)| host.tags.iter().cloned())
            .collect();
        tags.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
        tags.dedup();
        let message = |label| {
            div()
                .px(px(12.))
                .py(px(16.))
                .text_center()
                .text_size(px(14.))
                .text_color(ui.muted_foreground)
                .child(label)
        };
        if tags.is_empty() {
            panel = panel.child(message("No tags available"));
        } else {
            let query = p.tag_query.to_lowercase();
            let input = VaultLiveInput::new(
                format!(
                    "snippet-target-tag-query-{revision}-{}",
                    p.tag_query_revision
                ),
                p.tag_query.clone(),
                "Search tags",
                &ui,
            )
            .size(NcInputSize::Compact)
            .leading_icon(IconName::Search)
            .on_change(view_text_callback(cx, callback.clone(), |q| {
                TargetAction::FilterTags(q)
            }));
            panel = panel.child(div().px(px(8.)).py(px(6.)).child(input));
            if !p.tags.is_empty() {
                panel = panel.child(control(
                    &ui,
                    "snippet-target-clear-tags".into(),
                    "Clear selection".into(),
                    None,
                    false,
                    TargetAction::ClearTags,
                    callback.clone(),
                    cx,
                ));
            }
            let mut items = div()
                .id("snippet-target-filtered-tags")
                .max_h(px(240.))
                .overflow_y_scroll();
            tags.retain(|tag| query.trim().is_empty() || tag.to_lowercase().contains(&query));
            if tags.is_empty() {
                items = items.child(message("No matching tags"));
            }
            for tag in tags {
                let active = p.tags.contains(&tag);
                let key = tag.clone();
                let click = callback.clone();
                let id = format!("snippet-target-tag-{tag}");
                items = items.child(
                    div()
                        .id(SharedString::from(id.clone()))
                        .debug_selector(move || id.clone())
                        .h(px(32.))
                        .px(px(8.))
                        .gap(px(8.))
                        .flex()
                        .items_center()
                        .rounded(px(6.))
                        .cursor_pointer()
                        .when(active, |d| d.bg(ui.secondary))
                        .hover(move |s| s.bg(ui.muted))
                        .on_click(cx.listener(move |v, _, w, cx| {
                            click(v, TargetAction::Tag(key.clone()), w, cx)
                        }))
                        .child(
                            div()
                                .size(px(12.))
                                .rounded_full()
                                .border_1()
                                .border_color(if active {
                                    ui.primary
                                } else {
                                    ui.muted_foreground
                                })
                                .when(active, |d| d.bg(ui.primary)),
                        )
                        .child(div().flex_1().truncate().text_size(px(14.)).child(tag))
                        .when(active, |d| {
                            d.child(
                                Icon::new(IconName::Check)
                                    .size(px(12.))
                                    .text_color(ui.primary),
                            )
                        })
                        .test_support(),
                );
            }
            panel = panel
                .child(div().h(px(1.)).my(px(4.)).bg(ui.border))
                .child(items);
        }
    }
    elements.push(
        deferred(
            anchored()
                .anchor(Anchor::TopRight)
                .position(point(rect.right(), rect.bottom() + px(4.)))
                .snap_to_window_with_margin(px(8.))
                .child(panel),
        )
        .with_priority(Z_DIALOG_POPOVER)
        .into_any_element(),
    );
    elements
}
