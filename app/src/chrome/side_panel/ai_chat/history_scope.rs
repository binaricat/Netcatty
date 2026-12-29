use super::*;
use serde_json::{json, Value};
use std::collections::HashSet;

/// Distinct from the panel runtime key: historical chats can outlive their original tab.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(crate) struct ChatScope {
    pub(crate) tab: String,
    pub(crate) target: Option<String>,
    pub(super) plugin_owner: Option<String>,
    pub(crate) host_ids: Vec<String>,
    pub(crate) members: Vec<String>,
    pub(crate) focused_member: Option<String>,
    pub(crate) workspace_title: Option<String>,
    pub(crate) anchor_chat_id: Option<String>,
}
impl ChatScope {
    pub(crate) fn from_tab(tab: &str) -> Self {
        Self {
            tab: tab.to_owned(),
            target: (!matches!(tab, "vault" | "")).then(|| tab.to_owned()),
            ..Default::default()
        }
    }
    pub(super) fn is_plugin(&self) -> bool {
        self.tab.starts_with("plugin-sidebar:") && self.target.as_deref().is_some_and(|id| id.starts_with("plugin-view:"))
    }
    pub(crate) fn kind(&self) -> &'static str {
        if self.target.is_none() || self.is_plugin() {
            "global"
        } else if self.workspace_title.is_some() || self.members.len() > 1 {
            "workspace"
        } else {
            "terminal"
        }
    }
    pub(super) fn id(&self) -> String {
        format!(
            "{}:{}",
            self.kind(),
            self.target.as_deref().unwrap_or_default()
        )
    }
    pub(super) fn composer_key(&self, owner: Option<u64>) -> String {
        self.composer_key_for(owner, &self.id())
    }
    pub(super) fn composer_key_for(&self, owner: Option<u64>, id: &str) -> String {
        format!(
            "ai.composer.{}.{}.{}.{}.{}",
            owner.unwrap_or_default(),
            self.tab.len(),
            self.tab,
            id.len(),
            id
        )
    }
    pub(super) fn has_live_draft_scope(&self, id: &str) -> bool {
        self.id() == id
            || id
                .strip_prefix("terminal:")
                .is_some_and(|t| self.members.iter().any(|m| m == t))
    }
    pub(super) fn record(&self) -> Value {
        let mut scope = json!({"type":self.kind()});
        if let Some(target) = &self.target {
            scope["targetId"] = json!(target);
        }
        if let Some(owner) = &self.plugin_owner {
            scope["pluginId"] = json!(owner);
        }
        if !self.host_ids.is_empty() {
            scope["hostIds"] = json!(self.host_ids);
        }
        scope
    }
    pub(super) fn apply_to_branch(&self, source: &Value, branch: &mut Value) {
        if let Some(origin) = netcatty_domain::sync::ai_session_scope_origin(source) {
            branch["scopeOrigin"] = origin;
            if let Some(label) = source.get("scopeLabel") {
                branch["scopeLabel"] = label.clone();
            }
        }
        if self.tab.is_empty() {
            return;
        }
        if !branch["scope"].is_object() {
            branch["scope"] = json!({});
        }
        let Some(scope) = branch["scope"].as_object_mut() else {
            return;
        };
        scope.insert("type".into(), self.kind().into());
        if let Some(owner) = &self.plugin_owner {
            scope.insert("pluginId".into(), owner.clone().into());
        } else {
            scope.remove("pluginId");
        }
        if let Some(target) = &self.target {
            scope.insert("targetId".into(), target.clone().into());
        } else {
            scope.remove("targetId");
        }
        if self.kind() == "workspace"
            && self.target.as_deref() == source["scope"]["targetId"].as_str()
        {
            if let Some(name) = source.get("workspaceNameSnapshot") {
                branch["workspaceNameSnapshot"] = name.clone();
            }
        } else if let Some(fields) = branch.as_object_mut() {
            fields.remove("workspaceNameSnapshot");
        }
    }
    pub(super) fn saved_selection<'a>(
        &self,
        saved: &'a HashMap<String, String>,
        visible: impl Fn(&str) -> bool,
    ) -> Option<&'a str> {
        if let Some(id) = saved.get(&self.id()).filter(|id| !id.is_empty()) {
            return Some(id);
        }
        if self.kind() != "workspace" {
            return None;
        }
        self.focused_member
            .iter()
            .chain(&self.members)
            .filter_map(|tab| saved.get(&format!("terminal:{tab}")))
            .map(String::as_str)
            .find(|id| !id.is_empty() && visible(id))
    }
    /// Start fresh terminals in draft. Workspace/global views can recover a visible
    /// saved selection or workspace anchor, then the most recent exact or member chat.
    pub(super) fn initial_chat<'a>(
        &self,
        chats: &'a [LiveChatSession],
        saved: &HashMap<String, String>,
    ) -> Option<&'a LiveChatSession> {
        if self.kind() == "terminal" {
            return None;
        }
        let member_ids: HashSet<_> = self
            .members
            .iter()
            .filter_map(|id| saved.get(&format!("terminal:{id}")).cloned())
            .collect();
        let elsewhere = HashSet::new();
        let rank = |chat: &LiveChatSession| {
            chat.source.as_ref().map_or(3, |r| {
                self.rank(&chat.id, &r["scope"], &elsewhere, &member_ids)
            })
        };
        let visible = |id: &str| chats.iter().find(|chat| chat.id == id && rank(chat) > 0);
        let selected = self
            .saved_selection(saved, |id| visible(id).is_some())
            .and_then(visible)
            .or_else(|| self.anchor_chat_id.as_deref().and_then(visible));
        selected.or_else(|| {
            chats
                .iter()
                .filter(|chat| rank(chat) >= 3)
                .min_by(|a, b| b.last_message_at().total_cmp(&a.last_message_at()))
        })
    }
    fn exact_target(&self, id: Option<&str>) -> bool {
        id == self.target.as_deref() || self.target.is_some() && id == Some(&self.tab)
    }
    fn rank(
        &self,
        id: &str,
        scope: &Value,
        other_active: &HashSet<String>,
        member_active: &HashSet<String>,
    ) -> u8 {
        let here = self.kind();
        let kind = scope["type"].as_str();
        let target = scope["targetId"].as_str();
        if here == "workspace"
            && kind == Some("terminal")
            && (target.is_some_and(|t| self.members.iter().any(|s| s == t))
                || member_active.contains(id))
        {
            return 3;
        }
        if kind != Some(here) {
            return 0;
        }
        if self.exact_target(target) {
            return 3;
        }
        if here == "global" || here == "terminal" && other_active.contains(id) {
            return 0;
        }
        if here == "terminal" && !self.host_ids.is_empty() {
            if let Some(saved) = scope["hostIds"].as_array().filter(|v| !v.is_empty()) {
                return if saved.iter().any(|h| {
                    h.as_str()
                        .is_some_and(|id| self.host_ids.iter().any(|s| s == id))
                }) {
                    2
                } else {
                    0
                };
            }
        }
        1
    }
}

#[derive(PartialEq, Eq)]
struct OrderKey {
    kind: &'static str,
    tab: String,
    target: Option<String>,
    hosts: Vec<String>,
    members: Vec<String>,
    active: Vec<String>,
    member_active: Vec<String>,
    global: bool,
}

impl OrderKey {
    fn new(
        scope: &ChatScope,
        global: bool,
        other_active: &HashSet<String>,
        member_active: &HashSet<String>,
    ) -> Self {
        fn sorted<'a>(values: impl IntoIterator<Item = &'a String>) -> Vec<String> {
            let mut out: Vec<_> = values.into_iter().cloned().collect();
            out.sort();
            out.dedup();
            out
        }
        Self {
            kind: scope.kind(),
            tab: scope.tab.clone(),
            target: scope.target.clone(),
            global,
            hosts: sorted(&scope.host_ids),
            members: sorted(&scope.members),
            active: if scope.kind() == "terminal" {
                sorted(other_active)
            } else {
                Vec::new()
            },
            member_active: if scope.kind() == "workspace" {
                sorted(member_active)
            } else {
                Vec::new()
            },
        }
    }
}

#[derive(Default)]
pub(super) struct OrderCache {
    // A weak list identity expires on replacement or the next copy-on-write mutation.
    lists: Vec<(
        std::sync::Weak<Vec<LiveChatSession>>,
        std::collections::VecDeque<(OrderKey, Arc<[usize]>)>,
    )>,
}

impl OrderCache {
    fn ordered(
        &mut self,
        records: &Arc<Vec<LiveChatSession>>,
        scope: &ChatScope,
        global: bool,
        other_active: &HashSet<String>,
        member_active: &HashSet<String>,
    ) -> Arc<[usize]> {
        self.lists
            .retain(|(records, _)| records.strong_count() != 0);
        let id = Arc::downgrade(records);
        let slot = self
            .lists
            .iter()
            .position(|(list, _)| list.ptr_eq(&id))
            .unwrap_or_else(|| {
                self.lists.push((id, Default::default()));
                self.lists.len() - 1
            });
        let entries = &mut self.lists[slot].1;
        let key = OrderKey::new(scope, global, other_active, member_active);
        if let Some(index) = entries.iter().position(|(value, _)| value == &key) {
            let (key, order) = entries.remove(index).unwrap();
            entries.push_back((key, order.clone()));
            return order;
        }
        let mut ranked: Vec<_> = records
            .iter()
            .enumerate()
            .filter_map(|(index, chat)| {
                let rank = if global {
                    1
                } else {
                    chat.source.as_ref().map_or(3, |r| {
                        scope.rank(&chat.id, &r["scope"], other_active, member_active)
                    })
                };
                (rank > 0).then(|| (rank, chat.last_message_at(), index))
            })
            .collect();
        ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.total_cmp(&a.1)));
        let order: Arc<[usize]> = ranked.into_iter().map(|(_, _, index)| index).collect();
        if entries.len() == 64 {
            entries.pop_front();
        }
        entries.push_back((key, order.clone()));
        order
    }
}

pub(super) fn ordered<'a>(
    records: &'a Arc<Vec<LiveChatSession>>,
    state: &AiChatPanelState,
    scope: &ChatScope,
    global: bool,
    cx: &App,
) -> Vec<&'a LiveChatSession> {
    let mut other_active = HashSet::new();
    let mut member_active = HashSet::new();
    if let Some(panels) = cx.try_global::<AiPanelRuntimeGlobal>() {
        let owner = state.read_tools.as_ref().map(|b| b.1);
        let current = (owner, state.settings_dir.clone(), scope.tab.clone());
        let mut record_selection = |target: &str, id: &str| {
            if scope.kind() == "workspace" && scope.members.iter().any(|member| member == target) {
                member_active.insert(id.to_owned());
            } else if scope.kind() == "terminal" && scope.target.as_deref() != Some(target) {
                other_active.insert(id.to_owned());
            }
        };
        if let Some(runtime) = panels
            .by_terminal
            .get(&current)
            .filter(|_| state.settings_dir.is_some())
        {
            let panel = runtime.lock();
            if scope.kind() == "workspace" {
                for member in &scope.members {
                    if let Some(id) = panel
                        .manager
                        .saved_active
                        .get(&format!("terminal:{member}"))
                    {
                        record_selection(member, id);
                    }
                }
            } else if scope.kind() == "terminal" {
                for (key, id) in &panel.manager.saved_active {
                    if let Some(target) = key.strip_prefix("terminal:") {
                        record_selection(target, id);
                    }
                }
            }
        } else {
            for ((window, dir, _), runtime) in &panels.by_terminal {
                if *window != owner || dir != &state.settings_dir {
                    continue;
                }
                let panel = runtime.lock();
                for (target, id) in &panel.terminal_chat_selections {
                    record_selection(target, id);
                }
                if panel.scope.kind() == "terminal" {
                    if let (Some(target), Some(id)) =
                        (&panel.scope.target, &panel.active_session_id)
                    {
                        record_selection(target, id);
                    }
                }
            }
        }
    }
    let order = if let Some(runtime) = cx.try_global::<AiPanelRuntimeGlobal>() {
        runtime.scoped_order.borrow_mut().ordered(
            records,
            scope,
            global,
            &other_active,
            &member_active,
        )
    } else {
        OrderCache::default().ordered(records, scope, global, &other_active, &member_active)
    };
    order.iter().map(|&index| &records[index]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn reopening_an_unchanged_history_reuses_the_list_but_reloads_new_records() {
        let dir = tempfile::tempdir().unwrap();
        let store = ChatSessionStore::new(dir.path().into());
        let original =
            json!({"id":"old","title":"Before","messages":[],"createdAt":1.5,"updatedAt":2.5});
        store.save(original.clone(), None).unwrap();
        let mut runtime = LiveAiPanelRuntime {
            history_store: Some(store.clone()),
            ..Default::default()
        };
        runtime.hydrate();
        let before = runtime.sessions.clone();
        runtime.hydrate();
        assert!(Arc::ptr_eq(&before, &runtime.sessions));

        let mut renamed = original.clone();
        renamed["title"] = json!("After");
        renamed["updatedAt"] = json!(5.25);
        store.save(renamed, Some(&original)).unwrap();
        runtime.hydrate();
        assert!(!Arc::ptr_eq(&before, &runtime.sessions));
        assert_eq!(before[0].title, "Before");
        assert_eq!(runtime.sessions[0].title, "After");
        assert_eq!(runtime.sessions[0].last_message_at(), 1.5);
    }

    #[::core::prelude::v1::test]
    fn imported_history_orders_by_the_last_valid_conversation_message_then_creation_or_modification(
    ) {
        let chat = |messages: Value, created: Value, updated: Value| {
            LiveChatSession::from_record(
                json!({"id":"s","messages":messages,"createdAt":created,"updatedAt":updated}),
            )
            .unwrap()
        };
        let rows = [
            (
                chat(
                    json!([{"role":"user","timestamp":10},{"role":"assistant","timestamp":1.75},{"role":"tool","timestamp":60},{"role":"user","timestamp":"20"}]),
                    json!(40),
                    json!(100),
                ),
                1.75,
            ),
            (
                chat(
                    json!([{"role":"tool","timestamp":99}]),
                    json!(2.25),
                    json!(200),
                ),
                2.25,
            ),
            (chat(json!([]), json!(-1), json!(2.5)), 2.5),
            (
                chat(
                    json!([{"role":"user","timestamp":0}]),
                    json!(18),
                    json!(300),
                ),
                0.,
            ),
        ];
        for (row, expected) in rows {
            assert_eq!(row.last_message_at(), expected);
        }
    }

    #[::core::prelude::v1::test]
    fn scope_order_reuses_only_matching_snapshots_and_evicts_the_least_recent_scope() {
        let mut sessions=Arc::new(vec![
            LiveChatSession::from_record(json!({"id":"recent","createdAt":1,"updatedAt":1,"scope":{"type":"workspace","targetId":"work"},"messages":[{"role":"assistant","timestamp":21}]})).unwrap(),
            LiveChatSession::from_record(json!({"id":"renamed","createdAt":9,"updatedAt":999,"scope":{"type":"workspace","targetId":"work"},"messages":[{"role":"user","timestamp":3},{"role":"tool","timestamp":999}]})).unwrap(),
            LiveChatSession::from_record(json!({"id":"resumed","createdAt":4,"updatedAt":20,"scope":{"type":"terminal","targetId":"retired"},"messages":[]})).unwrap(),
        ]);
        let work = ChatScope {
            tab: "work".into(),
            target: Some("work".into()),
            members: vec!["a".into(), "b".into()],
            ..Default::default()
        };
        let none = HashSet::new();
        let mut cache = OrderCache::default();
        let initial = cache.ordered(&sessions, &work, false, &none, &none);
        assert_eq!(&*initial, &[0, 1]);
        for i in 0..1000 {
            let elsewhere = HashSet::from([format!("outside-{i}")]);
            assert!(Arc::ptr_eq(
                &initial,
                &cache.ordered(&sessions, &work, false, &elsewhere, &none)
            ));
        }
        let selected = HashSet::from(["resumed".to_owned()]);
        assert_eq!(
            &*cache.ordered(&sessions, &work, false, &none, &selected),
            &[0, 2, 1]
        );
        assert_eq!(cache.lists[0].1.len(), 2);
        let current = ChatScope::from_tab("a");
        let first = cache.ordered(&sessions, &current, false, &none, &none);
        for i in 0..1000 {
            let elsewhere = HashSet::from([format!("active-{i}")]);
            cache.ordered(&sessions, &current, false, &elsewhere, &none);
        }
        assert_eq!(cache.lists[0].1.len(), 64);
        assert!(!Arc::ptr_eq(
            &first,
            &cache.ordered(&sessions, &current, false, &none, &none)
        ));
        Arc::make_mut(&mut sessions).remove(0);
        assert_eq!(&*cache.ordered(&sessions, &work, false, &none, &none), &[0]);
        assert_eq!(cache.lists.len(), 1);
        assert_eq!(cache.lists[0].1.len(), 1);
    }

    #[::core::prelude::v1::test]
    fn initial_workspace_selection_prefers_saved_then_visible_anchor_and_ignores_stale_ids() {
        let chats: Vec<_> = [("old", "workspace", "group", 2), ("new", "workspace", "group", 3),
                             ("outside", "terminal", "closed", 4)].into_iter().map(|(id, kind, target, time)|
            LiveChatSession::from_record(json!({"id":id,"scope":{"type":kind,"targetId":target},"updatedAt":time})).unwrap()
        ).collect();
        let mut scope = ChatScope {
            tab: "group".into(),
            target: Some("group".into()),
            workspace_title: Some("Empty workspace".into()),
            anchor_chat_id: Some("old".into()),
            ..Default::default()
        };
        let chosen = |scope: &ChatScope, saved: HashMap<String, String>| {
            scope.initial_chat(&chats, &saved).map(|chat| chat.id.as_str())
        };
        assert_eq!(chosen(&scope, HashMap::from([(scope.id(), "new".into())])), Some("new"));
        assert_eq!(chosen(&scope, HashMap::new()), Some("old"));
        scope.anchor_chat_id = Some("outside".into());
        assert_eq!(chosen(&scope, HashMap::new()), Some("new"));
        scope.workspace_title = None;
        assert_eq!(chosen(&scope, HashMap::new()), None);
    }

    #[::core::prelude::v1::test]
    fn branching_preserves_source_hosts_and_a_current_workspace_name() {
        let source = json!({"scope":{"type":"workspace","targetId":"group","hostIds":["original"],"extra":true},"workspaceNameSnapshot":"Source workspace","scopeLabel":"Historical"});
        let scope = ChatScope {
            tab: "group".into(),
            target: Some("group".into()),
            members: vec!["a".into(), "b".into()],
            host_ids: vec!["viewing".into()],
            workspace_title: Some("Live title".into()),
            ..Default::default()
        };
        let mut same = source.clone();
        scope.apply_to_branch(&source, &mut same);
        assert_eq!(same["workspaceNameSnapshot"], "Source workspace");
        assert_eq!(same["scope"], source["scope"]);
        let mut other = json!({"scope": source["scope"]});
        ChatScope::from_tab("new").apply_to_branch(&source, &mut other);
        assert_eq!(other["scopeOrigin"], json!({"type":"workspace","hostIds":["original"]}));
        assert_eq!(other["scopeLabel"], "Historical");
        assert_eq!(
            other["scope"],
            json!({"type":"terminal","targetId":"new","hostIds":["original"],"extra":true})
        );
        assert!(other.get("workspaceNameSnapshot").is_none());
    }
    #[::core::prelude::v1::test]
    fn current_scope_orders_exact_host_and_historical_matches() {
        let host = ChatScope {
            tab: "tab-a".into(),
            target: Some("term-a".into()),
            host_ids: vec!["box".into()],
            members: vec!["term-a".into()],
            workspace_title: None,
            ..Default::default()
        };
        let active = ["busy".to_owned()].into_iter().collect();
        let member = ["resumed".to_owned()].into_iter().collect();
        for (id, scope, want) in [
            (
                "one",
                json!({"type":"terminal","targetId":"term-a","hostIds":["different"]}),
                3,
            ),
            ("legacy", json!({"type":"terminal","targetId":"tab-a"}), 3),
            (
                "two",
                json!({"type":"terminal","targetId":"old","hostIds":["box"]}),
                2,
            ),
            (
                "busy",
                json!({"type":"terminal","targetId":"old","hostIds":["box"]}),
                0,
            ),
            (
                "other",
                json!({"type":"terminal","targetId":"old","hostIds":["other"]}),
                0,
            ),
            ("old", json!({"type":"terminal","targetId":"old"}), 1),
            ("work", json!({"type":"workspace","targetId":"old"}), 0),
        ] {
            assert_eq!(host.rank(id, &scope, &active, &member), want, "{id}");
        }
        let split = ChatScope {
            target: Some("tab-a".into()),
            members: vec!["term-a".into(), "term-b".into()],
            ..host
        };
        assert_eq!(
            split.rank(
                "terminal",
                &json!({"type":"terminal","targetId":"term-b"}),
                &active,
                &member
            ),
            3
        );
        assert_eq!(
            split.rank(
                "resumed",
                &json!({"type":"terminal","targetId":"gone"}),
                &active,
                &member
            ),
            3
        );
        assert_eq!(
            split.rank(
                "work",
                &json!({"type":"workspace","targetId":"elsewhere"}),
                &active,
                &member
            ),
            1
        );
        assert_eq!(
            split.record(),
            json!({"type":"workspace","targetId":"tab-a","hostIds":["box"]})
        );
    }
}
