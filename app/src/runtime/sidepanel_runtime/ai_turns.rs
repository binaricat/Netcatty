//! Catty AI streaming SSE, session-scoped safety approvals (`06d-024`), and MCP bridge
//! methods for `LiveSidePanelController`.

use super::*;

impl LiveSidePanelController {
    // The controller also backs ordinary Vault and settings windows. Build
    // the HTTP pool only on first AI use. Leave failures retryable and never
    // hold the initialization lock over an await.
    pub(super) fn ai_service(&self) -> Result<Arc<CattyAiService>, TransportError> {
        let mut slot = self.ai_service.write();
        if let Some(service) = slot.as_ref() {
            return Ok(service.clone());
        }
        let service = Arc::new(CattyAiService::new()?);
        *slot = Some(service.clone());
        Ok(service)
    }

    pub fn set_ai_tool_executor(&self, executor: ToolExecutorFn) -> Result<(), TransportError> {
        self.ai_service()?.set_tool_executor(executor);
        Ok(())
    }

    pub fn register_mcp_server(&self, cfg: McpServerConfig) -> Result<(), TransportError> {
        self.ai_service()?.register_mcp_server(cfg);
        Ok(())
    }

    pub async fn list_ai_models(&self, provider_id: &str) -> Result<Vec<AiModelInfo>, TransportError> {
        self.ai_service()?.list_models(provider_id).await
    }

    pub async fn list_mcp_tools(&self) -> Result<Vec<McpToolSpec>, TransportError> {
        self.ai_service()?.list_mcp_tools().await
    }

    pub async fn invoke_mcp_tool(
        &self,
        server: &str,
        tool: &str,
        args: serde_json::Value,
    ) -> Result<serde_json::Value, TransportError> {
        self.ai_service()?.invoke_mcp_tool(server, tool, args).await
    }

    /// Start a streaming Catty AI turn with cancellation tracking.
    pub async fn start_ai_turn(
        &self,
        request: AiTurnRequest,
    ) -> Result<async_channel::Receiver<AiStreamChunk>, TransportError> {
        let service = self.ai_service()?;
        self.stop_ai_turn();
        let cancel = CancellationToken::new();
        *self.active_ai_cancel.write() = Some(cancel.clone());
        service.stream_turn(request, cancel).await
    }

    /// Unified stop entry point canceling any in-flight AI turn.
    pub fn stop_ai_turn(&self) {
        self.stop_ai_turn_for_session(None);
    }

    /// Stop an active AI turn and clear ONLY pending approvals scoped to `chat_session_id`
    /// (or all pending approvals when `None`), leaving concurrent chats undisturbed (`06d-024`).
    pub fn stop_ai_turn_for_session(&self, chat_session_id: Option<&str>) {
        match chat_session_id {
            Some(sid) => {
                if let Some(cancel) = self.active_ai_cancels.write().remove(sid) {
                    cancel.cancel();
                }
                let mut removed = Vec::new();
                self.pending_ai_approvals.write().retain(|_, pending| {
                    let drop_it = pending.chat_session_id.as_deref() == Some(sid);
                    if drop_it {
                        removed.push(pending.clone());
                    }
                    !drop_it
                });
                for pending in removed {
                    pending.decide(false);
                }
            }
            None => {
                if let Some(cancel) = self.active_ai_cancel.write().take() {
                    cancel.cancel();
                }
                for (_, cancel) in self.active_ai_cancels.write().drain() {
                    cancel.cancel();
                }
                for (_, pending) in self.pending_ai_approvals.write().drain() {
                    pending.decide(false);
                }
            }
        }
        netcatty_transport::ai::approval_gate::global_approval_gate()
            .clear_all_pending_approvals(chat_session_id);
    }

    /// Record a `ToolApprovalRequired` callback emitted by `AiStreamChunk` for UI confirmation.
    pub fn register_ai_approval(
        &self,
        tool_call_id: String,
        tool_name: String,
        arguments_json: String,
        respond: async_channel::Sender<bool>,
    ) {
        self.register_ai_approval_for_session(tool_call_id, tool_name, arguments_json, None, respond);
    }

    /// Record a session-scoped `ToolApprovalRequired` callback (`06d-024`).
    pub fn register_ai_approval_for_session(
        &self,
        tool_call_id: String,
        tool_name: String,
        arguments_json: String,
        chat_session_id: Option<String>,
        respond: async_channel::Sender<bool>,
    ) {
        self.pending_ai_approvals.write().insert(
            tool_call_id.clone(),
            PendingAiApproval {
                tool_call_id,
                tool_name,
                arguments_json,
                chat_session_id,
                respond,
            },
        );
    }

    /// Resolve a pending tool approval card (`true` = Allow, `false` = Deny).
    pub fn decide_ai_approval(&self, tool_call_id: &str, allow: bool) -> bool {
        if let Some(pending) = self.pending_ai_approvals.write().remove(tool_call_id) {
            pending.decide(allow);
            return true;
        }
        false
    }
}
