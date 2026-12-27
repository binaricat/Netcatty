use super::*;
use netcatty_domain::collation::{compare, compare_host_addresses};
use std::rc::Rc;

enum Row {
    Section(&'static str),
    Group {
        path: String,
        ids: Vec<String>,
        checked: bool,
        partial: bool,
    },
    Host {
        host: HostEntry,
        checked: bool,
    },
}

type Dispatch = Rc<dyn Fn(TargetAction, &mut Window, &mut App)>;

impl Row {
    fn choose(&self, checkbox: bool, group_mode: bool) -> Option<TargetAction> {
        match self {
            Self::Section(_) => None,
            Self::Group { path, .. } if group_mode => Some(TargetAction::Group(path.clone())),
            Self::Group { ids, .. } if checkbox => {
                (!ids.is_empty()).then(|| TargetAction::Hosts(ids.clone()))
            }
            Self::Group { path, .. } => Some(TargetAction::Path(path.clone())),
            Self::Host { host, .. } => Some(TargetAction::Hosts(vec![host.id.clone()])),
        }
    }
}

fn draw(
    row: &Row,
    active: bool,
    group_mode: bool,
    single: bool,
    ui: UiTokens,
    m: Messages,
    select: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let (id, label, detail, icon, checked, partial) = match row {
        Row::Section(label) => {
            return div()
                .h(px(28.))
                .flex()
                .items_end()
                .px(px(4.))
                .pb(px(4.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(12.))
                .text_color(ui.muted_foreground)
                .child(*label)
                .into_any_element();
        }
        Row::Group {
            path,
            ids,
            checked,
            partial,
        } => {
            let label = path.rsplit('/').next().unwrap_or(path).to_owned();
            let total = m.format(
                "vault.groups.hostsCount",
                &[("count", &ids.len().to_string())],
            );
            let detail = if group_mode { path.clone() } else { total };
            let icon = div()
                .size(px(if group_mode { 16. } else { 32. }))
                .flex()
                .items_center()
                .justify_center()
                .when(!group_mode, |d| {
                    d.rounded(px(8.)).bg(ui.primary.alpha(0.15))
                })
                .text_color(ui.primary)
                .child(
                    Icon::new(if group_mode {
                        IconName::FolderTree
                    } else {
                        IconName::LayoutGrid
                    })
                    .size(px(15.)),
                )
                .into_any_element();
            (
                format!("snippet-target-path-{path}"),
                label,
                detail,
                icon,
                *checked,
                *partial,
            )
        }
        Row::Host { host, checked } => {
            let detail = format!(
                "{}@{}:{}",
                host.username,
                host.hostname,
                if host.port == 0 { 22 } else { host.port }
            );
            let icon = render_host_distro_badge_with_override(
                Some(&host.distro),
                Some(host.protocol.as_str()),
                host.avatar,
                AvatarSize::Md,
            )
            .into_any_element();
            (
                if single {
                    format!("vault-choose-host-{}", host.id)
                } else {
                    format!("snippet-target-host-{}", host.id)
                },
                host.label.clone(),
                detail,
                icon,
                *checked,
                false,
            )
        }
    };
    let select = Rc::new(select);
    let mut item = div()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id.clone())
        .role(Role::ListBoxOption)
        .aria_selected(checked)
        .when(active && !group_mode, |d| d.aria_active_descendant())
        .h(px(if group_mode { 44. } else { 48. }))
        .w_full()
        .px(px(10.))
        .rounded(px(8.))
        .overflow_hidden()
        .cursor_pointer()
        .flex()
        .items_center()
        .gap(px(10.))
        .when((!group_mode && active) || (group_mode && checked), |d| {
            d.bg(ui.primary.alpha(0.10))
        })
        .when(!active && checked && !group_mode, |d| d.bg(ui.muted))
        .hover(move |s| s.bg(ui.muted.alpha(0.7)));
    let checkbox = Icon::new(if checked {
        IconName::SquareCheck
    } else if partial {
        IconName::SquareMinus
    } else {
        IconName::Square
    })
    .size(px(16.))
    .text_color(if checked || partial {
        ui.primary
    } else {
        ui.muted_foreground
    });
    if single {
        item = item.aria_label(label.clone());
    } else if let Row::Group { path, ids, .. } = row {
        let action = select.clone();
        let id = format!("snippet-target-select-group-{path}");
        let enabled = group_mode || !ids.is_empty();
        let depth = path.split('/').count().saturating_sub(1);
        item = item
            .when(group_mode, |d| d.pl(px(10. + 16. * depth as f32)))
            .child(
                div()
                    .id(SharedString::from(id.clone()))
                    .debug_selector(move || id.clone())
                    .role(Role::Button)
                    .aria_label(m.format("selectHost.toggleGroup", &[("name", &label)]))
                    .aria_toggled(checked.into())
                    .flex_shrink_0()
                    .when(!enabled, |d| d.opacity(0.4))
                    .child(checkbox)
                    .on_click(move |_, w, cx| {
                        cx.stop_propagation();
                        if enabled {
                            action(true, w, cx);
                        }
                    })
                    .test_support(),
            );
    } else {
        item = item
            .aria_label(m.format("selectHost.toggleHost", &[("name", &label)]))
            .child(checkbox);
    }
    let title = label.clone();
    let address = detail.clone();
    let texts = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(
            div()
                .id("name")
                .truncate()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(title.clone()).build(w, cx)
                })
                .child(label),
        )
        .child(
            div()
                .id("detail")
                .truncate()
                .text_size(px(11.))
                .text_color(ui.muted_foreground)
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(address.clone()).build(w, cx)
                })
                .child(detail),
        );
    item = item.child(icon).child(texts);
    if single && checked && matches!(row, Row::Host { .. }) {
        item = item.child(
            Icon::new(IconName::Check)
                .size(px(14.))
                .text_color(ui.primary),
        );
    }
    if let Row::Group { ids, .. } = row {
        item = if group_mode {
            item.child(
                div()
                    .text_size(px(11.))
                    .text_color(ui.muted_foreground)
                    .child(m.format(
                        "vault.groups.hostsCount",
                        &[("count", &ids.len().to_string())],
                    )),
            )
        } else {
            item.child(
                Icon::new(IconName::ChevronRight)
                    .size(px(14.))
                    .text_color(ui.muted_foreground.opacity(0.60)),
            )
        };
    }
    let item = item.on_click(move |_, w, cx| select(false, w, cx)).test_support();
    if group_mode {
        div().h(px(48.)).child(item).into_any_element()
    } else {
        item.into_any_element()
    }
}

pub(super) fn render(
    p: &TargetPicker,
    selected_ids: &[String],
    selected_groups: &[String],
    paths: BTreeSet<String>,
    inventory: Vec<(&str, &HostEntry)>,
    ui: UiTokens,
    m: Messages,
    focus: FocusHandle,
    dispatch: Dispatch,
) -> AnyElement {
    let group_mode = p.kind == TargetKind::Groups;
    let single = p.kind == TargetKind::SingleHost;
    let memberships = inventory.iter().fold(
        BTreeMap::<String, Vec<String>>::new(),
        |mut map, (path, h)| {
            let mut parent = *path;
            while !parent.is_empty() {
                map.entry(parent.to_owned()).or_default().push(h.id.clone());
                parent = parent.rsplit_once('/').map_or("", |v| v.0);
            }
            map
        },
    );
    let mut memberships = memberships;
    let mut rows = Vec::new();
    let selected: BTreeSet<_> = selected_ids.iter().map(String::as_str).collect();
    let group_query = p.search.trim().to_lowercase();
    let mut ordered_paths: Vec<_> = paths.into_iter().collect();
    if group_mode {
        ordered_paths.sort_by(|a, b| compare(a, b));
    } else {
        ordered_paths.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    }
    for path in ordered_paths {
        if group_mode {
            if !path.to_lowercase().contains(&group_query) {
                continue;
            }
        } else if path.rsplit_once('/').map_or("", |v| v.0) != p.path {
            continue;
        }
        if !group_mode && rows.is_empty() {
            rows.push(Row::Section(m.text("vault.groups.title")));
        }
        let ids = memberships.remove(&path).unwrap_or_default();
        let count = ids
            .iter()
            .filter(|id| selected.contains(id.as_str()))
            .count();
        let checked = if group_mode {
            selected_groups.contains(&path)
        } else {
            !single && !ids.is_empty() && count == ids.len()
        };
        rows.push(Row::Group {
            path,
            ids,
            checked,
            partial: !group_mode && count > 0 && !checked,
        });
    }
    if !group_mode {
        let search = netcatty_domain::vault_search::VaultSearch::for_picker(&p.search);
        let mut hosts: Vec<_> = inventory
            .into_iter()
            .filter(|(path, h)| {
                (p.path.is_empty()
                    || *path == p.path
                    || path
                        .strip_prefix(p.path.as_str())
                        .is_some_and(|rest| rest.starts_with('/')))
                    && (p.tags.is_empty() || h.tags.iter().any(|tag| p.tags.contains(tag)))
                    && search.matches_fields(
                        &h.label,
                        &h.hostname,
                        Some(path),
                        &h.tags,
                        &h.username,
                        h.notes.as_deref(),
                    )
            })
            .map(|(_, h)| h)
            .collect();
        hosts.sort_by(|a, b| match p.sort {
            TargetSort::Manual | TargetSort::Group => a.vault_index.cmp(&b.vault_index),
            TargetSort::Az => compare(&a.label, &b.label),
            TargetSort::Za => compare(&b.label, &a.label),
            TargetSort::Ip => compare_host_addresses(&a.hostname, &b.hostname)
                .then_with(|| compare(&a.label, &b.label)),
            TargetSort::Newest => compare(&b.id, &a.id),
            TargetSort::Oldest => compare(&a.id, &b.id),
        });
        if !hosts.is_empty() {
            rows.push(Row::Section(m.text("vault.nav.hosts")));
        }
        rows.extend(hosts.into_iter().map(|h| Row::Host {
            host: h.clone(),
            checked: selected.contains(h.id.as_str()),
        }));
    }
    if p.scroll.item_count() != rows.len() {
        p.scroll.reset(rows.len());
    }
    if rows.is_empty() {
        p.active.set(0);
        return div()
            .flex_1()
            .py(px(48.))
            .flex()
            .justify_center()
            .text_color(ui.muted_foreground)
            .child(m.text(if group_mode {
                "snippets.targets.noGroups"
            } else {
                "selectHost.noHostsFound"
            }))
            .into_any_element();
    }
    let mut navigation = Vec::new();
    let row_to_index: Vec<_> = rows
        .iter()
        .enumerate()
        .map(|(row, item)| {
            if matches!(item, Row::Section(_)) {
                None
            } else {
                let index = navigation.len();
                navigation.push(row);
                Some(index)
            }
        })
        .collect();
    let active = p.active.get().min(navigation.len() - 1);
    p.active.set(active);
    let active_row = navigation[active];
    let rows = Rc::new(rows);
    let keys = rows.clone();
    let items = navigation;
    let keyboard = dispatch.clone();
    div()
        .id("snippet-target-scroll")
        .debug_selector(|| "snippet-target-scroll".into())
        .role(Role::ListBox)
        .aria_label(m.text(if group_mode {
            "snippets.targets.selectGroups"
        } else {
            "selectHost.title"
        }))
        .track_focus(&focus)
        .tab_index(0)
        .flex_1()
        .min_h_0()
        .w_full()
        .px(px(12.))
        .py(px(8.))
        .on_key_down(move |event, w, cx| {
            let last = items.len() - 1;
            let index = match event.keystroke.key.as_str() {
                "up" => active.saturating_sub(1),
                "down" => (active + 1).min(last),
                "home" => 0,
                "end" => last,
                "enter" | "space" | " " => {
                    if let Some(a) = keys[active_row]
                        .choose(!single && event.keystroke.key != "enter", group_mode)
                    {
                        keyboard(a, w, cx);
                    }
                    w.prevent_default();
                    cx.stop_propagation();
                    return;
                }
                _ => return,
            };
            w.prevent_default();
            cx.stop_propagation();
            keyboard(TargetAction::Focus(index, items[index]), w, cx);
        })
        .child(
            gpui_kit::list(p.scroll.clone(), move |i, _, _| {
                let choose = rows.clone();
                let dispatch = dispatch.clone();
                let nav = row_to_index[i];
                let click_focus = focus.clone();
                draw(
                    &rows[i],
                    active_row == i,
                    group_mode,
                    single,
                    ui,
                    m,
                    move |check, w, cx| {
                        if let Some(a) = choose[i].choose(check, group_mode) {
                            click_focus.focus(w, cx);
                            if let Some(index) = nav {
                                dispatch(TargetAction::Focus(index, i), w, cx);
                            }
                            dispatch(a, w, cx);
                        }
                    },
                )
            })
            .size_full(),
        )
        .into_any_element()
}
