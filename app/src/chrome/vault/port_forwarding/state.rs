use super::*;

pub(super) const PF_SEARCH_PREFIX: &str = "vault.pf.search.";
pub(crate) const PF_FORM_PREFIX: &str = "vault.pf.form.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForwardRuleType {
    Local,
    Remote,
    Dynamic,
}

#[allow(dead_code)]
impl ForwardRuleType {
    pub const ALL: &[Self] = &[Self::Local, Self::Remote, Self::Dynamic];

    pub const fn badge(self) -> &'static str {
        match self {
            Self::Local => "Local (-L)",
            Self::Remote => "Remote (-R)",
            Self::Dynamic => "Dynamic (-D)",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Local => "Local",
            Self::Remote => "Remote",
            Self::Dynamic => "Dynamic",
        }
    }

    pub(super) const fn seg_id(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Remote => "remote",
            Self::Dynamic => "dynamic",
        }
    }

    pub(super) fn from_seg_id(id: &str) -> Self {
        match id {
            "remote" => Self::Remote,
            "dynamic" => Self::Dynamic,
            _ => Self::Local,
        }
    }

    pub const fn letter(self) -> &'static str {
        match self {
            Self::Local => "L",
            Self::Remote => "R",
            Self::Dynamic => "D",
        }
    }

    pub(super) fn well_colors(self, active: bool, tokens: &NetcattyTokens) -> (Hsla, Hsla) {
        if active {
            let bg = match self {
                Self::Local => 0x00a6f4,
                Self::Remote => 0x615fff,
                Self::Dynamic => 0x8e51ff,
            };
            return (rgb(bg).into(), white());
        }
        let dark = tokens.resolved_mode == ResolvedThemeMode::Dark;
        let (light_bg, dark_bg) = match self {
            Self::Local => (0x0084d1, 0x00bcff),
            Self::Remote => (0x4f39f6, 0x7c86ff),
            Self::Dynamic => (0x7f22fe, 0xa684ff),
        };
        if dark {
            (rgb(dark_bg).into(), rgb(0x020618).into())
        } else {
            (rgb(light_bg).into(), white())
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortForwardSortMode {
    Manual,
    Az,
    Za,
    Newest,
    Oldest,
}

impl PortForwardSortMode {
    pub(super) fn next(self) -> Self {
        match self {
            Self::Manual => Self::Az,
            Self::Az => Self::Za,
            Self::Za => Self::Newest,
            Self::Newest => Self::Oldest,
            Self::Oldest => Self::Manual,
        }
    }

    pub(super) fn icon(self) -> IconName {
        match self {
            Self::Manual => IconName::GripVertical,
            Self::Az => IconName::ArrowDownAZ,
            Self::Za => IconName::ArrowUpZA,
            Self::Newest | Self::Oldest => IconName::Clock,
        }
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct PortForwardRuleItem {
    pub id: String,
    pub label: String,
    pub rule_type: ForwardRuleType,
    pub host_label: String,
    pub host_id: Option<String>,
    pub bind_addr: String,
    pub local_port: u16,
    pub created_at: i64,
    pub remote_target: Option<String>,
    pub active: bool,
    pub auto_start: bool,
}

impl PortForwardRuleItem {
    pub(super) fn summary(&self, messages: crate::chrome::i18n::Messages) -> String {
        let (remote, port) = self
            .remote_target
            .as_deref()
            .and_then(|s| s.rsplit_once(':'))
            .unwrap_or(("", ""));
        let key = match self.rule_type {
            ForwardRuleType::Local => "pf.rule.summary.local",
            ForwardRuleType::Remote => "pf.rule.summary.remote",
            ForwardRuleType::Dynamic => "pf.rule.summary.dynamic",
        };
        messages.format(
            key,
            &[
                ("bindAddress", &self.bind_addr),
                ("localPort", &self.local_port.to_string()),
                ("remoteHost", remote),
                ("remotePort", port),
            ],
        )
    }
}

// The card/transport adapter still uses a single display string. Always
// include the final separator, even without a port, so the last component
// of an IPv6 literal is never mistaken for a port.
pub(super) fn split_remote_target(target: Option<&str>) -> (String, String) {
    let target = target.unwrap_or_default();
    let (host, port) = target.rsplit_once(':').unwrap_or((target, ""));
    (host.to_owned(), port.to_owned())
}

impl PortForwardRuleItem {
    pub(crate) fn display_target(host: Option<&str>, port: Option<u16>) -> Option<String> {
        match (host, port) {
            (None, None) => None,
            (host, port) => Some(format!("{}:{}", host.unwrap_or_default(),
                port.map(|n| n.to_string()).unwrap_or_default())),
        }
    }

    pub(crate) fn destination(&self) -> (Option<String>, Option<u16>) {
        let (host, port) = split_remote_target(self.remote_target.as_deref());
        ((!host.is_empty()).then_some(host), port.parse().ok())
    }
}

#[derive(Debug, Clone)]
pub enum ForwardMenu {
    Context(String, Point<Pixels>),
    Aside,
}

#[derive(Debug, Clone)]
pub struct PortForwardingState {
    pub rules: Vec<PortForwardRuleItem>,
    pub hosts: Vec<(String, String)>,
    pub live: BTreeMap<String, netcatty_transport::types::PortForwardRuntimeState>,
    pub form_error: Option<String>,
    pub delete_target: Option<String>,
    pub deleting: bool,
    pub bulk_pending: std::collections::BTreeSet<String>,
    pub pending_start: BTreeMap<String, u64>,
    pub pending_stop: BTreeMap<String, Option<u64>>,
    pub aside_open: bool,
    pub editing_id: Option<String>,
    pub prefer_form: bool,
    pub wizard_step: usize,
    pub reconnect_chosen: bool,
    pub draft_type: ForwardRuleType,
    pub draft_host: String,
    pub(crate) host_picker: Option<TargetPicker>,
    pub(crate) picker_revision: u64,
    pub draft_auto_start: bool,
    pub draft_auto_reconnect: bool,
    pub list_mode: bool,
    pub sort_mode: PortForwardSortMode,
    pub list_menu: Option<bool>,
    pub rule_menu: Option<ForwardMenu>,
    pub selected_id: Option<String>,
    pub search_query: String,
    pub new_menu_open: bool,
    pub search_rev: u64,
    pub form_rev: u64,
    pub rule_auto_reconnect: BTreeMap<String, bool>,
    pub list_scroll: UniformListScrollHandle,
    pub(crate) grid_motion: super::list_view::GridMotion,
}

impl Default for PortForwardingState {
    fn default() -> Self {
        Self {
            rules: Vec::new(),
            hosts: vec![],
            live: BTreeMap::new(),
            form_error: None,
            delete_target: None,
            deleting: false,
            bulk_pending: Default::default(),
            pending_start: Default::default(),
            pending_stop: Default::default(),
            aside_open: false,
            editing_id: None,
            prefer_form: false,
            wizard_step: 0,
            reconnect_chosen: false,
            draft_type: ForwardRuleType::Local,
            draft_host: String::new(),
            host_picker: None,
            picker_revision: 0,
            draft_auto_start: false,
            draft_auto_reconnect: false,
            list_mode: false,
            sort_mode: PortForwardSortMode::Manual,
            list_menu: None,
            rule_menu: None,
            selected_id: None,
            search_query: String::new(),
            new_menu_open: false,
            search_rev: 0,
            form_rev: 0,
            rule_auto_reconnect: BTreeMap::new(),
            list_scroll: UniformListScrollHandle::new(),
            grid_motion: Default::default(),
        }
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum PortForwardAction {
    ToggleRule(String),
    StartAll,
    StopAll,
    OpenCreate,
    OpenCreateOfType(ForwardRuleType),
    OpenEdit(String),
    EditFromMenu(String),
    CloseAside,
    PreferForm(bool),
    WizardStep(usize),
    SelectDraftType(ForwardRuleType),
    OpenHostPicker,
    HostPicker(HostPickerAction),
    SetDraftAutoStart(bool),
    SetDraftAutoReconnect(bool),
    SaveDraftWith {
        label: String,
        bind_addr: String,
        local_port: String,
        remote_host: String,
        remote_port: String,
        ssh_host: String,
        auto_start: bool,
        auto_reconnect: bool,
    },
    RequestDelete(String),
    CancelDelete,
    Delete(String),
    Duplicate(String),
    OpenRuleMenu(String, Point<Pixels>),
    OpenAsideMenu,
    ToggleFromMenu(String, Option<u64>, bool),
    ToggleListMode,
    OpenListMenu(bool),
    SelectView(bool),
    SelectSort(PortForwardSortMode),
    MoveRule { source: String, target: String, after: bool },
    CycleSortMode,
    CycleSearchFilter,
    SetSearchQuery(String),
    ClearSearch,
    ToggleNewMenu,
    ClosePopovers,
}

pub(super) fn trim_js(value: &str) -> &str {
    // ECMAScript trim includes BOM but excludes NEXT LINE.
    value.trim_matches(|c: char| c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}'))
}

pub(super) fn search_is_blank(search: &str) -> bool {
    trim_js(search).is_empty()
}

impl PortForwardingState {
    pub(super) fn filtered_rules(&self, search: &str) -> Vec<&PortForwardRuleItem> {
        use netcatty_domain::collation::compare;

        // usePortForwardingState trims only for the empty check. Each endpoint
        // field is searchable independently of the localized card summary.
        let mut rules: Vec<_> = self.rules.iter().collect();
        if !search_is_blank(search) {
            let query = search.to_lowercase();
            rules.retain(|rule| {
                rule.label.to_lowercase().contains(&query)
                    || rule.rule_type.seg_id().contains(&query)
                    || rule.local_port.to_string().contains(&query)
                    || rule.remote_target.as_deref().is_some_and(|target| {
                        let (host, port) = target.rsplit_once(':').unwrap_or((target, ""));
                        host.to_lowercase().contains(&query) || port.contains(&query)
                    })
            });
        }
        match self.sort_mode {
            PortForwardSortMode::Manual => {}
            PortForwardSortMode::Newest => rules.sort_by_key(|r| std::cmp::Reverse(r.created_at)),
            PortForwardSortMode::Oldest => rules.sort_by_key(|r| r.created_at),
            PortForwardSortMode::Az => rules.sort_by(|a, b| compare(&a.label, &b.label)),
            PortForwardSortMode::Za => rules.sort_by(|a, b| compare(&b.label, &a.label)),
        }
        rules
    }

    #[cfg(test)]
    pub(super) fn known_host_choices(&self) -> Vec<String> {
        self.hosts.iter().map(|(id, _)| id.clone()).collect()
    }
    pub fn pending(&self, id: &str) -> bool {
        use netcatty_transport::types::PortForwardStatus;
        let live = self.live.get(id);
        self.bulk_pending.contains(id)
            || self.pending_stop.get(id).is_some_and(|expected| live.is_none_or(|s| Some(s.generation) == *expected))
            || live.is_some_and(|s| s.status == PortForwardStatus::Connecting
                && self.pending_start.get(id) == Some(&s.generation))
    }

    pub fn stoppable(&self, id: &str) -> bool {
        self.live.get(id).is_some_and(|s| {
            matches!(
                s.status,
                netcatty_transport::types::PortForwardStatus::Connecting
                    | netcatty_transport::types::PortForwardStatus::Active
                    | netcatty_transport::types::PortForwardStatus::Reconnecting
            )
        })
    }
    pub fn apply(&mut self, action: PortForwardAction) {
        let select = matches!(action, PortForwardAction::OpenEdit(_));
        if !matches!(action, PortForwardAction::SetSearchQuery(_)) {
            self.rule_menu = None;
        }
        match action {
            PortForwardAction::OpenRuleMenu(id, position) => {
                self.list_menu = None;
                self.new_menu_open = false;
                self.rule_menu = Some(ForwardMenu::Context(id, position));
            }
            PortForwardAction::OpenAsideMenu => {
                if self.aside_open && self.editing_id.is_some() {
                    self.list_menu = None;
                    self.new_menu_open = false;
                    self.rule_menu = Some(ForwardMenu::Aside);
                }
            }
            PortForwardAction::ToggleFromMenu(..)
            | PortForwardAction::ToggleRule(_)
            | PortForwardAction::StartAll
            | PortForwardAction::StopAll => self.new_menu_open = false,
            PortForwardAction::OpenCreate => {
                self.apply(PortForwardAction::OpenCreateOfType(ForwardRuleType::Local));
            }
            PortForwardAction::OpenCreateOfType(rt) => {
                self.aside_open = true;
                self.editing_id = None;
                self.selected_id = None;
                self.host_picker = None;
                self.draft_type = rt;
                self.draft_host.clear();
                self.form_error = None;
                self.draft_auto_start = false;
                self.draft_auto_reconnect = false;
                self.reconnect_chosen = false;
                self.wizard_step = 0;
                self.new_menu_open = false;
                self.form_rev = self.form_rev.wrapping_add(1);
            }
            PortForwardAction::OpenEdit(id) | PortForwardAction::EditFromMenu(id) => {
                if let Some(r) = self.rules.iter().find(|r| r.id == id) {
                    self.draft_type = r.rule_type;
                    self.draft_host = r.host_id.clone().unwrap_or_default();
                    self.form_error = None;
                    self.draft_auto_start = r.auto_start;
                    self.reconnect_chosen = self.rule_auto_reconnect.contains_key(&id);
                    self.draft_auto_reconnect =
                        self.rule_auto_reconnect.get(&id).copied().unwrap_or(r.auto_start);
                    // RuleCard.onEdit opens the draft without changing the selection.
                    if select {
                        self.selected_id = Some(id.clone());
                    }
                    self.editing_id = Some(id);
                    self.aside_open = true;
                    self.new_menu_open = false;
                    self.form_rev = self.form_rev.wrapping_add(1);
                }
            }
            PortForwardAction::PreferForm(prefer) => {
                self.prefer_form = prefer;
                self.wizard_step = 0;
            }
            PortForwardAction::WizardStep(step) => self.wizard_step = step,
            PortForwardAction::CloseAside => {
                self.selected_id = None;
                self.host_picker = None;
                self.aside_open = false;
                self.editing_id = None;
            }
            PortForwardAction::SelectDraftType(t) => self.draft_type = t,
            PortForwardAction::OpenHostPicker => {
                self.picker_revision = self.picker_revision.wrapping_add(1);
                self.host_picker = Some(TargetPicker::new("port-forward".into(), TargetKind::SingleHost, false));
            }
            PortForwardAction::HostPicker(action) => {
                if let Some(picker) = self.host_picker.as_mut() {
                    match action {
                        HostPickerAction::Hosts(ids) if ids.len() == 1 => {
                            self.draft_host = ids.into_iter().next().unwrap();
                            self.host_picker = None;
                        }
                        HostPickerAction::Close => self.host_picker = None,
                        other => picker.navigate(other),
                    }
                }
            }
            PortForwardAction::SetDraftAutoStart(v) => {
                self.draft_auto_start = v;
                if !self.reconnect_chosen {
                    self.draft_auto_reconnect = v;
                }
            }
            PortForwardAction::SetDraftAutoReconnect(v) => {
                self.draft_auto_reconnect = v;
                self.reconnect_chosen = true;
            }
            PortForwardAction::SaveDraftWith {
                label,
                bind_addr,
                local_port,
                remote_host,
                remote_port,
                ssh_host,
                auto_start,
                auto_reconnect,
            } => {
                let rule_type = self.draft_type;
                let Some(parsed_local_port) =
                    local_port.trim().parse::<u16>().ok().filter(|p| *p > 0)
                else {
                    self.form_error = Some("Enter a port from 1 to 65535.".into());
                    return;
                };
                let bind = {
                    let b = bind_addr.trim();
                    if b.is_empty() {
                        "127.0.0.1".to_string()
                    } else {
                        b.to_string()
                    }
                };
                let host_id = if ssh_host.trim().is_empty() {
                    self.draft_host.clone()
                } else {
                    ssh_host
                };
                let Some((_, host_label)) =
                    self.hosts.iter().find(|(id, _)| id == &host_id).cloned()
                else {
                    self.form_error = Some("Select an SSH host from the vault.".into());
                    return;
                };
                let remote_target = if rule_type == ForwardRuleType::Dynamic {
                    if let Some(id) = &self.editing_id {
                        // Editing a SOCKS rule only changes the visible fields.
                        self.rules.iter().find(|r| &r.id == id)
                            .and_then(|r| r.remote_target.clone())
                    } else {
                        // Electron keeps destination fields in a new draft when switching
                        // to SOCKS. They remain searchable but are not required to save.
                        PortForwardRuleItem::display_target(
                            (!remote_host.is_empty()).then_some(remote_host.as_str()),
                            remote_port.trim().parse::<u16>().ok().filter(|port| *port > 0),
                        )
                    }
                } else {
                    let host = remote_host.trim();
                    let Some(port) = remote_port.trim().parse::<u16>().ok()
                        .filter(|p| *p > 0 && !host.is_empty())
                    else {
                        self.form_error =
                            Some("Enter the destination address and a port from 1 to 65535.".into());
                        return;
                    };
                    Some(format!("{host}:{port}"))
                };
                self.form_error = None;

                let save_reconnect = self.editing_id.is_none() || self.reconnect_chosen;
                let target_id = if let Some(edit_id) = self.editing_id.take() {
                    if let Some(r) = self.rules.iter_mut().find(|r| r.id == edit_id) {
                        // Only creation generates a label. Editing may explicitly clear it.
                        r.label = label;
                        r.rule_type = rule_type;
                        r.host_id = Some(host_id.clone());
                        r.host_label = host_label;
                        r.bind_addr = bind;
                        r.local_port = parsed_local_port;
                        r.remote_target = remote_target;
                        r.auto_start = auto_start;
                    }
                    edit_id
                } else {
                    let new_id = uuid::Uuid::new_v4().to_string();
                    let clean_label = trim_js(&label);
                    let final_label = if clean_label.is_empty() {
                        match remote_target.as_ref() {
                            Some(target) if rule_type != ForwardRuleType::Dynamic => format!(
                                "{}:{parsed_local_port} → {target}",
                                rule_type.short_label()
                            ),
                            _ => format!("SOCKS:{parsed_local_port}"),
                        }
                    } else {
                        clean_label.to_string()
                    };
                    self.rules.push(PortForwardRuleItem {
                        id: new_id.clone(),
                        label: final_label,
                        rule_type,
                        host_label,
                        host_id: Some(host_id),
                        bind_addr: bind,
                        local_port: parsed_local_port,
                        created_at: chrono::Utc::now().timestamp_millis(),
                        remote_target,
                        active: false,
                        auto_start,
                    });
                    self.selected_id = Some(new_id.clone());
                    new_id
                };
                if save_reconnect {
                    self.rule_auto_reconnect.insert(target_id, auto_reconnect);
                }
                self.aside_open = false;
            }
            PortForwardAction::RequestDelete(id) => self.delete_target = Some(id),
            PortForwardAction::CancelDelete => {
                if !self.deleting {
                    self.delete_target = None;
                }
            }
            PortForwardAction::Delete(id) => {
                self.delete_target = None;
                self.deleting = false;
                self.rules.retain(|r| r.id != id);
                self.rule_auto_reconnect.remove(&id);
                self.live.remove(&id);
                if self.selected_id.as_ref() == Some(&id) {
                    self.selected_id = None;
                }
                if self.editing_id.as_deref() == Some(id.as_str()) {
                    // Context Edit can leave a different row selected. Electron's
                    // confirmDeleteRule closes the editor and clears that selection too.
                    self.apply(PortForwardAction::CloseAside);
                }
            }
            PortForwardAction::Duplicate(id) => {
                if let Some(orig) = self.rules.iter().find(|r| r.id == id).cloned() {
                    let new_id = uuid::Uuid::new_v4().to_string();
                    let mut copy = orig;
                    copy.id = new_id.clone();
                    copy.label = format!("{} (Copy)", copy.label);
                    copy.active = false;
                    copy.created_at = chrono::Utc::now().timestamp_millis();
                    self.selected_id = Some(new_id.clone());
                    if let Some(value) = self.rule_auto_reconnect.get(&id).copied() {
                        self.rule_auto_reconnect.insert(new_id, value);
                    }
                    self.rules.push(copy);
                }
            }
            PortForwardAction::OpenListMenu(view) => {
                self.list_menu = if self.list_menu == Some(view) {
                    None
                } else {
                    Some(view)
                };
                self.new_menu_open = false;
            }
            PortForwardAction::SelectView(list) => {
                self.list_mode = list;
                self.list_menu = None;
            }
            PortForwardAction::SelectSort(sort) => {
                self.sort_mode = sort;
                self.list_menu = None;
            }
            PortForwardAction::MoveRule { source, target, after } => {
                if !search_is_blank(&self.search_query) || source == target {
                    return;
                }
                let Some(from) = self.rules.iter().position(|r| r.id == source) else {
                    return;
                };
                let Some(to) = self.rules.iter().position(|r| r.id == target) else {
                    return;
                };
                // Positions refer to the original collection, even in a sorted view.
                let rule = self.rules.remove(from);
                self.rules.insert(to - usize::from(from < to) + usize::from(after), rule);
                self.sort_mode = PortForwardSortMode::Manual;
            }
            PortForwardAction::ToggleListMode => {
                self.list_mode = !self.list_mode;
                self.new_menu_open = false;
            }
            PortForwardAction::CycleSortMode => {
                self.sort_mode = self.sort_mode.next();
                self.new_menu_open = false;
            }
            PortForwardAction::CycleSearchFilter => {
                self.search_query.clear();
                self.search_rev = self.search_rev.wrapping_add(1);
            }
            PortForwardAction::SetSearchQuery(q) => {
                self.search_query = q;
            }
            PortForwardAction::ClearSearch => {
                self.search_query.clear();
                self.search_rev = self.search_rev.wrapping_add(1);
            }
            PortForwardAction::ToggleNewMenu => {
                self.new_menu_open = !self.new_menu_open;
                self.list_menu = None;
            }
            PortForwardAction::ClosePopovers => {
                self.list_menu = None;
                self.new_menu_open = false;
            }
        }
    }
}

