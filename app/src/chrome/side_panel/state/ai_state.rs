use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AiAgentKind {
    Catty,
    Codex,
    Claude,
}

impl AiAgentKind {
    #[allow(dead_code)]
    pub const ALL: &'static [Self] = &[Self::Catty, Self::Codex, Self::Claude];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Catty => "catty",
            Self::Codex => "codex",
            Self::Claude => "claude",
        }
    }

    #[allow(dead_code)]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Catty => "Catty",
            Self::Codex => "Codex",
            Self::Claude => "Claude",
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Catty => "Catty Agent",
            Self::Codex => "Codex",
            Self::Claude => "Claude Code",
        }
    }

    pub const fn models(self) -> &'static [&'static str] {
        let _ = self;
        &[]
    }

    pub const fn default_model(self) -> &'static str {
        let _ = self;
        ""
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AiPermissionMode {
    Observer,
    Confirm,
    Auto,
}

pub(crate) struct ChatPermissionChanged(pub std::path::PathBuf, pub AiPermissionMode);
impl gpui_kit::Global for ChatPermissionChanged {}

impl AiPermissionMode {
    pub(crate) fn from_setting(value:&str)->Self {
        match value { "observer"=>Self::Observer,"auto"=>Self::Auto,_=>Self::Confirm }
    }
    pub(crate) const fn setting(self)->&'static str {
        match self { Self::Observer=>"observer",Self::Auto=>"auto",Self::Confirm=>"confirm" }
    }
    #[allow(dead_code)]
    pub const ALL: &'static [Self] = &[Self::Observer, Self::Confirm, Self::Auto];

    #[allow(dead_code)]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Observer => "Observer",
            Self::Confirm => "Confirm",
            Self::Auto => "Auto",
        }
    }

    pub const fn subtitle(self) -> &'static str {
        match self {
            Self::Observer => "Read-only",
            Self::Confirm => "Ask writes",
            Self::Auto => "Full access",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiMessageRole {
    User,
    Assistant,
    Tool,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiToolApprovalStatus {
    Pending,
    Allowed,
    Denied,
}

impl AiToolApprovalStatus {
    #[allow(dead_code)]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pending => "Awaiting approval",
            Self::Allowed => "Allowed",
            Self::Denied => "Denied",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiToolApproval {
    pub id: String,
    pub tool_name: String,
    pub command: String,
    pub risk_level: String,
    pub status: AiToolApprovalStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AiMessageTokenUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_tokens: Option<u64>,
    pub reasoning_tokens: Option<u64>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiMessageActivityKind {
    PlanUpdate,
    WebSearch,
    FileChange,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiMessageActivity {
    pub kind: AiMessageActivityKind,
    pub label: String,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfiguredAiProvider {
    pub id: String,
    pub provider_type: String,
    pub name: String,
    pub api_key: String,
    pub base_url: String,
    pub default_model: String,
    pub models: Vec<String>,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiChatMessage {
    pub id: String,
    pub role: AiMessageRole,
    pub content: String,
    pub thinking: Option<String>,
    pub thinking_elapsed_secs: Option<u64>,
    pub thinking_expanded: bool,
    pub streaming: bool,
    pub status_text: Option<String>,
    pub error_message: Option<String>,
    pub tool_call: Option<AiToolApproval>,
    pub tool_expanded: bool,
    pub activities: Vec<AiMessageActivity>,
    pub activities_expanded: bool,
    pub token_usage: Option<AiMessageTokenUsage>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiSessionSummary {
    pub id: String,
    pub title: String,
    pub agent: AiAgentKind,
    pub updated_at: String,
    pub message_count: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AiChatPanelState {
    pub(crate) plugin: Option<super::super::ai_chat::plugin_panel::Binding>,
    pub(crate) has_mentionable_notes: bool,
    pub(crate) mention_hosts: Vec<super::super::ai_chat::mention::Host>,
    pub(crate) read_tools: Option<crate::shell::ai_context::ReadToolBridge>,
    pub terminal_scope: String,
    pub(crate) locations:super::super::ai_chat::global_rows::Locations,
    pub(crate) chat_scope:super::super::ai_chat::history_scope::ChatScope,
    pub(crate) workspace_owner: Option<gpui_kit::WeakEntity<crate::shell::NetcattyShell>>,
    pub settings_dir: Option<std::path::PathBuf>,
    pub vault_dir: Option<std::path::PathBuf>,
    pub agent: AiAgentKind,
    pub configured_providers: Vec<ConfiguredAiProvider>,
    pub active_provider_id: Option<String>,
    pub model_id: String,
    pub thinking_level: String,
    pub permission_mode: AiPermissionMode,
    pub context_usage_pct: Option<f32>,
    pub model_picker_view_providers: bool,
    pub messages: Vec<AiChatMessage>,
    pub history_drawer_open: bool,
    pub history_scope_global: bool,
    pub history_search_query: String,
    pub agent_menu_open: bool,
    pub model_menu_open: bool,
    pub thinking_menu_open: bool,
    pub permission_menu_open: bool,
    pub attach_menu_open: bool,
    pub mention_menu_open: bool,
    pub slash_menu_open: bool,
    pub attachments: Vec<String>,
    pub sessions: Vec<AiSessionSummary>,
    pub active_session_id: String,
    pub draft_prompt_chips: Vec<String>,
    pub next_msg_seq: u32,
    pub status_notice: Option<String>,
}

impl AiChatPanelState {
    pub fn close_all_menus(&mut self) {
        self.agent_menu_open = false;
        self.model_menu_open = false;
        self.model_picker_view_providers = false;
        self.thinking_menu_open = false;
        self.permission_menu_open = false;
        self.attach_menu_open = false;
        self.mention_menu_open = false;
        self.slash_menu_open = false;
    }

    #[allow(dead_code)]
    pub fn is_streaming(&self) -> bool {
        self.messages.iter().any(|m| m.streaming)
    }

    pub fn has_configured_provider(&self) -> bool {
        self.configured_providers
            .iter()
            .any(|p| p.enabled && (!p.api_key.trim().is_empty() || !p.base_url.trim().is_empty()))
    }

    /// Carry over window-scoped handles and synced global configuration when switching
    /// tabs so per-tab conversation/model/session state stays isolated without losing
    /// `read_tools`, `workspace_owner`, `vault_dir`, `settings_dir`, providers, or
    /// global permission mode.
    pub(super) fn inherit_window_context_from(&mut self, prev: &Self) {
        self.read_tools = prev.read_tools.clone();
        self.workspace_owner = prev.workspace_owner.clone();
        self.vault_dir = prev.vault_dir.clone();
        self.settings_dir = prev.settings_dir.clone();
        self.locations = prev.locations.clone();
        self.mention_hosts = prev.mention_hosts.clone();
        self.has_mentionable_notes = prev.has_mentionable_notes;
        self.plugin = prev.plugin.clone();
        self.configured_providers = prev.configured_providers.clone();
        self.permission_mode = prev.permission_mode;
    }
}

impl Default for AiChatPanelState {
    fn default() -> Self {
        Self {
            plugin: None,
            terminal_scope: String::new(),
            chat_scope:Default::default(),
            locations:Default::default(),
            has_mentionable_notes: false,
            mention_hosts: Vec::new(),
            read_tools: None,
            workspace_owner: None,
            settings_dir: None,
            vault_dir: None,
            agent: AiAgentKind::Catty,
            configured_providers: Vec::new(),
            active_provider_id: None,
            model_id: String::new(),
            thinking_level: String::new(),
            permission_mode: AiPermissionMode::Confirm,
            context_usage_pct: None,
            model_picker_view_providers: false,
            messages: Vec::new(),
            history_drawer_open: false,
            history_scope_global: false,
            history_search_query: String::new(),
            agent_menu_open: false,
            model_menu_open: false,
            thinking_menu_open: false,
            permission_menu_open: false,
            attach_menu_open: false,
            mention_menu_open: false,
            slash_menu_open: false,
            attachments: Vec::new(),
            sessions: Vec::new(),
            active_session_id: String::new(),
            draft_prompt_chips: Vec::new(),
            next_msg_seq: 1,
            status_notice: None,
        }
    }
}

// ---------------------------------------------------------------------------
// Tool 7: System Manager (all 8 tabs)
// ---------------------------------------------------------------------------

