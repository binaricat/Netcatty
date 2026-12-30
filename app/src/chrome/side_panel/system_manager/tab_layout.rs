//! The saved order covers every system section. A host only filters what is available now.
use super::*;
use crate::chrome::i18n::Messages;
use crate::chrome::toolbar_customization::{self as customize, Change, Placement};
use netcatty_ui::prelude::NcContextMenu;
use serde_json::{json, Value};
use SystemManagerTab as Tab;

pub(crate) const KEY: &str = "netcatty_system_manager_tab_layout_v1";

pub(super) fn label(tab: Tab, messages: Messages) -> &'static str {
    messages.text(match tab {
        Tab::Overview => "systemManager.tabs.overview",
        Tab::Processes => "systemManager.tabs.processes",
        Tab::Ports => "systemManager.tabs.ports",
        Tab::Services => "systemManager.tabs.services",
        Tab::Tmux => "systemManager.tabs.tmux",
        Tab::Docker => "systemManager.tabs.docker",
        Tab::Gpu => "systemManager.tabs.gpu",
    })
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Layout(Vec<(Tab, Placement)>);
impl Layout {
    fn load(raw: &Value) -> Self {
        let order = raw.as_array().or_else(|| raw["order"].as_array());
        let mut items = Vec::with_capacity(Tab::ALL.len());
        for key in order
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .chain(Tab::ALL.iter().map(|t| t.id()))
        {
            let Some(&tab) = Tab::ALL.iter().find(|t| t.id() == key) else {
                continue;
            };
            if items.iter().any(|&(id, _)| id == tab) {
                continue;
            }
            let p = match order.and_then(|_| raw["placement"][key].as_str()) {
                Some("hide") if tab != Tab::Overview => Placement::Hide,
                Some("collapse") => Placement::Collapse,
                _ => Placement::Show,
            };
            items.push((tab, p));
        }
        Self(items)
    }

    pub(super) fn available(state: &SystemManagerPanelState) -> Self {
        let available = visible_system_tabs(state);
        let mut layout = Self::load(&state.tab_layout);
        layout.0.retain(|(tab, _)| available.contains(tab));
        layout
    }

    pub(super) fn partition(&self) -> (Vec<Tab>, Vec<Tab>) {
        let mut shown = Vec::new();
        let mut collapsed = Vec::new();
        for &(tab, p) in &self.0 {
            match p {
                Placement::Show => shown.push(tab),
                Placement::Collapse => collapsed.push(tab),
                Placement::Hide => {}
            }
        }
        (shown, collapsed)
    }

    fn change(mut self, change: Change, available: &Self) -> Value {
        match change {
            Change::Set(id, p) => {
                if let Some((tab, place)) = self.0.iter_mut().find(|(tab, _)| tab.id() == id) {
                    if *tab != Tab::Overview || p != Placement::Hide {
                        *place = p;
                    }
                }
            }
            Change::Move(id, later) => {
                let positions: Vec<_> = self
                    .0
                    .iter()
                    .enumerate()
                    .filter_map(|(i, (tab, _))| {
                        available.0.iter().any(|(t, _)| t == tab).then_some(i)
                    })
                    .collect();
                if let Some(i) = positions.iter().position(|&j| self.0[j].0.id() == id) {
                    if let Some(&j) = i
                        .checked_add_signed(if later { 1 } else { -1 })
                        .and_then(|n| positions.get(n))
                    {
                        self.0.swap(positions[i], j);
                    }
                }
            }
            Change::Reset => self = Self::load(&Value::Null),
        }
        let mut placement = json!({});
        let mut order = Vec::new();
        for (tab, p) in self.0 {
            order.push(tab.id());
            placement[tab.id()] = p.id().into();
        }
        json!({"order":order,"placement":placement})
    }
}

impl crate::chrome::side_panel::state::SidePanelState {
    /// Resolve host availability separately from user intent. A temporarily absent section
    /// returns after probing. Explicit hiding or another click cancels that pending choice.
    pub(crate) fn reconcile_system_tab(&mut self) -> bool {
        let wanted = self
            .system
            .tab_awaiting_capability
            .unwrap_or(self.system.active_tab);
        let layout = Layout::available(&self.system);
        let (shown, collapsed) = layout.partition();
        let resolved = if shown.contains(&wanted) || collapsed.contains(&wanted) {
            wanted
        } else {
            shown
                .first()
                .or_else(|| collapsed.first())
                .copied()
                .unwrap_or(Tab::Overview)
        };
        let changed = self.system.active_tab != resolved;
        if changed {
            self.apply(SidePanelAction::SystemSelectTab(resolved));
        }
        self.system.tab_awaiting_capability = (resolved != wanted
            && !Layout::load(&self.system.tab_layout)
                .0
                .contains(&(wanted, Placement::Hide)))
        .then_some(wanted);
        changed
    }
}

pub(super) fn customize_menu(
    tokens: &NetcattyTokens,
    state: &SystemManagerPanelState,
    available: Layout,
    dispatch: SidePanelDispatcher,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let (pos, selected) = state.tab_customize?;
    let messages = Messages::current(cx);
    let items: Vec<_> = available
        .0
        .iter()
        .map(|&(t, p)| {
            (
                t.id(),
                label(t, messages).into(),
                t.icon(),
                p,
                t == Tab::Overview,
            )
        })
        .collect();
    let close = dispatch.clone();
    let select = dispatch.clone();
    let update = dispatch.clone();
    let layout = Layout::load(&state.tab_layout);
    let owner = window.use_keyed_state("system-tab-customization", cx, |_, _| ());
    let entries = owner.update(cx, |_, cx| {
        customize::entries(
            &items,
            selected,
            move |n, w, cx| {
                if n != selected {
                    select(SidePanelAction::SystemCustomizeTabs(Some((pos, n))), w, cx);
                }
            },
            move |_, w, cx| close(SidePanelAction::SystemCustomizeTabs(None), w, cx),
            move |_, change, w, cx| {
                update(
                    SidePanelAction::SystemSetTabLayout(layout.clone().change(change, &available)),
                    w,
                    cx,
                )
            },
            cx,
        )
    });
    let menu = NcContextMenu::new("sp-sys-customize", entries, &to_ui_tokens(tokens))
        .on_close(move |w, cx| dispatch(SidePanelAction::SystemCustomizeTabs(None), w, cx));
    Some(customize::popup(pos, menu))
}

#[cfg(test)]
mod system_tab_layout_tests {
    use super::*;
    use crate::chrome::side_panel::state::SidePanelState;
    use Placement::*;
    use Tab::*;

    #[::core::prelude::v1::test]
    fn canonicalizes_order_and_preserves_overview() {
        let raw = json!({"order":["tmux",42,"tmux","missing","gpu","processes"],"placement":{
            "gpu":"collapse","tmux":"bogus","overview":"hide","processes":"hide"
        }});
        let layout = Layout::load(&raw);
        assert_eq!(
            layout.partition(),
            (vec![Tmux, Overview, Ports, Services, Docker], vec![Gpu])
        );
        assert_eq!(layout.0.len(), 7);
        assert_eq!(
            layout
                .clone()
                .change(Change::Set("overview", Hide), &layout)["placement"]["overview"],
            "show"
        );
        assert_eq!(
            Layout::load(&json!(["ports", "docker"])).partition().0[..2],
            [Ports, Docker]
        );
        assert_eq!(
            Layout::load(&json!({"placement":{"ports":"hide"}})),
            Layout::load(&Value::Null)
        );
        assert_eq!(
            Layout::load(&layout.clone().change(Change::Reset, &layout))
                .partition()
                .0,
            Tab::ALL
        );
    }

    #[::core::prelude::v1::test]
    fn skips_unavailable_neighbors_and_restores_their_placement() {
        let mut state = SystemManagerPanelState::default();
        state.tab_layout = json!({"order":["processes","gpu","overview"],"placement":{"gpu":"collapse","processes":"hide"}});
        let available = Layout::available(&state);
        assert_eq!(available.0, vec![(Processes, Hide), (Overview, Show)]);
        let moved =
            Layout::load(&state.tab_layout).change(Change::Move("overview", false), &available);
        assert_eq!(moved["order"][1], "gpu");
        assert_eq!(moved["order"][0], "overview");
        assert_eq!(moved["placement"]["gpu"], "collapse");
        state.tab_layout = moved;
        state.capabilities = Some(
            netcatty_transport::system_manager::ExtendedSystemCapabilities {
                has_nvidia_smi: true,
                ..Default::default()
            },
        );
        assert_eq!(Layout::available(&state).partition().1, vec![Gpu]);
    }

    #[::core::prelude::v1::test]
    fn temporary_probe_loss_preserves_intent_but_manual_selection_supersedes_it() {
        let mut side = SidePanelState::new();
        side.system.active_tab = Ports;
        assert!(side.reconcile_system_tab());
        assert_eq!(side.system.active_tab, Overview);
        let caps = netcatty_transport::system_manager::ExtendedSystemCapabilities {
            has_ss: true,
            ..Default::default()
        };
        side.system.capabilities = Some(caps.clone());
        assert!(side.reconcile_system_tab());
        assert_eq!(side.system.active_tab, Ports);
        side.system.capabilities = None;
        assert!(side.reconcile_system_tab());
        side.apply(SidePanelAction::SystemSelectTab(Processes));
        side.system.capabilities = Some(caps);
        assert!(!side.reconcile_system_tab());
        assert_eq!(side.system.active_tab, Processes);
    }

    #[::core::prelude::v1::test]
    fn hidden_or_missing_active_prefers_shown_then_collapsed() {
        let mut side = SidePanelState::new();
        side.system.active_tab = Ports;
        side.apply(SidePanelAction::SystemSetTabLayout(
            json!({"order":["overview","processes"],"placement":{"overview":"collapse"}}),
        ));
        assert_eq!(side.system.active_tab, Processes);
        side.apply(SidePanelAction::SystemSelectTab(Processes));
        side.apply(SidePanelAction::SystemSetTabLayout(json!({"order":["overview","processes"],"placement":{"overview":"collapse","processes":"collapse"}})));
        assert_eq!(side.system.active_tab, Processes);
        side.apply(SidePanelAction::SystemSetTabLayout(
            json!({"order":[],"placement":{"overview":"collapse","processes":"hide"}}),
        ));
        assert_eq!(side.system.active_tab, Overview);
    }
}
