use super::*;

impl CattyAiService {
    pub fn new() -> Result<Self, TransportError> {
        let client = crate::http_proxy::apply_http_network_proxy(
            Client::builder().user_agent("Netcatty-GPUI-Catty/1.0"),
        )?
        .build()
        .map_err(|e| TransportError::Connect(format!("failed to build AI HTTP client: {e}")))?;
        Ok(Self {
            sampling: ChatSampling::default(),
            client,
            mcp_servers: RwLock::new(HashMap::new()),
            tool_executor: RwLock::new(None),
            command_blocklist: RwLock::new(None),
            redact_mcp_output: true,
            summary_recovery: Default::default(),
            summary_chat: None,
            successful_summary: Default::default(),
            summary_epoch: None,
            privacy_bridge: Arc::new(crate::ai_model_privacy::PolicyModelPrivacyBridge::new()),
        })
    }

    pub fn set_privacy_config(
        &self,
        config: Option<netcatty_domain::ai_privacy::AiPrivacyConfig>,
    ) -> Result<(), String> {
        if config.as_ref().is_some_and(|policy| policy.enabled) { self.clear_successful_summary(); }
        let result = self.privacy_bridge.set_policy(config);
        if result.is_err() { self.clear_successful_summary(); }
        result
    }

    pub fn mark_privacy_invalid(&self) {
        self.clear_successful_summary();
        self.privacy_bridge.mark_invalid();
    }

    pub fn privacy_bridge(&self) -> Arc<crate::ai_model_privacy::PolicyModelPrivacyBridge> {
        self.privacy_bridge.clone()
    }

    /// A chat turn reuses the connection pool and live privacy policy, but
    /// receives its own tool registry and command policy.
    pub fn for_chat_turn(&self, blocklist: Option<Vec<String>>, chat_id: &str) -> Self {
        self.for_scoped_chat_turn(blocklist, chat_id, None, "")
    }

    /// Successful memoization is opt-in with an explicit trusted local profile
    /// and target scope. Unscoped callers still get the existing failure cache.
    pub fn for_scoped_chat_turn(&self, blocklist: Option<Vec<String>>, chat_id: &str, profile: Option<&std::path::Path>, scope: &str) -> Self {
        let summary_scope = profile.and_then(|path| summary_recovery::success_scope(path, scope, chat_id));
        let summary_epoch = self.successful_summary.lock().begin(summary_scope);
        Self {
            sampling: ChatSampling::default(),
            client: self.client.clone(),
            mcp_servers: RwLock::new(HashMap::new()),
            tool_executor: RwLock::new(self.tool_executor.read().clone()),
            command_blocklist: RwLock::new(blocklist),
            redact_mcp_output: self.redact_mcp_output,
            summary_recovery: self.summary_recovery.clone(),
            summary_chat: (!chat_id.is_empty()).then(|| chat_id.to_owned()),
            successful_summary: self.successful_summary.clone(),
            summary_epoch,
            privacy_bridge: self.privacy_bridge.clone(),
        }
    }

    pub fn clear_successful_summary(&self) {
        self.successful_summary.lock().clear();
    }

    pub fn set_command_blocklist(&self, blocklist: Option<Vec<String>>) {
        *self.command_blocklist.write() = blocklist;
    }

    pub fn register_mcp_server(&self, cfg: McpServerConfig) {
        let name = match &cfg {
            McpServerConfig::Stdio { name, .. } | McpServerConfig::Http { name, .. } => {
                name.clone()
            }
        };
        self.mcp_servers.write().insert(name, cfg);
    }

    /// Atomically replace the registered MCP client servers with the enabled set (`AI-04`).
    pub fn sync_mcp_servers(&self, servers: Vec<McpServerConfig>) {
        let mut map = self.mcp_servers.write();
        map.clear();
        for cfg in servers {
            let name = match &cfg {
                McpServerConfig::Stdio { name, .. } | McpServerConfig::Http { name, .. } => {
                    name.clone()
                }
            };
            map.insert(name, cfg);
        }
    }

    pub fn set_tool_executor(&self, executor: ToolExecutorFn) {
        *self.tool_executor.write() = Some(executor);
    }
}

/// Split a namespaced MCP tool name (`mcp__<server>__<tool>`) into `(server, tool)` (`AI-04`).
pub fn parse_mcp_tool_name(name: &str) -> Option<(&str, &str)> {
    let rest = name.strip_prefix("mcp__")?;
    let (server, tool) = rest.split_once("__")?;
    if server.is_empty() || tool.is_empty() {
        return None;
    }
    Some((server, tool))
}

pub(super) async fn discover_mcp_tool_specs(
    client: &Client,
    servers: &HashMap<String, McpServerConfig>,
    per_server_timeout: Duration,
) -> Vec<AiToolSpec> {
    let mut specs = Vec::new();
    for (server_name, cfg) in servers {
        let Ok(Ok(result)) = tokio::time::timeout(
            per_server_timeout,
            mcp_jsonrpc_call(client, cfg, "tools/list", json!({})),
        )
        .await
        else {
            continue;
        };
        let Some(arr) = result.get("tools").and_then(Value::as_array) else {
            continue;
        };
        for t in arr {
            let Some(tool_name) = t.get("name").and_then(Value::as_str).filter(|s| !s.is_empty())
            else {
                continue;
            };
            let read_only = t
                .get("annotations")
                .and_then(|a| a.get("readOnlyHint"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            specs.push(AiToolSpec {
                name: format!("mcp__{server_name}__{tool_name}"),
                description: t
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                parameters_schema: t
                    .get("inputSchema")
                    .cloned()
                    .unwrap_or_else(|| json!({"type": "object", "properties": {}})),
                is_write_tool: !read_only,
            });
        }
    }
    specs
}

pub(super) async fn invoke_mcp_tool_direct(
    client: &Client,
    servers: &HashMap<String, McpServerConfig>,
    redact_output: bool,
    server: &str,
    tool: &str,
    args: Value,
) -> Result<String, String> {
    let cfg = servers
        .get(server)
        .ok_or_else(|| format!("MCP server '{server}' not registered"))?;
    let mut res = mcp_jsonrpc_call(
        client,
        cfg,
        "tools/call",
        json!({ "name": tool, "arguments": args }),
    )
    .await
    .map_err(|e| e.to_string())?;
    if redact_output {
        redact_json_strings(&mut res);
    }
    Ok(res.to_string())
}

/// Per-turn read-only tool result deduplication (`AI-06`, mirroring `toolResultDedup.ts`).
pub(super) struct TurnToolDedup {
    pub(super) turn_number: u32,
    pub(super) cache: HashMap<String, (u32, String)>,
}

impl TurnToolDedup {
    pub(super) fn new() -> Self {
        Self {
            turn_number: 1,
            cache: HashMap::new(),
        }
    }

    pub(super) fn check(&self, fingerprint: &str) -> Option<(u32, &str)> {
        self.cache
            .get(fingerprint)
            .map(|(turn, tool)| (*turn, tool.as_str()))
    }

    pub(super) fn remember(&mut self, tool_name: &str, fingerprint: &str) {
        self.cache
            .insert(fingerprint.to_string(), (self.turn_number, tool_name.to_string()));
    }

    pub(super) fn build_cached_notice(turn: u32, tool_name: &str) -> String {
        format!("[cached] same as turn {turn} for {tool_name}")
    }
}

/// Run a bounded 90s automatic pre-turn compaction summary call (`AI-06`).
pub(super) async fn run_pre_turn_compaction_summary(
    client: &Client,
    request: &AiTurnRequest,
    summary_input: &context_live::SummaryInput,
    cancel: &CancellationToken,
) -> Option<String> {
    let mut compact_req = request.clone();
    compact_req.tools.clear();
    compact_req.context_budget = None;
    compact_req.max_tokens = Some(1024);
    compact_req.system_prompt = Some(
        "Summarize the earlier conversation concisely for continuity, preserving active hosts, file paths, command outcomes, and unresolved tasks. Output plain text only."
            .into(),
    );
    compact_req.messages = vec![crate::AiMessage {
        role: "user".into(),
        content: summary_input.transcript.clone(),
        files: vec![],
        name: None,
        tool_call_id: None,
        exchanges: vec![],
        provider_continuation: None,
    }];
    let (sum_tx, sum_rx) = async_channel::bounded(64);
    let mut rejected = false;
    let res = tokio::time::timeout(
        Duration::from_secs(90),
        async {
            // The model output is collected by the step. Consume private deltas
            // concurrently so a long summary cannot block the bounded sender.
            let collect = async {
                let result = stream_single_llm_step(
                    client,
                    &compact_req,
                    ChatSampling::default(),
                    &[],
                    &sum_tx,
                    cancel,
                    Duration::from_secs(60),
                    &mut rejected,
                    true,
                    None,
                    false,
                ).await;
                drop(sum_tx);
                result
            };
            let drain = async { while sum_rx.recv().await.is_ok() {} };
            tokio::join!(collect, drain).0
        },
    )
    .await;
    match res {
        Ok(Ok(out)) => summary_recovery::valid_summary(&out, &summary_input.last_reply)
            .filter(|summary| context_live::summary_reduces_prefix(request, summary_input, summary)),
        _ => None,
    }
}
