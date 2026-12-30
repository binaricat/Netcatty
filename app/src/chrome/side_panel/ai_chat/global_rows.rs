use super::*;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Target {
    pub(crate) workspace: bool,
    pub(crate) id: String,
    pub(crate) tab: String,
    pub(crate) label: String,
    pub(crate) hosts: Vec<String>,
}
impl Target {
    pub(crate) fn kind(&self) -> &'static str {
        if self.workspace {
            "workspace"
        } else {
            "terminal"
        }
    }
    pub(crate) fn record(&self) -> serde_json::Value {
        let mut value = serde_json::json!({"type":self.kind(),"targetId":self.id});
        if !self.hosts.is_empty() {
            value["hostIds"] = serde_json::json!(self.hosts);
        }
        value
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(crate) struct Locations {
    pub(crate) targets: Vec<Target>,
    pub(crate) hosts: HashMap<String, String>,
    pub(crate) agents: HashMap<String, String>,
}
impl Locations {
    pub(super) fn agent_label<'a>(&'a self, id: &'a str) -> &'a str {
        if id == "catty" {
            "Catty Agent"
        } else {
            self.agents.get(id).map(String::as_str).unwrap_or(id)
        }
    }

    pub(super) fn jumpable(&self) -> impl Iterator<Item = &Target> {
        self.targets
            .iter()
            .filter(|t| t.workspace || !self.targets.iter().any(|w| w.workspace && w.tab == t.tab))
    }
}
pub(super) struct Row {
    pub(super) id: String,
    pub(super) title: String,
    pub(super) agent: String,
    pub(super) agent_label: String,
    pub(super) scope_label: String,
    pub(super) message_count: usize,
    pub(super) time: String,
    pub(super) active: bool,
    pub(super) elsewhere: Option<String>,
    pub(super) target: Option<(String, String)>,
    pub(super) dangling: bool,
}
pub(super) fn rows(
    sessions: &[LiveChatSession],
    state: &AiChatPanelState,
    rt: &Arc<Mutex<LiveAiPanelRuntime>>,
    labels: netcatty_ui::i18n::Messages,
    cx: &App,
) -> Vec<Row> {
    let (active, saved) = {
        let p = rt.lock();
        (p.active_session_id.clone(), p.manager.saved_active.clone())
    };
    let mut elsewhere = HashMap::new();
    for target in state
        .locations
        .jumpable()
        .filter(|t| t.tab != state.terminal_scope)
    {
        let k = format!("{}:{}", target.kind(), target.id);
        if let Some(id) = saved.get(&k) {
            elsewhere
                .entry(id.clone())
                .or_insert_with(|| target.tab.clone());
        }
    }
    if let Some(panels) = cx.try_global::<AiPanelRuntimeGlobal>() {
        for ((owner, dir, tab), panel) in &panels.by_terminal {
            if *owner != state.read_tools.as_ref().map(|b| b.1)
                || dir != &state.settings_dir
                || tab == &state.terminal_scope
            {
                continue;
            }
            if !state.locations.targets.iter().any(|t| &t.tab == tab) {
                continue;
            }
            elsewhere.retain(|_, owner| owner != tab);
            if let Some(id) = panel.lock().active_session_id.clone() {
                elsewhere.entry(id).or_insert_with(|| tab.clone());
            }
        }
    }
    let mut ordered = sessions.iter().map(|s|(s.last_message_at(),s)).collect::<Vec<_>>();
    ordered.sort_by(|a,b|b.0.total_cmp(&a.0));
    ordered
        .into_iter()
        .map(|(_,s)| {
            let raw = s.source.as_deref().unwrap_or(&serde_json::Value::Null);
            let scope = &raw["scope"];
            let kind = scope["type"].as_str().unwrap_or("global");
            let id = scope["targetId"].as_str().unwrap_or("");
            let target = state
                .locations
                .targets
                .iter()
                .find(|t| t.kind() == kind && (t.id == id || t.tab == id && !t.workspace));
            let dangling = kind != "global" && (raw["scopeDangling"] == true || target.is_none());
            let scope_label = if kind == "global" {
                labels.text("ai.chat.chatsScopeGlobal").to_owned()
            } else if let Some(target) = target.filter(|_| !dangling) {
                target.label.clone()
            } else if kind == "workspace"
                && raw["workspaceNameSnapshot"]
                    .as_str()
                    .is_some_and(|v| !v.is_empty())
            {
                raw["workspaceNameSnapshot"].as_str().unwrap().to_owned()
            } else if let Some(label) = raw["scopeLabel"].as_str().filter(|s| {
                matches!(kind, "terminal" | "workspace") && !s.is_empty()
            }) {
                label.to_owned()
            } else {
                let mut seen = HashSet::new();
                let mut names = vec![];
                for id in scope["hostIds"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str())
                {
                    if let Some(name) = state
                        .locations
                        .hosts
                        .get(id)
                        .filter(|v| seen.insert(v.as_str()))
                    {
                        names.push(name.as_str());
                    }
                }
                if names.len() > 2 {
                    format!("{} +{}", names[..2].join(", "), names.len() - 2)
                } else {
                    names.join(", ")
                }
            };
            let agent = raw["agentId"].as_str().unwrap_or(s.agent.id()).to_owned();
            let agent_label = state.locations.agent_label(&agent).to_owned();
            let current = active.as_ref() == Some(&s.id);
            Row {
                id: s.id.clone(),
                title: if s.title.is_empty() {
                    labels.text("ai.chat.untitled").into()
                } else {
                    s.title.clone()
                },
                agent,
                agent_label,
                scope_label,
                message_count: raw["messages"]
                    .as_array()
                    .map_or(s.messages.len(), Vec::len),
                time: s.relative_time(labels),
                active: current,
                elsewhere: (!current).then(|| elsewhere.get(&s.id).cloned()).flatten(),
                target: (!id.is_empty()).then(|| (kind.to_owned(), id.to_owned())),
                dangling,
            }
        })
        .collect()
}
