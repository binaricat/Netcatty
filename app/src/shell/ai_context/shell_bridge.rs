use super::*;
#[cfg(all(test, feature = "ui-tests"))]
mod reuse_tests;

mod note_tools;
mod group_tools;
mod host_tools;
mod script_tools;

pub(crate) fn specs() -> Vec<AiToolSpec> {
    let environment = AiToolSpec {
        name:"get_environment".into(),
        description:"List scoped terminal sessions available to the agent. Select the target by label or hostname, then pass its sessionId to terminal_read_context. Call it again after the user opens, closes, or renames a session.".into(),
        parameters_schema:json!({"type":"object","properties":{}}),
        is_write_tool:false,
    };
    let context = AiToolSpec {
        name:"terminal_read_context".into(),
        description:"Read a bounded slice of the current terminal screen or scrollback from the active AI scope.".into(),
        parameters_schema:json!({"type":"object","properties":{
            "sessionId":{"type":"string","description":"Terminal session ID. Required when the current AI scope contains more than one terminal."},
            "range":{"type":"string","description":"Which terminal slice to read: viewport, tail, head, or lines. Defaults to viewport."},
            "startLine":{"type":"number","description":"Zero-based terminal buffer line to start from when range is lines."},
            "maxLines":{"type":"number","description":"Maximum terminal rows to return. Defaults to 80, capped at 300."}
        }}),
        is_write_tool:false,
    };
    let workspace = AiToolSpec {
        name: "workspace_get_info".into(),
        description: "Get information about the current workspace, including all terminal sessions and their connection status.".into(),
        parameters_schema: json!({"type":"object","properties":{}}),
        is_write_tool: false,
    };
    let session = AiToolSpec {
        name: "workspace_get_session_info".into(),
        description: "Get detailed information about a specific terminal or SFTP session.".into(),
        parameters_schema: json!({"type":"object","properties":{"sessionId":{"type":"string","description":"The session ID to get information about."}},"required":["sessionId"]}),
        is_write_tool: false,
    };
    let host_get = AiToolSpec {
        name: "host_get".into(),
        description: "Get host metadata from the vault.".into(),
        parameters_schema: json!({"type": "object", "properties": {"hostId": {"type": "string", "description": "Vault host ID."}}, "required": ["hostId"]}),
        is_write_tool: false,
    };
    let vault_hosts_list=AiToolSpec{name:"vault_hosts_list".into(),description:"List saved hosts in the vault (metadata only — no passwords or keys). Use when the user names a saved Netcatty host but get_environment has no matching live session. Resolve the hostId here, call host_open, then call get_environment to obtain the new sessionId. Use query with the host name the user gave, or group, to narrow the list instead of returning every host.".into(),parameters_schema:json!({"type": "object", "properties": {"query": {"type": "string", "description": "Optional case-insensitive search text. Every space-separated word must match the label, hostname, username, or tags. Does not search group."}, "group": {"type": "string", "description": "Optional group path (e.g. prod). Includes subgroups: prod matches prod/web but not production. Case-sensitive."}}}),is_write_tool:false};
    let vault_groups_list = AiToolSpec {
        name: "vault_groups_list".into(),
        description: "List vault groups and their safe default settings.".into(),
        parameters_schema: json!({"type": "object", "properties": {}}),
        is_write_tool: false,
    };
    let host_notes_get=AiToolSpec{name:"host_notes_get".into(),description:"Read host metadata notes attached to a saved host (Host Details panel — not Vault sidebar Notes). Host metadata notes on a saved host — not Vault → Notes sidebar entries.".into(),parameters_schema:json!({"type": "object", "properties": {"hostId": {"type": "string", "description": "Vault host ID."}}, "required": ["hostId"]}),is_write_tool:false};
    let identities = AiToolSpec {
        name: "vault_identities_list".into(),
        description:
            "List reusable vault identities without passwords, private keys, or passphrases.".into(),
        parameters_schema: json!({"type":"object","properties":{}}),
        is_write_tool: false,
    };
    let proxies = AiToolSpec {
        name: "vault_proxy_profiles_list".into(),
        description: "List reusable proxy profiles without credentials.".into(),
        parameters_schema: json!({"type":"object","properties":{}}),
        is_write_tool: false,
    };
    let vault_notes_list = AiToolSpec {
        name: "vault_notes_list".into(),
        description: "List notes in Vault → Notes (markdown notes visible in the vault sidebar)."
            .into(),
        parameters_schema: json!({"type": "object", "properties": {}}),
        is_write_tool: false,
    };
    let vault_notes_get = AiToolSpec {
        name: "vault_notes_get".into(),
        description: "Read or search a Vault → Notes entry by exact id, at most 6000 characters per call. Content is only the returned range, not necessarily the whole note. Follow nextOffset with expectedUpdatedAt until null for a complete read; query searches only return matching excerpts. Read every range without query before summarizing the whole note or replacing its content; never treat unread text as absent. For long notes, retain section summaries rather than repeatedly loading all ranges. If the note changed, restart.".into(),
        parameters_schema: json!({"type": "object", "properties": {"noteId": {"type": "string", "description": "Vault note ID from vault_notes_list."}, "offset": {"type": "number", "description": "Zero-based UTF-16 offset; default 0. Continue with returned nextOffset."}, "maxChars": {"type": "number", "description": "Maximum excerpt length in UTF-16 units, at least 2; default and hard cap 6000."}, "query": {"type": "string", "description": "Optional case-sensitive literal search, 1-200 UTF-16 units. Returns an excerpt starting at the next match at/after offset; matchOffset=null means no match. Keep query when continuing search."}, "expectedUpdatedAt": {"type": "number", "description": "Pass note.updatedAt from the first read on subsequent reads to detect changes; restart if it changed."}}, "required": ["noteId"]}),
        is_write_tool: false,
    };
    let snippets_list = AiToolSpec {
        name: "snippets_list".into(),
        description: "List code snippets stored in the vault.".into(),
        parameters_schema: json!({"type": "object", "properties": {}}),
        is_write_tool: false,
    };
    let snippets_get = AiToolSpec {
        name: "snippets_get".into(),
        description: "Get a single code snippet from the vault.".into(),
        parameters_schema: json!({"type": "object", "properties": {"snippetId": {"type": "string", "description": "Snippet ID."}}, "required": ["snippetId"]}),
        is_write_tool: false,
    };
    let scripts_list = AiToolSpec {
        name: "scripts_list".into(),
        description: "List automation scripts (kind=script) in the vault.".into(),
        parameters_schema: json!({"type": "object", "properties": {}}),
        is_write_tool: false,
    };
    let scripts_get = AiToolSpec {
        name: "scripts_get".into(),
        description: "Get a single automation script including JavaScript source.".into(),
        parameters_schema: json!({"type": "object", "properties": {"scriptId": {"type": "string", "description": "Automation script ID."}}, "required": ["scriptId"]}),
        is_write_tool: false,
    };
    let list_attachments = AiToolSpec {
        name: "list_attachments".into(),
        description: "List user-attached files in the current AI chat scope.".into(),
        parameters_schema: json!({"type": "object", "properties": {}}),
        is_write_tool: false,
    };
    let read_attachment = AiToolSpec {
        name: "read_attachment".into(),
        description: "Read a user-attached file from the current AI chat scope.".into(),
        parameters_schema: json!({"type": "object", "properties": {"filePath": {"type": "string", "description": "Exact local attachment path."}, "filename": {"type": "string", "description": "Attachment filename from list_attachments."}}}),
        is_write_tool: false,
    };
    let terminal_execute = AiToolSpec {
        name: "terminal_execute".into(),
        description: "Execute a short shell command in a connected terminal session in the current AI scope.".into(),
        parameters_schema: json!({
            "type": "object",
            "properties": {
                "sessionId": { "type": "string", "description": "Target terminal session ID from get_environment." },
                "command": { "type": "string", "description": "Shell command to execute." }
            },
            "required": ["sessionId", "command"]
        }),
        is_write_tool: true,
    };
    vec![
        environment,
        context,
        terminal_execute,
        workspace,
        session,
        host_get,
        vault_hosts_list,
        AiToolSpec {
            name: "host_open".into(),
            description: "Open (or reuse an existing live) terminal session for a saved vault host by hostId. Returns { ok, sessionId, hostId, reused }.".into(),
            parameters_schema: json!({
                "type": "object",
                "properties": {
                    "hostId": { "type": "string", "description": "Saved host ID from vault_hosts_list." }
                },
                "required": ["hostId"]
            }),
            is_write_tool: false,
        },
        vault_groups_list,
        host_notes_get,
        identities,
        proxies,
        vault_notes_list,
        vault_notes_get,
        snippets_list,
        snippets_get,
        scripts_list,
        scripts_get,
        list_attachments,
        read_attachment,
    ]
}

impl NetcattyShell {
    pub(crate) fn handle_ai_host_open(&mut self, args: &Value, cx: &mut Context<Self>) -> Value {
        self.open_host_for_chat(args, false, cx)
    }

    pub(in crate::shell) fn open_host_for_chat(&mut self, args:&Value, external:bool, cx:&mut Context<Self>) -> Value {
        let owner = external.then_some(
            netcatty_transport::external_mcp_loopback::http_security::EXTERNAL_MCP_CHAT_SESSION_ID,
        );
        self.open_host_in_scope(args,external,None,owner,cx)
    }

    // Filter before ranking. An out-of-scope match must not hide a second
    // eligible pane, and a connected session wins over an in-flight one.
    fn reusable_host_pane(
        &self,
        host_id: &str,
        identity: &[u8; 32],
        requested: Option<&str>,
        external: bool,
        silent: bool,
        binding: Option<&skills::ChatScope>,
        owner: Option<&str>,
        cx: &App,
    ) -> Option<(String, String, bool)> {
        use netcatty_terminal::SessionStatus as Status;
        let mut pending = None;
        for tab in &self.tabs {
            if requested.is_some_and(|id| id != tab.id) || self.catty_opened_sessions.is_silent(&tab.id) != silent {
                continue;
            }
            let Some(ws) = self.workspace_controller.get_workspace(&tab.id) else { continue };
            for sid in ws.read(cx).root.collect_session_ids() {
                let Some(status) = self.workspace_controller.sessions
                    .matching_host_status(&sid, host_id, identity, external, cx) else { continue };
                if external {
                    use netcatty_transport::external_mcp_loopback::http_security::EXTERNAL_MCP_CHAT_SESSION_ID;
                    let owner = owner.unwrap_or(EXTERNAL_MCP_CHAT_SESSION_ID);
                    if self.catty_opened_sessions.validate(owner, &sid).is_err() {
                        continue;
                    }
                }
                if binding.is_some_and(|scope| scope.workspace(self, &json!({"sessionId":sid}), cx).is_err()) {
                    continue;
                }
                match status {
                    Status::Connected => return Some((tab.id.clone(), sid, true)),
                    Status::Connecting | Status::Reconnecting if pending.is_none() => {
                        pending = Some((tab.id.clone(), sid, false));
                    }
                    _ => {}
                }
            }
        }
        pending
    }

    pub(super) fn open_host_in_scope(&mut self, args:&Value, external:bool, binding:Option<&skills::ChatScope>, owner:Option<&str>, cx:&mut Context<Self>) -> Value {
        if self.app_locked {
            return json!({"ok": false, "error": "The vault is locked."});
        }
        let host_id = args
            .get("hostId")
            .or_else(|| args.get("id"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if host_id.is_empty() {
            return json!({"ok": false, "error": "hostId is required."});
        }
        let Some(domain_host) = self
            .vault_runtime
            .as_ref()
            .and_then(|v| v.find_domain_host(host_id))
            .cloned()
        else {
            return json!({"ok": false, "error": format!("Host '{host_id}' not found in vault.")});
        };
        if let Some(reason) = self.host_execution_error("", host_id) {
            return json!({"ok": false, "error": reason});
        }
        let ui_host = crate::runtime::vault_runtime::domain_host_to_ui(&domain_host);
        if matches!(ui_host.protocol, HostProtocol::Rdp | HostProtocol::Vnc) {
            return json!({"ok": false, "error": "host_open only supports terminal hosts."});
        }
        let is_local = ui_host.protocol == HostProtocol::Local;
        let probe_spec = if is_local {
            let mut config = netcatty_transport::LocalPtyConfig {
                session_id: "probe".into(),
                ..Default::default()
            };
            crate::runtime::local_shell::configure(
                &mut config,
                Some(&domain_host),
                self.settings_runtime.as_ref(),
            );
            Some(crate::runtime::terminal_runtime::TerminalLaunchSpec::Local(config))
        } else {
            self.terminal_destination_launch("probe", &ui_host, Some(&domain_host))
        };
        if probe_spec.is_none() {
            return json!({"ok": false, "error": "host_open only supports terminal hosts."});
        }
        let bound = binding.map(|b|b.origin.as_str()).filter(|id|self.is_workspace_add_target(id,cx));
        let requested=match args.get("workspaceId") {
            None=>bound,
            Some(Value::String(id)) if id=="current"=>Some(bound.unwrap_or(&self.active_tab_id)),
            Some(Value::String(id))=>Some(id.trim()),
            _=>return json!({"ok":false,"error":"Invalid workspace ID."}),
        };
        if requested.is_some_and(|id|!self.is_workspace_add_target(id,cx) || self.catty_opened_sessions.is_silent(id)){
            return json!({"ok":false,"error":"The requested workspace is not available."});
        }
        let silent = external && self.mcp_prefs().is_some_and(|s| s.mcp_silent());
        let new_tab=args["newTab"]==true || args["newTab"]=="true";
        let existing = probe_spec.as_ref()
            .filter(|_| !new_tab)
            .and_then(crate::runtime::terminal_runtime::opening_identity)
            .and_then(|identity| self.reusable_host_pane(host_id, &identity, requested, external, silent, binding, owner, cx));
        if let Some((tab_id, sid, connected)) = existing {
            if !silent {
                let workspace = self.workspace_controller.get_workspace(&tab_id).unwrap();
                self.set_active_tab_id(tab_id.clone());
                workspace.update(cx, |ws, cx| {
                    ws.wake(cx);
                    ws.set_focused(sid.clone(), cx);
                    ws.request_restore_keyboard_focus();
                });
                self.sync_desktop_visibility(true, cx);
                self.clear_tab_session_activity(&tab_id, cx);
                self.sync_host_editor_surface(cx);
                self.persist_session_tabs(cx);
                cx.notify();
            }
            return json!({
                "ok": true, "sessionId": sid, "hostId": host_id, "reused": true,
                "silent": silent, "connected": connected,
                "status": if connected { "connected" } else { "reconnecting" },
            });
        }
        if let Some(tab)=requested.filter(|_|!silent).map(str::to_owned) {
            return match self.append_workspace_targets_with_owner(&tab,false,std::slice::from_ref(&domain_host.id),external,cx){
                Ok(ids) if ids.len()==1=>json!({"ok":true,"sessionId":ids[0],"workspaceId":tab,"hostId":domain_host.id,"silent":false,"reused":false}),
                Ok(_)=>json!({"ok":false,"error":"Failed to create terminal pane."}),
                Err(error)=>json!({"ok":false,"error":error}),
            };
        }
        self.next_id_seq = self.next_id_seq.saturating_add(1);
        let tab_id = if is_local {
            format!("tab-local-{}", self.next_id_seq)
        } else {
            format!("tab-ssh-{}", self.next_id_seq)
        };
        let title = if domain_host.label.trim().is_empty() {
            domain_host.hostname.clone()
        } else {
            domain_host.label.clone()
        };
        let address = if is_local {
            Some("local".to_string())
        } else {
            Some(format!("{}:{}", domain_host.hostname, domain_host.port.unwrap_or(22)))
        };
        let tab = WorkTabItem {
            id: tab_id.clone(),
            title,
            kind: if is_local { WorkTabKind::Local } else { WorkTabKind::Ssh },
            distro: (!domain_host.os.is_empty()).then(|| domain_host.os.clone()),
            status: SessionStatus::Connecting,
            host_id: Some(domain_host.id.clone()),
            address,
        };
        self.tabs.push(tab.clone());
        if silent {
            self.catty_opened_sessions.silent_tabs.insert(tab_id.clone());
        } else {
            self.tab_order.push(tab_id.clone());
            self.active_tab_id = tab_id.clone();
        }
        self.start_tab_session(&tab, false, cx);
        let session_id = format!("sess-{tab_id}");
        if external {
            self.workspace_controller.mark_external_mcp_owned(&session_id, cx);
        }
        cx.notify();
        json!({
            "ok": true,
            "sessionId": session_id,
            "hostId": domain_host.id,
            "silent": silent,
            "reused": false
        })
    }

    pub(super) fn apply_catalog_mutation(&mut self, workspace: &str, name: &str, args: &Value, cx: &mut Context<Self>) -> Option<Value> {
        if self.app_locked {
            return Some(json!({"ok":false,"error":"The vault is locked."}));
        }
        let tab_open = external_scope::live(workspace) || self.tabs.iter().any(|tab| tab.id == workspace) || matches!(workspace, VAULT_TAB_ID | SFTP_TAB_ID);
        if !tab_open {
            return Some(json!({"ok":false,"error":"The originating workspace is closed."}));
        }
        if matches!(name, "vault_hosts_create" | "vault_hosts_update" | "vault_hosts_delete" | "host_notes_set") {
            return Some(self.apply_host_tool(name, args, cx));
        }
        if matches!(name, "vault_groups_create" | "vault_groups_update" | "vault_groups_delete") {
            return Some(self.apply_group_tool(name, args, cx));
        }
        if matches!(name, "vault_notes_create" | "vault_notes_update" | "vault_notes_delete" | "vault_notes_import") {
            return Some(self.apply_note_tool(name, args, cx));
        }
        if matches!(name, "snippets_create" | "snippets_update" | "snippets_delete"
            | "scripts_create" | "scripts_update" | "scripts_delete" | "scripts_targets_set"
            | "host_connect_scripts_list" | "host_connect_scripts_set") {
            return Some(self.apply_script_tool(name, args, cx));
        }
        if name == "scripts_reference" {
            return Some(netcatty_domain::catty_vault_tools::script_reference());
        }
        if name == "vault_hosts_import" {
            let Some(vault) = self.vault_runtime.as_mut() else {
                return Some(json!({"ok":false,"error":"Vault is unavailable."}));
            };
            return Some(imports::hosts_import(vault, args));
        }
        let vault = self.vault_runtime.as_mut()?;
        let mut payload = vault.payload().clone();
        let value = netcatty_domain::catty_vault_tools::apply_catalog_tool(&mut payload, name, args)?;
        if value.get("ok") == Some(&Value::Bool(false)) {
            return Some(value);
        }
        if let Err(error) = vault.replace_payload(payload) {
            return Some(json!({"ok":false,"error":error.to_string()}));
        }
        Some(value)
    }

    /// Context for Electron's Catty system prompt (`cattyAgent/systemPrompt.ts`).
    /// Hosts reuse the `get_environment` payload; scope mirrors Electron's session-tab
    /// (`terminal`) vs workspace-tab (`workspace`) distinction.
    pub(crate) fn ai_system_prompt_context(
        &self,
        workspace: &str,
        permission_mode: netcatty_transport::types::AiPermissionMode,
        web_search_enabled: bool,
        cx: &App,
    ) -> netcatty_transport::ai::system_prompt::SystemPromptContext {
        use netcatty_transport::ai::system_prompt::{
            SystemPromptContext, SystemPromptHost, SystemPromptHostHop, SystemPromptPortForward,
            SystemPromptScope,
        };
        let text = |value: &Value, key: &str| -> Option<String> {
            value
                .get(key)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        let environment = self.read_chat_tool(workspace, "get_environment", &json!({}), cx);
        let hosts = environment["hosts"]
            .as_array()
            .map(|entries| {
                entries
                    .iter()
                    .map(|host| SystemPromptHost {
                        session_id: host["sessionId"].as_str().unwrap_or_default().to_string(),
                        host_id: text(host, "hostId"),
                        hostname: host["hostname"].as_str().unwrap_or_default().to_string(),
                        label: host["label"].as_str().unwrap_or_default().to_string(),
                        os: text(host, "os"),
                        username: text(host, "username"),
                        protocol: text(host, "protocol"),
                        shell_type: text(host, "shellType"),
                        device_type: text(host, "deviceType"),
                        connected: host["connected"].as_bool().unwrap_or(false),
                        host_chain: host
                            .get("hostChain")
                            .and_then(Value::as_array)
                            .map(|chain| {
                                chain
                                    .iter()
                                    .map(|hop| SystemPromptHostHop {
                                        host_id: hop["hostId"]
                                            .as_str()
                                            .unwrap_or_default()
                                            .to_string(),
                                        label: text(hop, "label"),
                                        hostname: text(hop, "hostname"),
                                    })
                                    .collect()
                            })
                            .unwrap_or_default(),
                        active_port_forwards: host
                            .get("activePortForwards")
                            .and_then(Value::as_array)
                            .map(|rules| {
                                rules
                                    .iter()
                                    .map(|rule| SystemPromptPortForward {
                                        rule_id: rule["ruleId"]
                                            .as_str()
                                            .unwrap_or_default()
                                            .to_string(),
                                        label: text(rule, "label"),
                                        forward_type: text(rule, "type"),
                                        local_port: rule
                                            .get("localPort")
                                            .and_then(Value::as_u64)
                                            .map(|port| port as u16),
                                        status: text(rule, "status"),
                                    })
                                    .collect()
                            })
                            .unwrap_or_default(),
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        let (scope_type, scope_label) = match self.tabs.iter().find(|tab| tab.id == workspace) {
            Some(tab) => {
                let explicit = self.workspace_controller.is_explicit_workspace(&tab.id)
                    || self.workspace_controller.pane_count(&tab.id, cx) > 1;
                if explicit {
                    (SystemPromptScope::Workspace, Some(tab.title.clone()))
                } else {
                    let label = hosts
                        .first()
                        .map(|host| host.label.clone())
                        .filter(|label| !label.is_empty())
                        .unwrap_or_else(|| tab.title.clone());
                    (SystemPromptScope::Terminal, Some(label))
                }
            }
            None => (SystemPromptScope::Global, None),
        };

        SystemPromptContext {
            scope_type,
            scope_label,
            hosts,
            permission_mode,
            web_search_enabled,
            // User skills and plugin context have no GPUI data source yet.
            user_skills_context: None,
            plugin_context: None,
        }
    }

    pub(in crate::shell) fn read_chat_tool(
        &self,
        workspace: &str,
        name: &str,
        args: &Value,
        cx: &App,
    ) -> Value {
        if let Some(value) = scripts::lifecycle_reply(&self.script_runner, name, args) {
            return value;
        }
        let tab = self.tabs.iter().find(|t| t.id == workspace);
        if matches!(
            name,
            "host_get"
                | "vault_hosts_list"
                | "vault_groups_list"
                | "host_notes_get"
                | "vault_identities_list"
                | "vault_proxy_profiles_list"
                | "vault_notes_list"
                | "vault_notes_get"
                | "snippets_list"
                | "snippets_get"
                | "scripts_list"
                | "scripts_get"
        ) {
            if self.app_locked {
                return json!({"ok":false,"error":"The vault is locked."});
            }
            if tab.is_none() && !external_scope::live(workspace) && !matches!(workspace, VAULT_TAB_ID | SFTP_TAB_ID) {
                return json!({"ok":false,"error":"The originating workspace is closed."});
            }
            let Some(vault) = self.vault_runtime.as_ref() else {
                return json!({"ok":false,"error":"Vault is unavailable."});
            };
            return netcatty_catty_read::read(vault.payload(), name, args);
        }
        let mut ids = if external_scope::live(workspace) {
            self.external_ids(workspace, cx)
        } else {
            tab.and_then(|tab| self.workspace_controller.get_workspace(&tab.id))
                .map(|w| w.read(cx).root.collect_session_ids())
                .unwrap_or_default()
        };
        if matches!(workspace, VAULT_TAB_ID | SFTP_TAB_ID) {
            for moved in self
                .tabs
                .iter()
                .filter(|t| self.terminal_popups.is_moved_tab(&t.id))
            {
                if let Some(ws) = self.workspace_controller.get_workspace(&moved.id) {
                    for sid in ws.read(cx).root.collect_session_ids() {
                        if !ids.contains(&sid) {
                            ids.push(sid);
                        }
                    }
                }
            }
        }
        let sessions = &self.workspace_controller.sessions;
        if matches!(
            name,
            "get_environment" | "workspace_get_info" | "workspace_get_session_info"
        ) {
            let mut hosts = Vec::new();
            for id in &ids {
                let Some(entity) = sessions.get_session(id) else {
                    continue;
                };
                let session = entity.read(cx);
                let host_id = session.host_id.as_deref().or_else(|| {
                    tab.filter(|t| id == &format!("sess-{}", t.id))
                        .and_then(|t| t.host_id.as_deref())
                });
                let vault = self.vault_runtime.as_ref();
                let host = host_id
                    .and_then(|id| vault?.find_domain_host(id))
                    .or_else(|| {
                        self.transient_hosts
                            .get(workspace)
                            .filter(|h| Some(h.id.as_str()) == host_id)
                    });
                let chain: Vec<_> = host
                    .and_then(|h| h.host_chain.as_ref())
                    .into_iter()
                    .flat_map(|c| &c.host_ids)
                    .map(|id| {
                        let mut hop = json!({"hostId":id});
                        if let Some(h) = vault.and_then(|v| v.find_domain_host(id)) {
                            hop["hostname"] = json!(h.hostname);
                            hop["label"] = json!(h.label);
                        }
                        hop
                    })
                    .collect();
                let forwards:Vec<_>=vault.into_iter().flat_map(|v|&v.payload().port_forwarding_rules)
                    .filter(|r| host_id.is_some() && r.host_id.as_deref()==host_id)
                    .filter_map(|r|{
                        let active=self.vault_subpages.port_forwarding.rules.iter().find(|item|item.id==r.id)?.active;
                        if !active{return None}
                        Some(json!({"ruleId":r.id,"label":r.label,"type":r.kind,"localPort":r.local_port,"status":"active"}))
                    }).collect();
                let device_type = if matches!(session.protocol.as_str(), "mosh" | "et") {
                    ""
                } else if netcatty_domain::host_tree::classify_distro_id(session.distro.as_deref())
                    == netcatty_domain::host_tree::DeviceClass::NetworkDevice
                {
                    "network"
                } else {
                    host.and_then(|h| h.device_type.as_deref())
                        .unwrap_or_default()
                };
                let os = if session.protocol == "local" {
                    std::env::consts::OS
                } else {
                    host.map(|h| h.os.as_str()).unwrap_or_default()
                };
                hosts.push(json!({
                    "sessionId":id, "label":session.label, "hostname":host.map(|h|h.hostname.as_str()).unwrap_or(&session.address),
                    "username":host.map(|h|h.username.as_str()).unwrap_or(&session.auth_username), "hostId":host_id.unwrap_or_default(),
                    "protocol":session.protocol, "os":os, "connected":session.status==netcatty_terminal::SessionStatus::Connected,
                    "shellType":if session.protocol=="serial"{"raw"}else{""}, "deviceType":device_type, "hostChain":chain, "activePortForwards":forwards,
                }));
            }
            // Restored tabs can have metadata before their renderer or transport exists.
            if let Some(tab) = tab.filter(|_| ids.is_empty()) {
                let host = tab.host_id.as_deref().and_then(|id| self.host_by_id(id));
                let graphical = matches!(tab.kind, WorkTabKind::Vnc | WorkTabKind::Rdp);
                let id = if graphical {
                    tab.id.clone()
                } else {
                    format!("sess-{}", tab.id)
                };
                let protocol = match tab.kind {
                    WorkTabKind::Log => None,
                    WorkTabKind::Local => Some("local"),
                    WorkTabKind::Vnc => Some("vnc"),
                    WorkTabKind::Rdp => Some("rdp"),
                    WorkTabKind::Ssh => Some(host.map(|h| h.protocol.as_str()).unwrap_or("ssh")),
                };
                if let Some(protocol) = protocol {
                    hosts.push(json!({
                    "sessionId":id, "label":tab.title, "hostname":host.map(|h|h.hostname.as_str()).or(tab.address.as_deref()).unwrap_or_default(),
                    "hostId":tab.host_id.as_deref().unwrap_or_default(), "username":host.map(|h|h.username.as_str()).unwrap_or_default(),
                    "protocol":protocol, "connected":graphical && tab.status==SessionStatus::Connected
                }));
                }
            }
            if name == "workspace_get_session_info" {
                let requested = args["sessionId"].as_str().unwrap_or_default();
                return hosts
                    .into_iter()
                    .find(|session| session["sessionId"].as_str() == Some(requested))
                    .unwrap_or_else(
                        || json!({"ok":false,"error":format!("Session not found: {requested}")}),
                    );
            }
            let mut tunnel_ids = BTreeSet::new();
            let tunnels: Vec<_> = hosts
                .iter()
                .filter_map(|host| host["activePortForwards"].as_array())
                .flatten()
                .filter_map(|rule| rule["ruleId"].as_str())
                .filter(|id| tunnel_ids.insert(*id))
                .map(|id| json!({"tunnelId":id, "status":"active"}))
                .collect();
            if name == "workspace_get_info" {
                let split = tab.filter(|_| ids.len() > 1);
                return json!({"workspaceId":split.map(|tab| &tab.id),"workspaceName":split.map(|tab| &tab.title),"sessions":hosts,"activePortForwardTunnels":tunnels});
            }
            return json!({"environment":"netcatty-terminal","description":"Terminal sessions available in the current chat scope.","hostCount":hosts.len(),"hosts":hosts,"activePortForwardTunnels":tunnels});
        }
        if name == "portforward_tunnels_list" {
            use netcatty_transport::types::PortForwardStatus;
            let service = self.saved_forwards.read(cx).service.clone();
            let rules = &self.vault_subpages.port_forwarding.rules;
            let tunnels: Vec<Value> = service
                .tracked_rule_ids()
                .into_iter()
                .filter_map(|rule_id| {
                    let state = service.rule_state(&rule_id)?;
                    let mut tunnel = json!({
                        "ruleId": rule_id,
                        "tunnelId": rule_id,
                        "type": rules
                            .iter()
                            .find(|rule| rule.id == rule_id)
                            .map(|rule| match rule.rule_type {
                                crate::chrome::vault::port_forwarding::ForwardRuleType::Local => "local",
                                crate::chrome::vault::port_forwarding::ForwardRuleType::Remote => "remote",
                                crate::chrome::vault::port_forwarding::ForwardRuleType::Dynamic => "dynamic",
                            })
                            .unwrap_or("local"),
                        "status": match state.status {
                            PortForwardStatus::Inactive => "inactive",
                            PortForwardStatus::Connecting => "connecting",
                            PortForwardStatus::Active => "active",
                            PortForwardStatus::Reconnecting => "reconnecting",
                            PortForwardStatus::Error => "error",
                        },
                    });
                    if let Some(error) = state.error {
                        tunnel["error"] = json!(error);
                    }
                    Some(tunnel)
                })
                .collect();
            return json!({"ok": true, "tunnels": tunnels});
        }
        if name != "terminal_read_context" {
            return json!({"ok":false,"error":"Tool unavailable."});
        }
        if let Some(tab) = tab.filter(|t| ids.is_empty() && t.kind != WorkTabKind::Log) {
            let graphical = matches!(tab.kind, WorkTabKind::Vnc | WorkTabKind::Rdp);
            let id = if graphical {
                tab.id.clone()
            } else {
                format!("sess-{}", tab.id)
            };
            if args["sessionId"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .is_none_or(|requested| requested == id)
            {
                let error = if graphical {
                    "Graphical sessions do not have a terminal screen."
                } else {
                    "This terminal session has no readable buffer yet."
                };
                return json!({"ok":false,"error":error});
            }
        }
        let target = args["sessionId"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| (ids.len() == 1).then(|| ids[0].as_str()));
        let Some(target) = target else {
            return json!({"ok":false,"error":"Specify one terminal session from the current AI scope."});
        };
        let Some(entity) = ids
            .iter()
            .find(|id| id.as_str() == target)
            .and_then(|id| sessions.get_session(id))
        else {
            return json!({"ok":false,"error":format!("Terminal session \"{target}\" is not in the current AI scope.")});
        };
        let session = entity.read(cx);
        if ["vnc", "rdp"]
            .iter()
            .any(|s| session.protocol.eq_ignore_ascii_case(s))
        {
            return json!({"ok":false,"error":"Graphical sessions do not have a terminal screen."});
        }
        let range = match args["range"].as_str() {
            Some(value @ ("tail" | "head" | "lines")) => value,
            _ => "viewport",
        };
        let limit = args["maxLines"]
            .as_f64()
            .map(|v| v.round().clamp(1., 300.) as usize)
            .unwrap_or(80);
        let start = args["startLine"].as_f64().unwrap_or_default().floor() as usize;
        let detached = self.terminal_popups.get_by_attach_session(target).is_some()
            || tab.is_some_and(|t| self.terminal_popups.is_moved_tab(&t.id));
        let mut result = json!(session.engine.read_screen_context(range, start, limit));
        result["ok"] = json!(true);
        result["sessionId"] = json!(target);
        result["label"] = json!(session.label);
        result["range"] = json!(range);
        result["detached"] = json!(detached);
        result["source"] = json!(if detached { "popup" } else { "live" });
        result
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod host_open_tests {
    use super::super::*;
    use crate::shell::ui_test_support::window;
    use netcatty_domain::models::{BuiltInHostProtocol, Host, HostProtocol};

    #[::core::prelude::v1::test]
    pub(super) fn host_open_rejects_rdp_and_vnc_hosts() {
        let root = std::env::temp_dir().join(format!("netcatty-hostopen-{}", uuid::Uuid::new_v4()));
        let (_app, shell, mut ui) = window(&root);
        ui.update(|_window, cx| {
            shell.update(cx, |shell, cx| {
                let rdp_host = Host {
                    id: "rdp-1".into(),
                    label: "Win RDP".into(),
                    hostname: "10.0.0.10".into(),
                    port: Some(3389),
                    username: "admin".into(),
                    protocol: Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Rdp)),
                    ..Default::default()
                };
                let vnc_host = Host {
                    id: "vnc-1".into(),
                    label: "Lab VNC".into(),
                    hostname: "10.0.0.11".into(),
                    port: Some(5900),
                    username: String::new(),
                    protocol: Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Vnc)),
                    ..Default::default()
                };
                let vr = shell.vault_runtime.as_mut().unwrap();
                vr.upsert_host(rdp_host).unwrap();
                vr.upsert_host(vnc_host).unwrap();

                let tabs_before = shell.tabs.len();
                let rdp_res = shell.handle_ai_host_open(&json!({ "hostId": "rdp-1" }), cx);
                assert_eq!(rdp_res["ok"], json!(false));
                assert_eq!(shell.tabs.len(), tabs_before);

                let vnc_res = shell.handle_ai_host_open(&json!({ "hostId": "vnc-1" }), cx);
                assert_eq!(vnc_res["ok"], json!(false));
                assert_eq!(shell.tabs.len(), tabs_before);
            });
        });
        let _ = std::fs::remove_dir_all(root);
    }

    #[::core::prelude::v1::test]
    fn detached_popup_terminal_is_readable_via_terminal_read_context() {
        let root = std::env::temp_dir().join(format!("netcatty-popup-ctx-{}", uuid::Uuid::new_v4()));
        let (_app, shell, mut ui) = window(&root);
        ui.update(|_window, cx| {
            shell.update(cx, |shell, cx| {
                let vr = shell.vault_runtime.as_mut().unwrap();
                vr.upsert_host(Host {
                    id: "popup-host".into(),
                    label: "Popup Host".into(),
                    hostname: "localhost".into(),
                    protocol: Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Local)),
                    local_shell: Some("/bin/cat".into()),
                    ..Default::default()
                })
                .unwrap();
                shell.groups = vr.to_ui_host_groups();
                let tab_id = shell
                    .create_workspace_targets(false, &["popup-host".into()], cx)
                    .unwrap()
                    .unwrap();
                let sid = shell
                    .workspace_controller
                    .focused_session_id(&tab_id, cx)
                    .unwrap();
                let session = shell
                    .workspace_controller
                    .sessions
                    .get_session(&sid)
                    .unwrap();
                session.read(cx).engine.feed_bytes(b"popup-screen-marker\r\n");
                shell
                    .terminal_popups
                    .register(
                        Some("popup-1".into()),
                        Some(sid.clone()),
                        tab_id.clone(),
                        "Popup Host".into(),
                        true,
                        None,
                    )
                    .unwrap();

                let res = shell.read_chat_tool(
                    VAULT_TAB_ID,
                    "terminal_read_context",
                    &json!({ "sessionId": sid }),
                    cx,
                );
                assert_eq!(res["ok"], json!(true), "res={res}");
                assert_eq!(res["detached"], json!(true));
                assert_eq!(res["source"], json!("popup"));
                assert!(
                    res.to_string().contains("popup-screen-marker"),
                    "res={res}"
                );
            });
        });
        let _ = std::fs::remove_dir_all(root);
    }
}
