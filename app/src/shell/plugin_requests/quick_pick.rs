use super::*;
use netcatty_ui::prelude::NcSelectOption;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    id: String,
    label: String,
    #[serde(default)]
    description: String,
}

pub(super) struct QuickPick {
    items: Vec<(NcSelectOption, String)>,
    pub visible: Vec<NcSelectOption>,
    pub checked: Option<Vec<String>>,
    saved_search: Option<(Vec<NcSelectOption>, Option<usize>)>,
    pub index: Option<usize>,
    pub scroll: ScrollHandle,
    pub focus: FocusHandle,
    _subscription: Subscription,
}

impl QuickPick {
    pub(super) fn new(
        id: uuid::Uuid,
        request: &PluginRequest,
        input: &Entity<InputState>,
        cx: &mut Context<NetcattyShell>,
    ) -> Option<Self> {
        let authentication = request.permission == "provider.authentication";
        let multiple = authentication && request.args[2]["multiple"] == true;
        // AuthenticationChallenge and ui.quickPick have different item limits.
        let (max_items, max_description) = if authentication { (64, 2048) } else { (100, 512) };
        let list = request.args[1]
            .as_array()
            .filter(|v| (1..=max_items).contains(&v.len()))?;
        let mut keys = std::collections::HashSet::new();
        let mut items = Vec::new();
        for choice in list {
            let Item {
                id,
                label,
                description,
            } = serde_json::from_value(choice.clone()).ok()?;
            if !(1..=128).contains(&id.chars().count())
                || !(1..=512).contains(&label.chars().count())
                || description.chars().count() > max_description
                || !keys.insert(id.clone())
            {
                return None;
            }
            let search = format!("{label} {description}").to_lowercase();
            let mut option = NcSelectOption::new(id, label);
            if !description.is_empty() {
                option = option.description(description);
            }
            items.push((option, search));
        }
        let subscription = cx.subscribe(input, move |shell, input, ev: &InputEvent, cx| {
            if !matches!(ev, InputEvent::Change) {
                return;
            }
            let Some(picker) = shell
                .plugin_prompts
                .front_mut()
                .filter(|p| p.id == id)
                .and_then(|p| p.quick_pick.as_mut())
            else {
                return;
            };
            if picker.reviewing() {
                return;
            }
            let query = input.read(cx).value().to_lowercase();
            let previous = picker.selected().map(|option| option.value.clone());
            picker.visible = picker
                .items
                .iter()
                .filter(|(_, haystack)| haystack.contains(&query))
                .map(|(option, _)| option.clone())
                .collect();
            // Keep the same item when filtering changes its position.
            picker.index = previous
                .and_then(|value| picker.visible.iter().position(|item| item.value == value))
                .or_else(|| (!picker.visible.is_empty()).then_some(0));
            picker.scroll.set_offset(Default::default());
            if let Some(index) = picker.index.filter(|&i| i > 0) {
                picker.scroll.scroll_to_item(index);
            }
            cx.notify();
        });
        Some(Self {
            checked: multiple.then(Vec::new),
            saved_search: None,
            visible: items.iter().map(|(item, _)| item.clone()).collect(),
            items,
            index: None,
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            _subscription: subscription,
        })
    }

    pub(super) fn answer(&self)->Option<Json>{
        if let Some(ids)=&self.checked {
            return (!ids.is_empty()).then(||json!(ids))
        }
        self.selected().map(|v|Json::String(v.value.to_string()))
    }

    pub(super) fn options(&self)->Vec<NcSelectOption> {
        let mut choices=self.visible.clone();
        if let Some(checked)=&self.checked {
            for item in &mut choices {
                let mark=if checked.iter().any(|id|id.as_str()==item.value.as_ref()){"☑"}else{"☐"};
                item.label=format!("{mark}  {}",item.label).into();
            }
        }
        choices
    }

    pub(super) fn reviewing(&self) -> bool {
        self.saved_search.is_some()
    }

    pub(super) fn toggle_review(&mut self) {
        if let Some((results, index)) = self.saved_search.take() {
            self.visible = results;
            self.index = index;
        } else if let Some(ids) = self.checked.as_ref().filter(|ids| !ids.is_empty()) {
            // Use the exact response order, even when the filter hides some IDs.
            let selected = ids
                .iter()
                .filter_map(|id| {
                    self.items
                        .iter()
                        .find(|(item, _)| item.value.as_ref() == id.as_str())
                        .map(|(item, _)| item.clone())
                })
                .collect();
            let results = std::mem::replace(&mut self.visible, selected);
            self.saved_search = Some((results, self.index));
            self.index = Some(0);
        }
        self.scroll.set_offset(Default::default());
        if let Some(index) = self.index {
            self.scroll.scroll_to_item(index);
        }
    }

    pub(super) fn choose(&mut self, value: &str) {
        let Some(row) = self.visible.iter().position(|o| o.value.as_ref() == value) else {
            return;
        };
        self.index = Some(row);
        let Some(values) = &mut self.checked else {
            return;
        };
        if let Some(index) = values.iter().position(|v| v == value) {
            values.remove(index);
            if self.reviewing() {
                self.visible.remove(row);
                self.index = self.visible.len().checked_sub(1).map(|last| row.min(last));
                if let Some(index) = self.index {
                    self.scroll.scroll_to_item(index);
                }
            }
        } else {
            values.push(value.to_owned());
        }
    }

    pub(super) fn selected(&self) -> Option<&NcSelectOption> {
        self.visible.get(self.index?)
    }

    pub(super) fn navigate(&mut self, down: bool) {
        let Some(last) = self.visible.len().checked_sub(1) else {
            return;
        };
        let next = match (self.index, down) {
            (Some(i), true) => (i + 1).min(last),
            (Some(i), false) => i.saturating_sub(1),
            (None, true) => 0,
            (None, false) => last,
        };
        self.index = Some(next);
        self.scroll.scroll_to_item(next);
    }
}
