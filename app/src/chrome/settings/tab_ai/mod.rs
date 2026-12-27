//! Settings -> AI tab (`SettingsAITab.tsx` & `components/settings/tabs/ai/*`).
//!
//! All 5 official sub-tabs:
//! 1. Providers -- 16 official presets, `AddProviderModal` two-pane searchable catalog,
//!    mutually-exclusive `ProviderCard` activation, `ProviderConfigForm` (12+ fields,
//!    OS-keychain `enc:v1:` API keys & custom headers, `ProviderHeadersEditor`, live
//!    `ModelSelector` with `/models` discovery + context-window metadata, connection probe)
//! 2. Agents -- managed external CLI agents
//! 3. Tool Access -- tool integration mode, inbound External MCP Server host, AI Privacy
//! 4. Web Search -- search provider presets & encrypted key
//! 5. Safety -- execution guardrails, command blocklist, permission grants

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::process::Command;
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_domain::storage::SecretStore;
use netcatty_forms::{NcInput, NcInputSize};
use netcatty_ui::prelude::*;
use serde_json::{Map, Value, json};

use crate::chrome::settings::sections::{
    render_select_dropdown, render_toggle, section_block, section_header,
    setting_card, setting_row, view_value_cb,
};
use crate::chrome::settings::{
    AiSubTab, LocalAiProvider, MAX_AI_COMMAND_TIMEOUT_SEC, MAX_AI_MAX_ITERATIONS,
    MAX_AI_TOOL_OUTPUT_MAX_CHARS, MIN_AI_TOOL_OUTPUT_MAX_CHARS, McpServerConfig,
    McpServerTransport, SettingsWindowView, official_default_command_blocklist,
};
use crate::theme::{MONO_FONT_FAMILY, hsl};
use crate::tokio_bridge::TokioRuntime;
use crate::ui_bridge::{UiInputRegistry, to_ui_tokens};

// ============================================================================
// Encrypted Credential Storage (`enc:v1:` via OS Keychain + AES-256-GCM)
// ============================================================================


mod agent_fields;
mod agents_section;
pub(crate) mod codex_auth;
mod catalog;
pub(crate) mod sponsors;
pub(crate) mod cursor;
pub(crate) mod claude_config;
pub(crate) mod codebuddy_config;
mod managed_store;
mod credentials;
mod discovery;
mod model_manifest;
pub(crate) use model_manifest::fetch_discovered_models;
mod model_probe;
mod model_probe_result;
mod model_probe_target;
pub(super) mod external_mcp;
mod probe_and_save;
mod provider_config;
mod provider_editor;
mod provider_editor_tail;
mod provider_modals;
use super::number_stepper;
mod safety_section;
pub(super) mod blocklist;
mod provider_changes;
use provider_changes::{ProviderChange, persist_provider_change};
mod store_actions;
mod tools_section;

pub use catalog::*;
pub use credentials::*;
pub use discovery::*;
pub use provider_config::*;
pub use store_actions::{stored_provider_configs, ProbeBannerState, ProviderEditorSession};

#[allow(unused_imports)]
pub(super) use self::{
    agents_section::*,
    probe_and_save::*,
    provider_editor::*,
    provider_editor_tail::*,
    provider_modals::*,
    safety_section::*,
    store_actions::*,
    tools_section::*,
};

#[path = "../provider_badges.rs"]
mod provider_badges;
pub(crate) use provider_badges::render_provider_icon_badge;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use store_actions::{provider_store_exists, simulate_late_input};
