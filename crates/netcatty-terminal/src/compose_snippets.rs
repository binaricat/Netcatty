use crate::{resolve_compose_bar_default_seed_ids, ComposeSnippet, ComposeState};
use gpui_kit::Global;
use std::{
    collections::{BTreeMap, HashSet},
    rc::Rc,
};

pub type Values = BTreeMap<String, String>;
pub type VariableCache = BTreeMap<String, Values>;

pub fn normalize_pinned_snippet_ids(ids: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    ids.into_iter()
        .filter(|id| !id.is_empty() && seen.insert(id.clone()))
        .collect()
}

pub enum PreferenceChange<'a> {
    Pins(&'a [String]),
    Variables(&'a str, &'a Values),
}
#[derive(Clone, Default, PartialEq, Eq)]
pub struct RunOptions {
    pub shortkey: Option<String>,
    pub target_ids: Vec<String>,
    pub target_groups: Option<Vec<String>>,
    pub all_hosts: bool,
    pub no_auto_run: bool,
    pub line_delay: bool,
    pub automation: bool,
}
impl RunOptions {
    pub fn visible_on_host(&self, host: Option<&str>, group: Option<&str>) -> bool {
        netcatty_domain::snippet_targets::can_run_in_terminal(host, group, self.all_hosts, &self.target_ids, self.target_groups.as_deref())
    }
}
#[derive(Default)]
pub struct Library {
    pub snippets: Vec<ComposeSnippet>,
    pub options: BTreeMap<String, RunOptions>,
    pub pins: Option<Vec<String>>,
    pub variables: VariableCache,
    pub save: Option<Rc<dyn Fn(PreferenceChange<'_>) -> Result<(), String>>>,
}
impl Global for Library {}
impl Library {
    pub(crate) fn snippet_id_for_shortcut(&self, chord: &gpui_kit::Keystroke, mac: bool) -> Option<&str> {
        self.snippets.iter().find_map(|snippet| {
            let shortkey = self.options.get(&snippet.id)?.shortkey.as_deref()?;
            crate::input::shortcut_chord::matches_saved_snippet_shortcut(shortkey, chord, mac)
                .then_some(snippet.id.as_str())
        })
    }

    pub fn populate(&self, compose: &mut ComposeState) {
        compose.available_snippets.clone_from(&self.snippets);
        compose.pinned_customized = true;
        compose.pinned_snippet_ids = self.pins.clone().unwrap_or_default();
    }
    pub fn seed(&mut self) -> Result<(), String> {
        if self.pins.is_some() {
            return Ok(());
        }
        self.store_pins(resolve_compose_bar_default_seed_ids(&self.snippets))
    }
    pub fn store_pins(&mut self, pins: Vec<String>) -> Result<(), String> {
        let pins = normalize_pinned_snippet_ids(pins);
        if self.pins.as_ref() == Some(&pins) {
            return Ok(());
        }
        if let Some(save) = &self.save {
            save(PreferenceChange::Pins(&pins))?;
        }
        self.pins = Some(pins);
        Ok(())
    }
    pub fn replace_catalog(
        &mut self,
        snippets: Vec<ComposeSnippet>,
        options: BTreeMap<String, RunOptions>,
    ) -> Result<(), String> {
        self.snippets = snippets;
        self.options = options;
        if !self.snippets.is_empty() {
            if let Some(mut pins) = self.pins.clone() {
                pins.retain(|id| {
                    id.starts_with("__compose_builtin_")
                        || self.snippets.iter().any(|s| &s.id == id)
                });
                self.store_pins(pins)?;
            }
        }
        Ok(())
    }
    pub fn remember(&mut self, id: &str, values: Values) -> Result<(), String> {
        if let Some(save) = &self.save {
            save(PreferenceChange::Variables(id, &values))?;
        }
        self.variables.entry(id.into()).or_default().extend(values);
        Ok(())
    }
}
