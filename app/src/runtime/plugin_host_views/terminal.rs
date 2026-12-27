//! Bind plugin view mounts to live terminal panes. Neither session nor tab IDs
//! cross the plugin boundary. Every mount gets an opaque, non-recycled ID.
use super::*;
use crate::chrome::plugins::{
    contribution_hosts::ActivePluginContributionView, PluginViewBadgeDisplay,
};
use crate::chrome::side_panel::{SidePanelAction, SidePanelPluginPage, SidePanelState};
use gpui_kit::BorrowAppContext;
use netcatty_domain::side_panel::{collect_side_panel_panes, SidePanelNode, SidePanelTool};
use serde_json::Value;

#[derive(Default)]
pub(crate) struct Catalog {
    pub views: Vec<ActivePluginContributionView>,
    pub badges: HashMap<String, PluginViewBadgeDisplay>,
    dirty: bool,
}

pub(super) struct Slot {
    tab: String,
    session: String,
    pub view_id: String,
    pub visible: bool,
}

impl Catalog {
    pub(super) fn update(&mut self, contributions: &[HostViewContribution]) {
        let mut entries: Vec<_> = contributions
            .iter()
            .filter(|v| v.location == "terminal-sidebar")
            .collect();
        entries.sort_by(|a, b| a.order.total_cmp(&b.order).then(a.view_id.cmp(&b.view_id)));
        let mut seen = std::collections::HashSet::new();
        let views: Vec<_> = entries
            .into_iter()
            .filter(|v| seen.insert(v.view_id.as_str()))
            .map(|v| ActivePluginContributionView {
                plugin_id: v.plugin_id.clone(),
                plugin_display_name: v.plugin_name.clone(),
                plugin_version: v.version.clone(),
                view_id: v.view_id.clone(),
                title: v.title.clone(),
                icon: (!v.icon.is_empty()).then(|| v.icon.clone()),
            })
            .collect();
        self.badges.retain(|id, badge| {
            views.iter().any(|v| {
                &v.view_id == id
                    && v.plugin_id == badge.plugin_id
                    && self.views.iter().any(|old| {
                        old.view_id == v.view_id && old.plugin_version == v.plugin_version
                    })
            })
        });
        self.dirty |= !views.is_empty() || !self.views.is_empty();
        self.views = views;
    }

    fn project(&mut self, state: &mut SidePanelState) {
        if !std::mem::take(&mut self.dirty) {
            return;
        }
        let pages: Vec<_> = self
            .views
            .iter()
            .map(|v| SidePanelPluginPage {
                tool: SidePanelTool::PluginView(format!("plugin-view:{}", v.view_id)),
                plugin_id: v.plugin_id.clone(),
                view_id: v.view_id.clone(),
                plugin_name: v.plugin_display_name.clone(),
                title: v.title.clone(),
            })
            .collect();
        let tools: Vec<_> = pages.iter().map(|p| p.tool.clone()).collect();
        state.plugin_pages = pages;
        state.tab_layout.sync_plugin_tools(&tools);
        let mut withdraw = Vec::new();
        for (tab, layout) in &state.tab_layouts {
            for (id, tool) in collect_side_panel_panes(&layout.root) {
                if matches!(tool, SidePanelTool::PluginView(_)) && !tools.contains(tool) {
                    withdraw.push(SidePanelAction::WithdrawPluginPane {
                        tab_id: tab.clone(),
                        pane_id: id.to_owned(),
                        tool: tool.clone(),
                    });
                }
            }
        }
        for action in withdraw {
            state.apply(action);
        }
        state
            .tab_last_tool
            .retain(|_, t| !matches!(t, SidePanelTool::PluginView(_)) || tools.contains(t));
    }
}

pub(crate) fn catalog(cx: &App) -> Option<&Catalog> {
    let registry = cx.try_global::<HostViewRegistry>()?;
    (!registry.locked && !registry.terminal.views.is_empty()).then_some(&registry.terminal)
}

pub(crate) fn update_badge(id: &str, value: Option<PluginViewBadgeDisplay>, cx: &mut App) {
    let badges = &mut cx.global_mut::<HostViewRegistry>().terminal.badges;
    if badges.get(id) == value.as_ref() {
        return;
    }
    if let Some(badge) = value {
        badges.insert(id.into(), badge);
    } else {
        badges.remove(id);
    }
    cx.refresh_windows();
}

fn pane<'a>(node: &'a SidePanelNode, view: &str) -> Option<&'a str> {
    match node {
        SidePanelNode::Pane {
            id,
            tool: SidePanelTool::PluginView(t),
        } if t.strip_prefix("plugin-view:") == Some(view) => Some(id.as_str()),
        SidePanelNode::Pane { .. } => None,
        SidePanelNode::Split { children, .. } => children.iter().find_map(|node| pane(node, view)),
    }
}

/// Hidden tabs use the same bounded parking and image eviction as vault pages.
/// Removing a pane, session, tab or contribution drops the mount immediately.
pub(crate) fn sync(
    state: &mut SidePanelState,
    active_tab: &str,
    session_alive: impl Fn(&str, &str, &App) -> bool,
    cx: &mut App,
) {
    if !cx.has_global::<HostViewRegistry>() {
        return;
    }
    let registry = cx.global_mut::<HostViewRegistry>();
    registry.terminal.project(state);
    if registry.views.is_empty() {
        return;
    }
    let focused = state
        .live_store
        .snapshot_for_tab(active_tab, true)
        .and_then(|s| s.focused_session_id.as_deref());
    let magnified = state.magnified_pane_for_active_tab();
    cx.update_global::<HostViewRegistry, _>(|registry, cx| {
        registry.views.retain(|_, view| {
            let Some(slot) = &mut view.terminal else {
                return true;
            };
            let Some(pane) = state
                .tab_layouts
                .get(&slot.tab)
                .and_then(|layout| pane(&layout.root, &slot.view_id))
            else {
                return false;
            };
            slot.visible = state.open
                && active_tab == slot.tab
                && focused == Some(&slot.session)
                && magnified.is_none_or(|m| pane == m.pane_id);
            session_alive(&slot.tab, &slot.session, cx)
        });
    });
}

pub(crate) fn key(tab: &str, session: &str, view: &str) -> String {
    format!(
        "terminal-sidebar:{}:{tab}:{}:{session}:{view}",
        tab.len(),
        session.len()
    )
}

pub(crate) fn ensure(
    page: &SidePanelPluginPage,
    tab: &str,
    session: &str,
    params: Value,
    cx: &mut App,
) -> Option<String> {
    let registry = cx.try_global::<HostViewRegistry>()?;
    if registry.locked
        || !registry
            .terminal
            .views
            .iter()
            .any(|v| v.view_id == page.view_id && v.plugin_id == page.plugin_id)
    {
        return None;
    }
    let key = key(tab, session, &page.view_id);
    if !registry.views.contains_key(&key) {
        ensure_slot(
            &page.plugin_id,
            &page.view_id,
            key.clone(),
            uuid::Uuid::new_v4().to_string(),
            Some(Slot {
                tab: tab.into(),
                session: session.into(),
                view_id: page.view_id.clone(),
                visible: true,
            }),
            params,
            cx,
        );
    }
    Some(key)
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn plugin_view_sorting() {
    let view = |id: &str, order: f64| HostViewContribution {
        plugin_id: "p".into(),
        plugin_name: "Example".into(),
        version: "1.0.0".into(),
        view_id: id.into(),
        title: id.into(),
        icon: String::new(),
        location: "terminal-sidebar".into(),
        order,
    };
    let mut catalog = Catalog::default();
    catalog.update(&[
        view("z-view", 1.8),
        view("a-view", 1.8),
        view("first", 1.5),
        view("first", 2.),
    ]);
    let views = catalog.views;
    assert_eq!(views.len(), 3);
    assert_eq!(views[0].view_id, "first");
    assert_eq!(views[1].view_id, "a-view");
    assert_eq!(views[2].view_id, "z-view");
}
