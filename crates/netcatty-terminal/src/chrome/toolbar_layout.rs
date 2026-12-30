use super::TerminalToolbarItem::{self as Item, *};
use serde_json::{json, Value};

const ITEMS: &[Item] = &[
    Highlight,
    Sftp,
    Browser,
    YmodemSend,
    YmodemReceive,
    Compose,
    Search,
    SessionLog,
    OpenSessionLog,
    Scripts,
    History,
    ConfigureOsc7,
    Theme,
    Recording,
    Encoding,
    SidePanel,
];

fn id(item: Item) -> &'static str {
    match item {
        Highlight => "highlight",
        Sftp => "sftp",
        Browser => "browser",
        YmodemSend => "ymodemSend",
        YmodemReceive => "ymodemReceive",
        Compose => "compose",
        Search => "search",
        SessionLog => "sessionLog",
        OpenSessionLog => "openSessionLog",
        Scripts => "scripts",
        History => "history",
        ConfigureOsc7 => "configureOsc7",
        Theme => "terminalSettings",
        Recording => "recording",
        Encoding => "encoding",
        SidePanel => "sidePanel", // Native-only extension.
        _ => unreachable!("fixed toolbar action"),
    }
}

/// Preserve hidden positions too, so restoring a button never changes its rank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalToolbarLayout {
    pub shown: Vec<Item>,
    pub collapsed: Vec<Item>,
    pub(crate) order: Vec<Item>,
}

impl Default for TerminalToolbarLayout {
    fn default() -> Self {
        Self::load(&Value::Null)
    }
}

impl TerminalToolbarLayout {
    pub fn customizable_items() -> &'static [Item] {
        ITEMS
    }

    pub fn load(raw: &Value) -> Self {
        let ids = raw.as_array().or_else(|| raw["order"].as_array());
        let mut order = Vec::new();
        for value in ids.into_iter().flatten() {
            if let Some(&item) = ITEMS.iter().find(|&&i| value.as_str() == Some(id(i))) {
                if !order.contains(&item) {
                    order.push(item);
                }
            }
        }
        for &item in ITEMS {
            if !order.contains(&item) {
                order.push(item);
            }
        }
        let mut layout = Self {
            shown: vec![],
            collapsed: vec![],
            order,
        };
        for &item in &layout.order {
            let placement = ids.and_then(|_| raw.get("placement")?.get(id(item))?.as_str());
            match placement {
                Some("hide") if item != Search => (),
                Some("show") => layout.shown.push(item),
                Some("collapse") if item != Highlight => layout.collapsed.push(item),
                _ if matches!(
                    item,
                    OpenSessionLog
                        | History
                        | ConfigureOsc7
                        | Theme
                        | Recording
                        | Encoding
                        | SidePanel
                ) =>
                {
                    layout.collapsed.push(item)
                }
                _ => layout.shown.push(item),
            }
        }
        layout
    }

    pub fn to_wire(&self) -> Value {
        let mut placement = json!({});
        for &item in &self.order {
            placement[id(item)] = Value::from(self.placement(item));
        }
        json!({"order":self.order.iter().copied().map(id).collect::<Vec<_>>(),"placement":placement})
    }

    pub fn is_shown(&self, item: Item) -> bool {
        self.shown.contains(&item)
    }

    pub(crate) fn placement(&self, item: Item) -> &'static str {
        if self.is_shown(item) {
            "show"
        } else if self.collapsed.contains(&item) {
            "collapse"
        } else {
            "hide"
        }
    }

    pub fn toggle_item(&mut self, item: Item) -> bool {
        let next = match (item, self.is_shown(item)) {
            (Search, _) | (_, false) => "show",
            (Highlight, true) => "hide",
            (_, true) => "collapse",
        };
        self.set_placement(item, next);
        self.is_shown(item)
    }

    pub(crate) fn set_placement(&mut self, item: Item, placement: &str) {
        if !self.order.contains(&item)
            || (item == Search && placement == "hide")
            || (item == Highlight && placement == "collapse")
        {
            return;
        }
        self.shown.retain(|&i| i != item);
        self.collapsed.retain(|&i| i != item);
        match placement {
            "collapse" => self.collapsed.push(item),
            "hide" => {}
            _ => self.shown.push(item),
        }
        self.sort();
    }

    pub(crate) fn cycle(&mut self, item: Item) {
        let next = match (item, self.placement(item)) {
            (Highlight, "show") => "hide",
            (_, "show") => "collapse",
            (Search, _) | (_, "hide") => "show",
            _ => "hide",
        };
        self.set_placement(item, next);
    }

    pub(crate) fn swap(&mut self, a: Item, b: Item) {
        if let (Some(i), Some(j)) = (
            self.order.iter().position(|&i| i == a),
            self.order.iter().position(|&i| i == b),
        ) {
            self.order.swap(i, j);
            self.sort();
        }
    }

    fn sort(&mut self) {
        for list in [&mut self.shown, &mut self.collapsed] {
            list.sort_by_key(|i| self.order.iter().position(|j| i == j));
        }
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolbar_honors_legacy_host_id_capabilities() {
        use crate::chrome::toolbar_item_available_for_host as available;
        for item in [Sftp, ConfigureOsc7, History] {
            assert!(!available(item, "", Some("serial-legacy")));
        }
        assert!(available(YmodemSend, "", Some("serial-legacy")));
        assert!(available(Encoding, "", Some("serial-legacy")));
        assert!(!available(Encoding, "", Some("local-legacy")));
        assert!(!available(History, "", Some("local-legacy")));
        assert!(available(Encoding, "ssh", Some("loopback")));
    }

    #[test]
    fn placements_enforce_highlight_and_search_limits_and_skip_unavailable_controls() {
        use crate::chrome::toolbar_item_available_for_host as available;
        for protocol in ["local", "serial", "telnet", "plugin:local"] {
            assert!(!available(ConfigureOsc7, protocol, None));
        }
        let mut layout = TerminalToolbarLayout::load(
            &json!({"order":["highlight","search"],"placement":{"highlight":"collapse","search":"hide"}}),
        );
        assert_eq!(layout.placement(Highlight), "show");
        assert_eq!(layout.placement(Search), "show");
        layout.set_placement(Highlight, "hide");
        layout.set_placement(Highlight, "collapse");
        assert_eq!(layout.placement(Highlight), "hide");
        layout.set_placement(Search, "collapse");
        layout.set_placement(Search, "hide");
        assert_eq!(layout.placement(Search), "collapse");
    }

    #[test]
    fn toolbar_migrates_order_only_and_partial_placements_without_losing_hidden_positions() {
        let legacy =
            TerminalToolbarLayout::load(&json!(["history", "scripts", true, "history", "removed"]));
        assert_eq!(&legacy.order[..3], &[History, Scripts, Highlight]);
        assert_eq!(legacy.placement(History), "collapse");
        assert_eq!(legacy.order.len(), ITEMS.len());
        assert_eq!(
            TerminalToolbarLayout::load(&json!({"placement":{"scripts":"hide"}})),
            TerminalToolbarLayout::default()
        );

        let mut layout = TerminalToolbarLayout::load(&json!({
            "order":["search","browser","sessionLog","terminalSettings","recording"],
            "placement":{"search":"hide","browser":"hide","terminalSettings":"show","recording":"other"}
        }));
        assert_eq!(&layout.shown[..3], &[Search, SessionLog, Theme]);
        assert_eq!(layout.placement(Recording), "collapse");
        layout.cycle(Search);
        assert_eq!(layout.placement(Search), "collapse");
        layout.cycle(Search);
        assert!(layout.is_shown(Search));
        layout.swap(Search, SessionLog);
        layout.cycle(Browser);
        assert_eq!(&layout.shown[..3], &[SessionLog, Browser, Search]);
        layout.cycle(Browser);
        layout.cycle(Browser);
        assert_eq!(layout.placement(Browser), "hide");
        assert_eq!(TerminalToolbarLayout::load(&layout.to_wire()), layout);
        layout.reset();
        assert_eq!(layout, TerminalToolbarLayout::default());
    }
}
