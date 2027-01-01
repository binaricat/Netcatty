//! The originating window constructs this binding. Tool arguments are never
//! used to select a different chat or supply its attachment list.
use super::*;
#[cfg(all(test, unix, feature = "ui-tests"))]
#[path = "skills_tests.rs"]
mod tests;
use netcatty_transport::{
    external_mcp_loopback::ExternalMcpToolDispatcher, types::AiPermissionMode,
};

pub(super) struct ChatScope {
    pub(super) chat: String,
    pub(super) origin: String,
    pub(super) cancel: CancellationToken,
    pub(super) files: Arc<Vec<ChatFile>>,
    pub(super) mode: AiPermissionMode,
    pub(super) use_mcp: bool,
    initial: Vec<String>,
}

impl ReadToolBridge {
    pub(crate) fn skills_dispatcher(
        &self,
        workspace: &str,
        chat: &str,
        files: Vec<ChatFile>,
        mode: AiPermissionMode,
        use_mcp: bool,
        cancel: CancellationToken,
        cx: &App,
    ) -> Result<Arc<dyn ExternalMcpToolDispatcher>, String> {
        let shell = self
            .3
            .as_ref()
            .and_then(|s| s.upgrade())
            .ok_or("Chat window unavailable")?;
        let shell = shell.read(cx);
        if shell.app_locked || chat.is_empty() || external_scope::is_external_chat(chat) {
            return Err("Chat is unavailable".into());
        }
        let initial = shell
            .workspace_controller
            .get_workspace(workspace)
            .map(|w| w.read(cx).root.collect_session_ids())
            .unwrap_or_default();
        let scope = ChatScope {
            chat: chat.into(),
            origin: workspace.into(),
            files: Arc::new(files),
            mode,
            use_mcp,
            cancel,
            initial,
        };
        scope.workspace(shell, &Value::Null, cx)?;
        Ok(Arc::new(ExternalMcpShellDispatcher {
            tx: self.7.clone().ok_or("Tool bridge unavailable")?,
            scope: Some(Arc::new(scope)),
        }))
    }
}

impl ChatScope {
    pub(super) fn workspace(
        &self,
        s: &NetcattyShell,
        args: &Value,
        cx: &App,
    ) -> Result<String, String> {
        if self.cancel.is_cancelled()
            || s.app_locked
            || (!matches!(self.origin.as_str(), VAULT_TAB_ID | SFTP_TAB_ID)
                && !s.tabs.iter().any(|t| t.id == self.origin))
        {
            return Err("The originating chat is unavailable.".into());
        }
        let Some(id) = args["sessionId"].as_str() else {
            return Ok(self.origin.clone());
        };
        if self.initial.iter().any(|sid| sid == id)
            && s.ensure_session_scope(&self.origin, id, cx).is_ok()
        {
            return Ok(self.origin.clone());
        }
        s.catty_opened_sessions.validate(&self.chat, id)?;
        s.session_tab(id, cx)
            .ok_or_else(|| "Session is closed.".into())
    }

    pub(super) fn environment(&self, s: &NetcattyShell, cx: &App) -> Value {
        let mut ids = self.initial.clone();
        for tab in &s.tabs {
            if let Some(w) = s.workspace_controller.get_workspace(&tab.id) {
                for id in w.read(cx).root.collect_session_ids() {
                    if !ids.contains(&id)
                        && s.catty_opened_sessions.validate(&self.chat, &id).is_ok()
                    {
                        ids.push(id);
                    }
                }
            }
        }
        let mut hosts = Vec::new();
        let mut tunnels = std::collections::BTreeSet::new();
        for id in ids {
            let args = json!({"sessionId":id});
            let Ok(workspace) = self.workspace(s, &args, cx) else {
                continue;
            };
            let row = s.read_chat_tool(&workspace, "workspace_get_session_info", &args, cx);
            if row["sessionId"] == id {
                for rule in row["activePortForwards"].as_array().into_iter().flatten() {
                    if let Some(key) = rule["ruleId"].as_str() {
                        tunnels.insert(key.to_owned());
                    }
                }
                hosts.push(row);
            }
        }
        let tunnels = tunnels
            .into_iter()
            .map(|id| json!({"tunnelId":id,"status":"active"}))
            .collect::<Vec<_>>();
        json!({"environment":"netcatty-terminal","hostCount":hosts.len(),"hosts":hosts,"activePortForwardTunnels":tunnels})
    }

    pub(super) fn prepare(&self, name: &str, mut args: Value) -> Result<Value, String> {
        if self.cancel.is_cancelled() {
            return Err("Turn stopped.".into());
        }
        // HTTP dispatch already checks the MCP session's loaded tools. Only
        // CLI turns need the additional, narrower command catalog.
        if !self.use_mcp && !netcatty_transport::external_mcp_loopback::cli::is_command_tool(name) {
            return Err("Not a CLI command.".into());
        }
        let fields = args.as_object_mut().ok_or("Invalid tool arguments")?;
        if fields.contains_key("sessionIds") && !matches!(name, "terminal_execute_bulk" | "terminal_start_bulk") {
            return Err("Chat and terminal scope are assigned by Netcatty.".into());
        }
        for key in [
            "chatSessionId",
            "scopedSessionIds",
            "scope",
            "permissionMode",
        ] {
            if fields.contains_key(key) {
                return Err("Chat and terminal scope are assigned by Netcatty.".into());
            }
        }
        if fields.contains_key("workspaceId") && name != "host_open" {
            return Err("Only host_open supports workspace placement".into());
        }
        if let Some(index) = fields.remove("attachmentIndex") {
            if name != "vault_notes_import"
                || fields.contains_key("content")
                || fields.contains_key("documents")
            {
                return Err("Choose a single note input".into());
            }
            let index = index
                .as_u64()
                .and_then(|v| usize::try_from(v).ok())
                .ok_or("Invalid attachment index")?;
            let item = self
                .files
                .get(index)
                .ok_or("Attachment not registered for this chat")?;
            let filename = &item.file.filename;
            let suffix = filename
                .rsplit_once('.')
                .map(|(_, ext)| ext.to_ascii_lowercase())
                .unwrap_or_default();
            if !matches!(suffix.as_str(), "md" | "markdown") || item.size > 1024 * 1024 {
                return Err("Choose a Markdown attachment up to 1 MiB".into());
            }
            let row = attachments::read(
                std::slice::from_ref(item),
                "read_attachment",
                &json!({"filename":filename,"maxBytes":1024*1024}),
            );
            let text = row["text"].as_str().ok_or("Markdown text is unavailable")?;
            if text.len() > 1024 * 1024 || text.encode_utf16().count() > 512_000 {
                return Err("Markdown attachment exceeds import limit".into());
            }
            fields.insert("content".into(), text.into());
            fields.insert("fileName".into(), filename.as_str().into());
        }
        Ok(args)
    }
}

impl ChatScope {
    pub(super) fn route(
        &self,
        s: &NetcattyShell,
        bridge: &ReadToolBridge,
        name: &str,
        args: &Value,
        cx: &App,
    ) -> Result<String, String> {
        let sid = match name {
            "terminal_execute_bulk" | "terminal_start_bulk" => {
                let single = name.trim_end_matches("_bulk");
                let targets = bulk::parse_bulk_request(args, single)?;
                for id in targets.session_ids {
                    if self.workspace(s, &json!({"sessionId":id}), cx)? != self.origin {
                        return Err("Bulk targets must belong to the originating workspace.".into());
                    }
                }
                return Ok(self.origin.clone());
            }
            "terminal_poll" | "terminal_stop" => {
                let scope = bridge
                    .5
                    .as_ref()
                    .and_then(|jobs| jobs.current_scope(&self.chat))
                    .ok_or("Job unavailable")?;
                s.workspace_controller
                    .sessions
                    .job_session_for_chat(&scope, args["jobId"].as_str().ok_or("Missing job ID")?)
                    .ok_or("Job unavailable")?
            }
            "scripts_run_pause" | "scripts_run_resume" | "scripts_run_stop" => {
                s.script_runner
                    .get_run(args["runId"].as_str().ok_or("Missing run ID")?)
                    .ok_or("Run unavailable")?
                    .summary()
                    .session_id
            }
            _ => return self.workspace(s, args, cx),
        };
        self.workspace(s, &json!({"sessionId":sid}), cx)
    }

    pub(super) fn local(
        &self,
        s: &mut NetcattyShell,
        name: &str,
        args: &Value,
        cx: &mut Context<NetcattyShell>,
    ) -> Option<Value> {
        match name {
            "get_environment" => Some(self.environment(s, cx)),
            "host_open" => {
                let result = s.open_host_in_scope(args, false, Some(self), None, cx);
                if result["reused"] == false {
                    if let Some(id) = result["sessionId"].as_str() {
                        s.catty_opened_sessions.register(&self.chat, id);
                        s.track_ai_session(id, cx);
                    }
                }
                Some(result)
            }
            "scripts_runs_list" => {
                let mut reply = scripts::lifecycle_reply(&s.script_runner, name, args)?;
                if let Some(rows) = reply["runs"].as_array_mut() {
                    rows.retain(|row| {
                        row["sessionId"].is_string() && self.workspace(s, row, cx).is_ok()
                    });
                }
                Some(reply)
            }
            _ => None,
        }
    }
}
