use super::*;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub const KEY: &str = "netcatty_terminal_host_tree_toolbar_layout_v1";
const ITEMS: [(&str, &str, &str, IconName); 7] = [
    (
        "newHost",
        "host-tree-new-host",
        "terminal.layer.hostTree.newHost",
        IconName::Plus,
    ),
    (
        "search",
        "host-tree-search",
        "terminal.layer.hostTree.searchButton",
        IconName::Search,
    ),
    (
        "tags",
        "host-tree-tags",
        "terminal.layer.hostTree.tagsButton",
        IconName::Tag,
    ),
    (
        "localShell",
        "host-tree-local-shell",
        "terminal.layer.hostTree.localShell",
        IconName::Terminal,
    ),
    (
        "newGroup",
        "sidebar-new-group",
        "terminal.layer.hostTree.newGroup",
        IconName::Folder,
    ),
    (
        "expandAll",
        "sidebar-expand-all",
        "vault.tree.expandAll",
        IconName::Expand,
    ),
    (
        "collapseAll",
        "sidebar-collapse-all",
        "vault.tree.collapseAll",
        IconName::Minimize2,
    ),
];
pub use crate::chrome::toolbar_customization::{Change, Placement};
#[derive(Clone)]
pub struct Layout {
    order: Vec<usize>,
    placement: [Placement; 7],
}
impl Default for Layout {
    fn default() -> Self {
        Self {
            order: (0..7).collect(),
            placement: [
                Placement::Show,
                Placement::Show,
                Placement::Show,
                Placement::Show,
                Placement::Collapse,
                Placement::Collapse,
                Placement::Collapse,
            ],
        }
    }
}
impl Layout {
    pub fn load(raw: &Value) -> Self {
        let mut layout = Self::default();
        let mut order = Vec::new();
        // normalizeToolbarItemLayout ignores placement-only records.
        let Some(items) = raw.as_array().or_else(|| raw["order"].as_array()) else {
            return layout;
        };
        for id in items.iter().filter_map(Value::as_str) {
            if let Some(i) = ITEMS.iter().position(|v| v.0 == id) {
                if !order.contains(&i) {
                    order.push(i);
                }
            }
        }
        for (i, (id, ..)) in ITEMS.iter().enumerate() {
            if !order.contains(&i) {
                order.push(i);
            }
            if let Some(value) = raw["placement"][id].as_str() {
                layout.placement[i] = match value {
                    "hide" => Placement::Hide,
                    "collapse" => Placement::Collapse,
                    "show" => Placement::Show,
                    _ => layout.placement[i],
                };
            }
        }
        layout.order = order;
        layout.ensure_reachable();
        layout
    }
    fn ensure_reachable(&mut self) {
        if self.placement.iter().all(|p| *p == Placement::Hide) {
            self.placement[0] = Placement::Show;
        }
    }
    pub fn apply(&mut self, change: Change) {
        match change {
            Change::Reset => *self = Self::default(),
            Change::Set(id, p) => {
                if let Some(i) = ITEMS.iter().position(|v| v.0 == id) {
                    self.placement[i] = p;
                }
                self.ensure_reachable();
            }
            Change::Move(id, later) => {
                if let Some(i) = self.order.iter().position(|idx| ITEMS[*idx].0 == id) {
                    let other = if later {
                        i.saturating_add(1)
                    } else {
                        i.saturating_sub(1)
                    };
                    if other < self.order.len() {
                        self.order.swap(i, other);
                    }
                }
            }
        }
    }
    pub fn value(&self) -> Value {
        let order = self.order.iter().map(|&i| ITEMS[i].0).collect::<Vec<_>>();
        let placement = ITEMS
            .iter()
            .enumerate()
            .map(|(i, it)| (it.0, self.placement[i].id()))
            .collect::<BTreeMap<_, _>>();
        json!({"order":order,"placement":placement})
    }
}
fn run<V: 'static>(
    i: usize,
    view: &mut V,
    w: &mut Window,
    cx: &mut Context<V>,
    f: &impl Fn(&mut V, ToolbarAction, &mut Window, &mut Context<V>),
) {
    let owner = w.window_handle().window_id();
    WindowState::<HostTreeUiState>::get_mut(owner, cx).more_open = false;
    match ITEMS[i].0 {
        "search" => HostTreeUiState::toggle_search(w, cx),
        "tags" => HostTreeUiState::toggle_tag_filter(w, cx),
        "newGroup" => {
            *WindowState::<HostTreeUiState>::get_mut(owner, cx) = HostTreeUiState::default();
            UiInputRegistry::set_value(HOST_TREE_SEARCH_INPUT_KEY, "", w, cx);
            f(view, ToolbarAction::NewGroup, w, cx);
        }
        "newHost" => f(view, ToolbarAction::NewHost, w, cx),
        "localShell" => f(view, ToolbarAction::LocalShell, w, cx),
        "expandAll" => f(view, ToolbarAction::Expand, w, cx),
        "collapseAll" => f(view, ToolbarAction::Collapse, w, cx),
        _ => {}
    }
}
fn close(w: &mut Window, cx: &mut App) {
    if let Some(s) = WindowState::<HostTreeUiState>::get_existing_mut(w.window_handle().window_id(), cx) {
        s.more_open = false;
        s.customize = None;
        s.subitem = None;
    }
    cx.refresh_windows();
}
pub(super) fn render<V: 'static>(input_owner: gpui_kit::WindowId,
    tokens: &NetcattyTokens,
    state: &HostTreeUiState,
    layout: &Layout,
    can_expand_collapse: bool,
    f: impl Fn(&mut V, ToolbarAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let m = crate::chrome::i18n::Messages::current(cx);
    let ui = to_ui_tokens(tokens);
    let button = |id, icon, active| {
        render_toolbar_icon_btn(
            id,
            icon,
            active,
            tokens.host_tree_muted,
            tokens.host_tree_fg,
        )
    };
    let mut actions = div()
        .id("sidebar-toolbar-actions")
        .debug_selector(|| "sidebar-toolbar-actions".into())
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(4.))
        .overflow_hidden()
        .on_mouse_down(MouseButton::Right, |e, w, cx| {
            w.prevent_default();
            cx.stop_propagation();
            let s = WindowState::<HostTreeUiState>::get_mut(w.window_handle().window_id(), cx);
            s.more_open = false;
            s.customize = Some(e.position);
            s.subitem = None;
            cx.refresh_windows();
        });
    let mut overflow = Vec::new();
    for &i in &layout.order {
        let (id, selector, label, icon) = ITEMS[i];
        let handler = f.clone();
        let active = match id {
            "search" => {
                state.search_open
                    || !UiInputRegistry::value(input_owner, HOST_TREE_SEARCH_INPUT_KEY, cx)
                        .trim()
                        .is_empty()
            }
            "tags" => state.tag_filter_open || !state.selected_tags.is_empty(),
            _ => false,
        };
        let label = m.text(label);
        let disabled = !can_expand_collapse && matches!(id, "expandAll" | "collapseAll");
        match layout.placement[i] {
            Placement::Show => {
                actions = actions.child(
                    button(selector, icon, active)
                        .role(Role::Button)
                        .aria_label(label)
                        .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(label).build(w, cx))
                        .when(disabled, |b| b.opacity(0.5).cursor_not_allowed())
                        .when(!disabled, |b| b.on_click(cx.listener(move |v, _, w, cx| run(i, v, w, cx, &handler)))),
                );
            }
            Placement::Collapse => overflow.push(
                NcContextMenuEntry::item(selector, label)
                    .with_icon(icon)
                    .disabled(disabled)
                    .on_click(cx.listener(move |v, _, w, cx| run(i, v, w, cx, &handler))),
            ),
            Placement::Hide => {}
        }
    }
    let trigger = netcatty_ui::overlay::MenuTriggerBounds::default();
    if !overflow.is_empty() {
        let more_label = m.text("terminal.toolbar.more");
        actions = actions.child(
            button(
                "host-tree-more",
                IconName::Ellipsis,
                state.more_open,
            )
            .role(Role::Button).aria_label(more_label)
            .tooltip(move |w,cx| netcatty_ui::controls::text_tooltip(more_label).build(w,cx))
            .relative().child(trigger.marker())
            .on_click(|_, w, cx| HostTreeUiState::toggle_more(w, cx)),
        );
    }
    let collapse = f.clone();
    let close_label = m.text("terminal.layer.hostTree.collapse");
    let mut bar = div()
        .id("terminal-host-tree-toolbar")
        .relative()
        .w_full()
        .h(px(HOST_TREE_TOOLBAR_HEIGHT))
        .flex_shrink_0()
        .px(px(6.))
        .border_b_1()
        .border_color(tokens.host_tree_separator)
        .bg(tokens.host_tree_bg)
        .flex()
        .items_center()
        .gap(px(2.))
        .child(actions)
        .child(
            button("host-tree-collapse", IconName::X, false)
                .mr(px(2.)).role(Role::Button).aria_label(close_label)
                .tooltip(move |w,cx| netcatty_ui::controls::text_tooltip(close_label).build(w,cx))
                .on_click(cx.listener(move |v, _, w, cx| collapse(v, ToolbarAction::Close, w, cx))),
        );
    if state.more_open && !overflow.is_empty() {
        bar =
            bar.child(
                deferred(div().absolute().top(px(HOST_TREE_TOOLBAR_HEIGHT)).left(px(6.)).child(
                    NcContextMenu::new("sidebar-toolbar-menu", overflow, &ui).trigger(&trigger).on_close(close),
                ))
                .with_priority(netcatty_ui::overlay::Z_CONTEXT_MENU),
            );
    }
    if let Some(pos) = state.customize {
        let items: Vec<_> = layout.order.iter().map(|&i| {
            let (id, _, key, icon) = ITEMS[i];
            (id, m.text(key).into(), icon, layout.placement[i], false)
        }).collect();
        let entries = crate::chrome::toolbar_customization::entries(
            &items, state.subitem,
            move |item, _, cx| {
                let s = WindowState::<HostTreeUiState>::get_mut(input_owner, cx);
                if s.subitem != item {
                    s.subitem = item;
                    cx.refresh_windows();
                }
            },
            |_, w, cx| close(w, cx), move |v, change, w, cx| f(v, ToolbarAction::Customize(change), w, cx), cx,
        );
        bar = bar.child(crate::chrome::toolbar_customization::popup(
            pos, NcContextMenu::new("sidebar-toolbar-customize", entries, &ui).on_close(close),
        ));
    }
    bar.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn host_tree_toolbar_normalizes_and_persists_reachable_actions() {
        let default = Layout::default().value();
        assert_eq!(Layout::load(&json!({"placement":{"search":"hide"}})).value(), default);
        let mut layout = Layout::load(&json!(["tags","gone","tags","localShell",0]));
        assert_eq!(layout.value()["order"], json!(["tags","localShell","newHost","search","newGroup","expandAll","collapseAll"]));
        layout.apply(Change::Move("collapseAll", false));
        layout.apply(Change::Move("expandAll", true));
        assert_eq!(layout.value()["order"][5], "collapseAll");
        for (id, ..) in ITEMS {
            layout.apply(Change::Set(id, Placement::Hide));
        }
        let saved = layout.value();
        assert_eq!(saved["placement"]["newHost"], "show");
        assert_eq!(saved["placement"]["tags"], "hide");
        let mut reopened = Layout::load(&saved);
        assert_eq!(reopened.value(), saved);
        reopened.apply(Change::Reset);
        assert_eq!(reopened.value(), default);
    }
}
