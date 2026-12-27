use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use super::*;

pub(super) struct QuickSwitcherHostRow {
    pub(super) id: String,
    pub(super) label: String,
    pub(super) distro: String,
    pub(super) protocol: HostProtocol,
    pub(super) companion_rdp: bool,
    pub(super) companion_vnc: bool,
    pub(super) group: Option<String>,
}

pub(super) enum QuickSwitcherRow {
    Header(&'static str),
    Item {
        item_index: usize,
        item: QuickSwitcherItem,
        host: Option<QuickSwitcherHostRow>,
    },
}

impl QuickSwitcherRow {
    pub(super) fn height(&self) -> f32 {
        match self {
            Self::Header(_) => 32.0,
            Self::Item {
                item: QuickSwitcherItem::Plugin(_),
                ..
            } => 56.0,
            Self::Item { .. } => 44.0,
        }
    }
}

pub(super) struct QuickSwitcherVirtualState {
    pub(super) list: ListState,
    pub(super) fingerprint: u64,
    pub(super) count: usize,
    pub(super) last_selected_row: Option<usize>,
}

impl QuickSwitcherVirtualState {
    pub(super) fn new() -> Self {
        Self {
            list: ListState::new(0, ListAlignment::Top, px(176.0))
                .with_uniform_item_height(px(44.0)),
            fingerprint: 0,
            count: 0,
            last_selected_row: None,
        }
    }

    pub(super) fn sync(
        &mut self,
        row_count: usize,
        fingerprint: u64,
        selected_visual_row: Option<usize>,
        first_item: bool,
        keyboard_navigating: bool,
    ) -> ListState {
        if self.fingerprint != fingerprint || self.count != row_count {
            self.list.reset_with_uniform_height(row_count, px(44.0));
            self.fingerprint = fingerprint;
            self.count = row_count;
            self.last_selected_row = None;
        }
        if let Some(target_row) = selected_visual_row {
            if self.last_selected_row != Some(target_row) {
                self.last_selected_row = Some(target_row);
                if keyboard_navigating {
                    // Before layout, revealing a row against an empty viewport
                    // scrolls past it. Keep the first section header visible.
                    if first_item || self.list.viewport_bounds().size.height <= px(0.) {
                        self.list.scroll_to(ListOffset {
                            item_ix: if first_item { 0 } else { target_row },
                            offset_in_item: px(0.),
                        });
                    } else {
                        self.list.scroll_to_reveal_item(target_row);
                    }
                }
            }
        }
        self.list.clone()
    }
}

pub(super) fn flatten_quick_switcher_rows(
    hosts: &[HostEntry],
    items: &[QuickSwitcherItem],
    selected_index: usize,
) -> (Vec<QuickSwitcherRow>, Option<usize>, u64) {
    let host_by_id: HashMap<&str, &HostEntry> = hosts.iter().map(|h| (h.id.as_str(), h)).collect();
    let mut rows = Vec::with_capacity(items.len() + 6);
    let mut last_section: Option<&'static str> = None;
    let mut selected_visual_row = None;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();

    for (idx, item) in items.iter().enumerate() {
        let host = if let QuickSwitcherItem::SelectHost { host_id } = item {
            let Some(h) = host_by_id.get(host_id.as_str()) else {
                continue;
            };
            Some(QuickSwitcherHostRow {
                id: h.id.clone(),
                label: h.label.clone(),
                distro: h.distro.clone(),
                protocol: h.protocol,
                companion_rdp: h.companion_rdp,
                companion_vnc: h.companion_vnc,
                group: h.group.clone(),
            })
        } else {
            None
        };

        if let Some(section) = quick_switcher_section(item) {
            if last_section != Some(section) {
                0u8.hash(&mut hasher);
                section.hash(&mut hasher);
                rows.push(QuickSwitcherRow::Header(section));
                last_section = Some(section);
            }
        }

        if idx == selected_index {
            selected_visual_row = Some(rows.len());
        }

        match item {
            QuickSwitcherItem::DirectConnect { raw_query, protocol } => {
                1u8.hash(&mut hasher);
                raw_query.hash(&mut hasher);
                protocol.as_str().hash(&mut hasher);
            }
            QuickSwitcherItem::OpenLocal => 2u8.hash(&mut hasher),
            QuickSwitcherItem::Shell(shell) => {
                3u8.hash(&mut hasher);
                shell.id.hash(&mut hasher);
            }
            QuickSwitcherItem::BuiltInTab { tab_id } => {
                4u8.hash(&mut hasher);
                tab_id.hash(&mut hasher);
            }
            QuickSwitcherItem::SelectTab { tab_id, .. } => {
                5u8.hash(&mut hasher);
                tab_id.hash(&mut hasher);
            }
            QuickSwitcherItem::SelectHost { host_id } => {
                6u8.hash(&mut hasher);
                host_id.hash(&mut hasher);
            }
            QuickSwitcherItem::Plugin(PluginPaletteItem::View { target, .. }) => {
                7u8.hash(&mut hasher);
                target.plugin.hash(&mut hasher);
                target.view.hash(&mut hasher);
            }
            QuickSwitcherItem::Plugin(PluginPaletteItem::Command(cmd)) => {
                8u8.hash(&mut hasher);
                cmd.menu_id.hash(&mut hasher);
            }
            QuickSwitcherItem::PaneMagnify { magnified, .. } => {
                9u8.hash(&mut hasher);
                magnified.hash(&mut hasher);
            }
        }

        rows.push(QuickSwitcherRow::Item {
            item_index: idx,
            item: item.clone(),
            host,
        });
    }

    rows.len().hash(&mut hasher);
    (rows, selected_visual_row, hasher.finish())
}

#[derive(Clone, Copy)]
pub(super) struct QuickSwitcherRowColors {
    pub(super) fg: Hsla,
    pub(super) muted: Hsla,
    pub(super) primary: Hsla,
    pub(super) primary_fg: Hsla,
    pub(super) muted_bg: Hsla,
    pub(super) selected_bg: Hsla,
    pub(super) row_hover_bg: Hsla,
    pub(super) resolved_mode: gpui_kit::component::ThemeMode,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_quick_switcher_row<V: 'static>(
    entry: &QuickSwitcherRow,
    selected_index: usize,
    keyboard_navigating: bool,
    overflows: bool,
    labels: crate::chrome::i18n::Messages,
    colors: QuickSwitcherRowColors,
    view: WeakEntity<V>,
    host_menu: Entity<Option<(String, Point<Pixels>)>>,
    cb: impl Fn(&mut V, OverlayAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &App,
) -> AnyElement {
    let fg = colors.fg;
    let muted = colors.muted;
    let primary = colors.primary;
    let primary_fg = colors.primary_fg;
    let muted_bg = colors.muted_bg;
    let selected_bg = colors.selected_bg;
    let row_hover_bg = colors.row_hover_bg;

    let content = match entry {
        QuickSwitcherRow::Header(section) => {
            let label = match *section {
                "hosts" => labels.text("qs.hosts"),
                "tabs" => labels.text("qs.tabs"),
                "pane" => labels.text("settings.shortcuts.category.navigation"),
                "plugins" => labels.text("settings.tab.plugins"),
                _ => labels.text("qs.localShells"),
            };
            quick_switcher_header(muted, label.to_owned())
        }
        QuickSwitcherRow::Item {
            item_index,
            item,
            host,
        } => {
            let is_selected = *item_index == selected_index;
            // Virtual list items are layout roots, not stretched children of a
            // flex column. Fill the content width explicitly, including inside
            // the wrapper that reserves the scrollbar gutter.
            let row = div()
                .w_full()
                .h(px(44.))
                .flex_shrink_0()
                .px(px(16.))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.))
                .overflow_hidden()
                .cursor_pointer()
                .when(is_selected, |el| el.bg(selected_bg))
                .when(!is_selected && !keyboard_navigating, |el| {
                    el.hover(move |s| s.bg(row_hover_bg))
                });
            match item {
                QuickSwitcherItem::DirectConnect {
                    raw_query,
                    protocol,
                } => {
                    let raw = raw_query.clone();
                    let title = labels.text("qs.quickConnectTo").replace("{target}", raw_query);
                    row.id("qs-direct-connect")
                        .debug_selector(|| "qs-direct-connect".into())
                        .on_click(move |_, w, cx| {
                            let _ = view.update(cx, |v, cx| {
                                cb(v, OverlayAction::QuickSwitcherDirectConnect(raw.clone()), w, cx);
                            });
                        })
                        .child(
                            quick_switcher_icon_well()
                                .rounded(px(6.))
                                .bg(primary)
                                .text_color(primary_fg)
                                .child(Icon::new(IconName::Zap).size(px(14.))),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(14.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(fg)
                                .child(title),
                        )
                        .when(matches!(protocol, HostProtocol::Rdp | HostProtocol::Vnc), |el| {
                            el.child(
                                div()
                                    .ml_auto()
                                    .child(quick_switcher_protocol_badge(*protocol, false)),
                            )
                        })
                        .into_any_element()
                }
                QuickSwitcherItem::SelectHost { .. } => {
                    let Some(host) = host.as_ref() else {
                        return div().into_any_element();
                    };
                    let hid = host.id.clone();
                    let debug_id = format!("qs-host-{}", host.id);
                    let target = hid.clone();
                    row.id(SharedString::from(debug_id.clone()))
                        .debug_selector(move || debug_id.clone())
                        .justify_between()
                        .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                            cx.stop_propagation();
                            host_menu.update(cx, |state, cx| {
                                *state = Some((target.clone(), event.position));
                                cx.notify();
                            });
                        })
                        .on_click(move |_, w, cx| {
                            let _ = view.update(cx, |v, cx| {
                                cb(v, OverlayAction::QuickSwitcherSelectHost(hid.clone()), w, cx);
                            });
                        })
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(12.))
                                .min_w_0()
                                .child(render_host_distro_badge(
                                    Some(host.distro.as_str()),
                                    Some(host.protocol.as_str()),
                                    AvatarSize::Tree,
                                ))
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(14.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(fg)
                                        .child(host.label.clone()),
                                ),
                        )
                        .child(
                            div()
                                .ml_auto()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.))
                                .flex_shrink_0()
                                .when(
                                    matches!(host.protocol, HostProtocol::Rdp | HostProtocol::Vnc),
                                    |el| el.child(quick_switcher_protocol_badge(host.protocol, false)),
                                )
                                .when(host.companion_rdp, |el| {
                                    el.child(quick_switcher_protocol_badge(HostProtocol::Rdp, true))
                                })
                                .when(host.companion_vnc, |el| {
                                    el.child(quick_switcher_protocol_badge(HostProtocol::Vnc, true))
                                })
                                .child(
                                    div()
                                        .max_w(px(192.))
                                        .truncate()
                                        .text_size(px(11.))
                                        .text_color(muted)
                                        .child(match host.group.as_deref() {
                                            Some(group) => format!("Personal / {group}"),
                                            None => "Personal".to_owned(),
                                        }),
                                ),
                        )
                        .into_any_element()
                }
                QuickSwitcherItem::BuiltInTab { tab_id } => {
                    let tid = (*tab_id).to_owned();
                    let (icon, label) = if *tab_id == VAULT_TAB_ID {
                        (IconName::FolderLock, "Vaults")
                    } else {
                        (IconName::Folder, "SFTP")
                    };
                    row.id(SharedString::from(format!("qs-tab-{tab_id}")))
                        .debug_selector({
                            let id = (*tab_id).to_owned();
                            move || format!("qs-tab-{id}")
                        })
                        .on_click(move |_, w, cx| {
                            let _ = view.update(cx, |v, cx| {
                                cb(v, OverlayAction::QuickSwitcherSelectTab(tid.clone()), w, cx);
                            });
                        })
                        .child(
                            quick_switcher_icon_well()
                                .rounded(px(4.))
                                .text_color(muted)
                                .child(Icon::new(icon).size(px(16.))),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(14.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(fg)
                                .child(label),
                        )
                        .into_any_element()
                }
                QuickSwitcherItem::SelectTab {
                    tab_id,
                    title,
                    kind,
                    workspace,
                    ..
                } => {
                    let tid = tab_id.clone();
                    let remote = match kind {
                        WorkTabKind::Rdp => Some(HostProtocol::Rdp),
                        WorkTabKind::Vnc => Some(HostProtocol::Vnc),
                        _ => None,
                    };
                    let icon = match remote {
                        _ if *workspace => quick_switcher_icon_well()
                            .rounded(px(6.))
                            .text_color(muted)
                            .child(Icon::new(IconName::LayoutGrid).size(px(16.))),
                        Some(protocol) => {
                            let proto_colors = protocol_colors(protocol);
                            quick_switcher_icon_well()
                                .rounded(px(6.))
                                .bg(proto_colors.badge_bg)
                                .text_color(proto_colors.badge_fg)
                                .child(render_protocol_icon(protocol, 15.0, proto_colors.badge_fg))
                        }
                        None => quick_switcher_icon_well()
                            .rounded(px(6.))
                            .text_color(muted)
                            .child(Icon::new(IconName::SquareTerminal).size(px(16.))),
                    };
                    row.id(SharedString::from(format!("qs-tab-{tab_id}")))
                        .debug_selector({
                            let id = tab_id.clone();
                            move || format!("qs-tab-{id}")
                        })
                        .on_click(move |_, w, cx| {
                            let _ = view.update(cx, |v, cx| {
                                cb(v, OverlayAction::QuickSwitcherSelectTab(tid.clone()), w, cx);
                            });
                        })
                        .child(icon)
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(14.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(fg)
                                .child(title.clone()),
                        )
                        .when_some(remote, |el, protocol| {
                            el.child(
                                div()
                                    .ml_auto()
                                    .child(quick_switcher_protocol_badge(protocol, false)),
                            )
                        })
                        .into_any_element()
                }
                QuickSwitcherItem::Shell(shell) => {
                    let id = shell.id.clone();
                    let picked = shell.clone();
                    let art = crate::chrome::shell_icon::ShellIcon::for_program(
                        &shell.path,
                        &shell.args,
                    );
                    row.id(SharedString::from(format!("qs-shell-{id}")))
                        .debug_selector(move || format!("qs-shell-{id}"))
                        .on_click(move |_, w, cx| {
                            let _ = view.update(cx, |v, cx| {
                                cb(v, OverlayAction::QuickSwitcherShell(picked.clone()), w, cx);
                            });
                        })
                        .child(art.render_sized(colors.resolved_mode, 24.))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(14.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(fg)
                                .child(shell.name.clone()),
                        )
                        .when(shell.is_default, |el| {
                            el.child(
                                div()
                                    .flex_shrink_0()
                                    .px(px(6.))
                                    .py(px(2.))
                                    .rounded(px(4.))
                                    .bg(muted_bg)
                                    .text_size(px(10.))
                                    .text_color(muted)
                                    .child(labels.text("qs.default").to_owned()),
                            )
                        })
                        .into_any_element()
                }
                QuickSwitcherItem::Plugin(item) => {
                    let (id, title, subtitle, icon, shortcut) = match item {
                        PluginPaletteItem::View {
                            target,
                            title,
                            subtitle,
                            icon,
                        } => (format!("qs-plugin-{}", target.view), title, subtitle, icon, None),
                        PluginPaletteItem::Command(m) => (
                            format!("qs-command-{}", m.menu_id),
                            &m.title,
                            &m.plugin_name,
                            &m.icon,
                            (!m.shortcut.is_empty()).then_some(&m.shortcut),
                        ),
                    };
                    row.id(SharedString::from(id.clone()))
                        .debug_selector(move || id.clone())
                        .h(px(56.))
                        .role(Role::Button)
                        .aria_label(format!("{title} — {subtitle}"))
                        .when(!item.enabled(), |row| row.opacity(0.5).cursor_default())
                        .when(item.enabled(), |row| {
                            let target = item.clone();
                            row.on_click(move |event: &ClickEvent, w, cx| {
                                let alt = event.modifiers().alt;
                                let _ = view.update(cx, |v, cx| {
                                    cb(
                                        v,
                                        OverlayAction::QuickSwitcherPlugin(target.clone(), alt),
                                        w,
                                        cx,
                                    );
                                });
                            })
                        })
                        .child(quick_switcher_icon_well().child(match item {
                            PluginPaletteItem::Command(command) => {
                                crate::runtime::plugin_host_views::menu_icon(cx, command, 16., muted)
                            }
                            PluginPaletteItem::View { .. } => {
                                crate::chrome::plugins::render_plugin_contribution_icon(
                                    (!icon.is_empty()).then_some(icon.as_str()),
                                    16.,
                                    muted,
                                )
                                .into_any_element()
                            }
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(14.))
                                        .line_height(px(20.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(fg)
                                        .child(title.clone()),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(10.))
                                        .line_height(px(15.))
                                        .text_color(muted)
                                        .child(subtitle.clone()),
                                ),
                        )
                        .when_some(shortcut, |row, key| {
                            row.child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(10.))
                                    .text_color(muted)
                                    .child(key.clone()),
                            )
                        })
                        .into_any_element()
                }
                QuickSwitcherItem::PaneMagnify { magnified, title } => {
                    let shortcut = cx
                        .try_global::<netcatty_terminal::workspace::PaneZoomShortcut>()
                        .map(|shortcut| shortcut.0.replace(" + ", "+"));
                    row.id("qs-pane-magnify")
                        .debug_selector(|| "qs-pane-magnify".into())
                        .on_click(move |_, w, cx| {
                            let _ = view.update(cx, |v, cx| {
                                cb(v, OverlayAction::QuickSwitcherPaneMagnify, w, cx);
                            });
                        })
                        .child(
                            quick_switcher_icon_well()
                                .rounded(px(4.))
                                .text_color(muted)
                                .child(
                                    Icon::new(if *magnified {
                                        IconName::Minimize2
                                    } else {
                                        IconName::Maximize2
                                    })
                                    .size(px(16.)),
                                ),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .text_size(px(14.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(fg)
                                .child(title.clone()),
                        )
                        .when_some(shortcut, |el, key| {
                            el.child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(10.))
                                    .text_color(muted)
                                    .child(key),
                            )
                        })
                        .into_any_element()
                }
                QuickSwitcherItem::OpenLocal => row
                    .id("qs-local-terminal")
                    .on_click(move |_, w, cx| {
                        let _ = view.update(cx, |v, cx| {
                            cb(v, OverlayAction::QuickSwitcherOpenLocal, w, cx);
                        });
                    })
                    .child(
                        quick_switcher_icon_well()
                            .rounded(px(4.))
                            .text_color(muted)
                            .child(Icon::new(IconName::Terminal).size(px(16.))),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(fg)
                            .child(labels.text("qs.localTerminal").to_owned()),
                    )
                    .into_any_element(),
            }
        }
    };
    if overflows {
        div().w_full().pr(px(10.)).child(content).into_any_element()
    } else {
        content
    }
}
