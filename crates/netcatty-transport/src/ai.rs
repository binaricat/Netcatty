//! Catty AI streaming client (`reqwest` SSE for OpenAI, Anthropic, Google Gemini,
//! OpenAI-Compatible), safety policy (`Observer`/`Confirm`/`Auto`), stateful UTF-8 SSE
//! decoder, base-URL normalizer, 2-line prompt readiness detector, and MCP stdio/HTTP
//! JSON-RPC bridge with IP/secret redaction (#15 #15).

#[path = "ai_approval_gate.rs"]
pub mod approval_gate;
#[path = "ai_desktop_frame.rs"]
mod desktop_frame;
pub use desktop_frame::{desktop_frame_sender, DesktopFrame};
#[path = "ai_permission_grants.rs"]
pub mod permission_grants;
#[path = "ai_safety.rs"]
pub mod safety;
#[path = "ai_session_queue.rs"]
pub mod session_queue;
#[path = "ai_shell_grant.rs"]
pub mod shell_grant;
#[path = "ai_timeouts.rs"]
mod timeouts;
#[path = "ai_tool_integrity.rs"]
pub mod tool_integrity;
#[path = "ai_secret_redaction.rs"]
pub mod secret_redaction;
#[path = "ai_tool_output_store.rs"]
mod tool_output_store;
pub use tool_output_store::live::{ToolOutputProfile, ToolOutputTurn};
#[path = "ai_system_prompt.rs"]
pub mod system_prompt;
#[path = "ai_tool_executors.rs"]
pub mod tool_executors;
#[path = "ai_usage.rs"]
mod usage;
use std::collections::HashMap;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
#[path = "ai_anthropic.rs"]
mod anthropic;
#[path="ai_history.rs"]
mod history;
#[path="ai_responses.rs"]
mod responses;
#[path = "ai_retry.rs"]
mod retry;
#[cfg(feature = "ollama-test")]
#[path = "ollama_test.rs"]
pub mod ollama_test;
#[path = "ai_terminal_monitor.rs"]
mod terminal_monitor;
pub use terminal_monitor::is_terminal_monitor;
#[path="ai_context_estimate.rs"]
mod context_estimate;
#[path="ai_context_live.rs"]
mod context_live;
use parking_lot::RwLock;
use regex::Regex;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, AUTHORIZATION, CONTENT_TYPE};
use reqwest::Client;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

use crate::traits::AiService;
use crate::types::{
    AiModelInfo, AiPermissionMode, AiProviderKind, AiStreamChunk, AiToolSpec, AiTurnRequest,
    McpServerConfig, McpToolSpec, TransportError,
};

// ---------------------------------------------------------------------------
// Base URL Normalizer (#15 #4614) & Stateful UTF-8 SSE Decoder (#15 #3643)
// ---------------------------------------------------------------------------


mod policy_and_decoder;
mod service_core;
mod summary_recovery;
mod service_turn;
mod service_trait_and_rounds;
mod stream_and_mcp;
mod title_finish;
pub use title_finish::TitleFinishReason;

pub use policy_and_decoder::*;
pub use service_core::parse_mcp_tool_name;
#[allow(unused_imports)]
use self::{
    policy_and_decoder::*, service_core::*, service_trait_and_rounds::*, service_turn::*, stream_and_mcp::*,
};

/// Additional sidebar sampling controls. Never inherited by title or compaction calls.
#[derive(Clone, Copy, Default)]
pub struct ChatSampling {
    pub top_p: Option<f64>,
    pub frequency_penalty: Option<f64>,
    pub presence_penalty: Option<f64>,
}

pub struct CattyAiService {
    pub sampling: ChatSampling,
    client: Client,
    mcp_servers: RwLock<HashMap<String, McpServerConfig>>,
    tool_executor: RwLock<Option<ToolExecutorFn>>,
    command_blocklist: RwLock<Option<Vec<String>>>,
    redact_mcp_output: bool,
    summary_recovery: Arc<parking_lot::Mutex<summary_recovery::FailedSummaries>>,
    summary_chat: Option<String>,
    successful_summary: Arc<parking_lot::Mutex<summary_recovery::SuccessfulSummary>>,
    summary_epoch: Option<u64>,
    privacy_bridge: Arc<crate::ai_model_privacy::PolicyModelPrivacyBridge>,
}


#[cfg(test)]
#[path = "ai_job_tests.rs"]
mod job_tests;

#[cfg(all(test, unix))]
#[path = "ai_mcp_stdio_tests.rs"]
mod mcp_stdio_tests;


#[cfg(test)]
#[path = "ai/ai_tests.rs"]
mod ai_tests;
