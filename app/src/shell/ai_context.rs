//! Read-only Catty tools bound to the workspace that submitted the turn.
use crate::chrome::side_panel::ai_chat::attachments::{self, ChatFile};
mod batch_jobs;
pub(crate) mod bulk;
pub(crate) mod external_scope;
mod files;
pub(super) mod session_lifetime;
mod skills;
pub(crate) use files::{OpenedSessionOwnership, ReconnectBudget};
pub(crate) use files::{SFTP_EXPIRED, SftpTurn};
mod imports;
pub(crate) mod jobs;
mod port_forward_tools;
mod remote_desktop_tools;

#[cfg(test)]
pub(super) fn exercise_desktop_audit(
    controller: &crate::runtime::rdp_vnc_runtime::LiveRemoteDesktopController,
    id: &str,
) {
    use remote_desktop_tools::{act, DesktopSession};
    let session = DesktopSession {
        id: id.into(), label: "Écran".into(), hostname: "localhost".into(),
        protocol: "vnc".into(), connected: true,
    };
    tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap().block_on(async {
        let cancel = CancellationToken::new();
        let args = json!({"actions":[{"type":"wait","ms":80},{"type":"wait","ms":20}],"captureAfter":false});
        let (result, _) = tokio::join!(
            act(controller, &session, "audit-chat", &args, None, &cancel),
            async { tokio::time::sleep(std::time::Duration::from_millis(10)).await; cancel.cancel(); }
        );
        assert_eq!(result["code"], "USER_PREEMPTED");
        assert_eq!(result["completedActions"], 1);
    });
}
mod scripts;
mod snippet_run;
use super::*;
use netcatty_transport::ai::{ToolExecutorFn, ToolOutputProfile, ToolOutputTurn};
use netcatty_transport::types::AiToolSpec;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

struct ReadRequest {
    sftp: Option<Arc<SftpTurn>>,
    screen: Option<async_channel::Sender<netcatty_transport::ai::DesktopFrame>>,
    job: Option<jobs::JobRequest>,
    outputs: Option<Arc<ToolOutputTurn>>,
    files: Arc<Vec<ChatFile>>,
    workspace: String,
    chat_id: String,
    name: String,
    arguments: Value,
    cancel: CancellationToken,
    reply: async_channel::Sender<Value>,
}

impl NetcattyShell {
    fn command_policy(
        &self,
        require_synced_mode: bool,
    ) -> Result<(netcatty_transport::types::AiPermissionMode, Vec<String>), String> {
        use crate::chrome::side_panel::state::AiPermissionMode;
        use netcatty_transport::types::AiPermissionMode as Mode;
        let dir = self
            .settings_runtime
            .as_ref()
            .ok_or("Command policy is unavailable.")?
            .root_dir();
        let settings = crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(dir.into())
            .map_err(|_| "Command policy is unavailable.")?;
        if require_synced_mode
            && AiPermissionMode::from_setting(&settings.settings().ai.global_permission_mode)
                != self.side_panel_state.ai.permission_mode
        {
            return Err("Terminal permission changed. Request approval again.".into());
        }
        let rules = &settings.settings().ai.command_blocklist;
        let blocklist = if rules.is_empty() {
            netcatty_transport::ai::safety::default_command_blocklist()
        } else {
            crate::chrome::settings::migrate_legacy_command_blocklist(rules)
        };
        let mode = match self.side_panel_state.ai.permission_mode {
            AiPermissionMode::Observer => Mode::Observer,
            AiPermissionMode::Confirm => Mode::Confirm,
            AiPermissionMode::Auto => Mode::Auto,
        };
        Ok((mode, blocklist))
    }

    fn dispatch_visible_command(
        &mut self,
        request: &ReadRequest,
        command: String,
        snippet_id: Option<String>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        use netcatty_transport::ai::tool_executors::{ExecutorContext, preflight_terminal_execute};

        let id = request.arguments["sessionId"].as_str().unwrap_or_default();
        self.ensure_session_scope(&request.workspace, id, cx)?;
        let info = self.read_chat_tool(&request.workspace, "workspace_get_info", &json!({}), cx);
        let context = ExecutorContext {
            workspace_id: info["workspaceId"].as_str().map(str::to_owned),
            workspace_name: info["workspaceName"].as_str().map(str::to_owned),
            sessions: serde_json::from_value(info["sessions"].clone())
                .map_err(|_| "Terminal scope is unavailable.")?,
        };
        let (mode, blocklist) = self.command_policy(false)?;
        let is_network_device =
            preflight_terminal_execute(&context, Some(&blocklist), mode, id, &command)?;
        if request.cancel.is_cancelled() || request.reply.is_closed() {
            return Err("Turn stopped.".into());
        }
        if is_network_device {
            let transport = self
                .workspace_controller
                .sessions
                .get_transport(id)
                .ok_or_else(|| "Terminal session is not connected.".to_string())?;
            let line = format!("{}\r", command.trim_end_matches(['\r', '\n']));
            let session_id = id.to_owned();
            let reply = request.reply.clone();
            let cancel = request.cancel.clone();
            crate::tokio_bridge::TokioRuntime::handle(cx).spawn(async move {
                let write_res = tokio::select! {
                    _ = cancel.cancelled() => return,
                    _ = reply.closed() => return,
                    res = transport.write(bytes::Bytes::from(line)) => res,
                };
                let mut value = match write_res {
                    Ok(()) => json!({"ok":true,"stdout":"","stderr":"","exitCode":serde_json::Value::Null}),
                    Err(error) => json!({"ok":false,"error":error.to_string()}),
                };
                if let Some(snippet) = snippet_id {
                    let mut wrapper = json!({"ok":value["ok"], "snippetId":snippet, "kind":"snippet"});
                    if let Some(error) = value.get("error") {
                        wrapper["error"] = error.clone();
                    }
                    wrapper["result"] = value;
                    value = wrapper;
                }
                value["sessionId"] = json!(session_id);
                value["command"] = json!(command);
                let _ = reply.try_send(value);
            });
            return Ok(());
        }
        let output = self
            .workspace_controller
            .sessions
            .run_visible_command(id, &command, cx)?;
        let session_id = id.to_owned();
        let reply = request.reply.clone();
        let cancel = request.cancel.clone();
        crate::tokio_bridge::TokioRuntime::handle(cx).spawn(async move {
            let result = tokio::select! {
                _ = cancel.cancelled() => return,
                _ = reply.closed() => return,
                output = output.recv() => output.unwrap_or_else(|_| Err("Terminal command interrupted or disconnected.".into())),
            };
            let mut value = match result {
                Ok(out) => json!({"ok":true,"stdout":out.stdout,"stderr":out.stderr,"exitCode":out.exit_code}),
                Err(error) => {
                    if error.contains("SHELL_READINESS_UNKNOWN") || error.contains("not at an idle") {
                        json!({"ok":false,"code":"SHELL_READINESS_UNKNOWN","error":error,"stdout":"","stderr":""})
                    } else {
                        json!({"ok":false,"error":error})
                    }
                }
            };
            if let Some(snippet) = snippet_id {
                let mut wrapper = json!({"ok":value["ok"], "snippetId":snippet, "kind":"snippet"});
                if let Some(error) = value.get("error") {
                    wrapper["error"] = error.clone();
                }
                wrapper["result"] = value;
                value = wrapper;
            }
            value["sessionId"] = json!(session_id);
            value["command"] = json!(command);
            let _ = reply.try_send(value);
        });
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ReadToolBridge(
    async_channel::Sender<ReadRequest>,
    pub(crate) u64,
    Option<std::path::PathBuf>,
    Option<gpui_kit::WeakEntity<NetcattyShell>>,
    Option<ToolOutputProfile>,
    Option<jobs::Profile>,
    session_lifetime::ActivityTracker,
    Option<async_channel::Sender<ExternalMcpCallEnvelope>>,
);

impl PartialEq for ReadToolBridge {
    fn eq(&self, rhs: &Self) -> bool {
        self.0.same_channel(&rhs.0)
    }
}

struct ExternalMcpCallEnvelope {
    scope: Option<Arc<skills::ChatScope>>,
    tool_name: String,
    arguments: Value,
    reply: async_channel::Sender<Result<Value, String>>,
}

struct ExternalMcpShellDispatcher {
    scope: Option<Arc<skills::ChatScope>>,
    tx: async_channel::Sender<ExternalMcpCallEnvelope>,
}

#[async_trait::async_trait]
impl netcatty_transport::external_mcp_loopback::ExternalMcpToolDispatcher
    for ExternalMcpShellDispatcher
{
    async fn call_tool(
        &self,
        _mcp_session_id: &str,
        name: &str,
        arguments: Value,
    ) -> Result<Value, String> {
        let arguments = if let Some(scope) = &self.scope {
            scope.prepare(name, arguments)?
        } else {
            arguments
        };
        if name == "echo" {
            let text = arguments
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            return Ok(Value::String(text));
        }
        let (reply_tx, reply_rx) = async_channel::bounded(1);
        self.tx
            .send(ExternalMcpCallEnvelope {
                scope: self.scope.clone(),
                tool_name: name.to_string(),
                arguments,
                reply: reply_tx,
            })
            .await
            .map_err(|_| "Netcatty window is unavailable.".to_string())?;
        reply_rx
            .recv()
            .await
            .map_err(|_| "External MCP call cancelled.".to_string())?
    }
}

pub(super) fn install_external_mcp_dispatcher(
    bridge: &mut ReadToolBridge,
    cx: &mut Context<NetcattyShell>,
) {
    use netcatty_transport::external_mcp_loopback::http_security::EXTERNAL_MCP_CHAT_SESSION_ID;
    use netcatty_transport::external_mcp_loopback::progressive::{
        is_write_tool, requires_fresh_approval,
    };
    use netcatty_transport::types::AiPermissionMode;

    external_scope::install(cx);
    let read_bridge = bridge.clone();
    let (tx, rx) = async_channel::bounded::<ExternalMcpCallEnvelope>(32);
    let sender = tx.downgrade();
    bridge.7 = Some(tx.clone());
    netcatty_transport::external_mcp_loopback::shared().set_dispatcher(Some(Arc::new(
        ExternalMcpShellDispatcher { tx, scope: None },
    )));

    let dispatcher = cx.spawn(async move |shell, cx| {
        let batches = Arc::new(batch_jobs::Batches::default());
        while let Ok(env) = rx.recv().await {
            let batches = batches.clone();
            let scope=env.scope;
            let chat=scope.as_ref().map_or_else(||EXTERNAL_MCP_CHAT_SESSION_ID.to_owned(),|s|s.chat.clone());
            let tool_name = env.tool_name.clone();
            let args = env.arguments.clone();
            let reply = env.reply.clone();
            let read_bridge = read_bridge.clone();

            // 1. Check app lock, permission mode, and optional approval gate on UI thread.
            let gate = shell.update(cx, |shell, cx| {
                if shell.app_locked || (scope.is_none() && !external_scope::live(EXTERNAL_MCP_CHAT_SESSION_ID)) || reply.is_closed() {
                    return Err("Netcatty is locked.".to_string());
                }
                let (mode, blocklist) = shell.command_policy(true)?;
                let workspace=if let Some(binding)=&scope {
                    if binding.mode!=mode {return Err("Chat permission changed.".into());}
                    binding.route(shell,&read_bridge,&tool_name,&args,cx)?
                }else{EXTERNAL_MCP_CHAT_SESSION_ID.to_owned()};
                if let Some(sid) = args["sessionId"].as_str() {
                    shell.ensure_session_scope(&workspace,sid,cx)?;
                }
                if is_write_tool(&tool_name) && mode == AiPermissionMode::Observer {
                    return Err(
                        "Operation denied: permission mode is \"observer\" (read-only). Switch to Confirm or Auto mode in Netcatty Settings -> AI to allow write operations."
                            .to_string(),
                    );
                }

                // All-or-nothing preflight for bulk tools BEFORE prompting for approval.
                if matches!(
                    tool_name.as_str(),
                    "terminal_execute_bulk" | "terminal_start_bulk"
                ) {
                    let single = if tool_name == "terminal_start_bulk" {
                        "terminal_start"
                    } else {
                        "terminal_execute"
                    };
                    let req = bulk::parse_bulk_request(&args, single)?;
                    bulk::preflight_bulk_targets(&req, &blocklist, |sid| {
                        shell.ensure_session_scope(EXTERNAL_MCP_CHAT_SESSION_ID,sid,cx)?;
                        if shell.workspace_controller.sessions.get_transport(sid).is_some() {
                            Ok(())
                        } else {
                            Err("session not found or disconnected".into())
                        }
                    })?;
                }

                let sensitive_read = matches!(tool_name.as_str(), "sftp_list" | "sftp_read_file" | "sftp_stat" | "sftp_home");
                let needs_approval = (is_write_tool(&tool_name) || sensitive_read) && mode == AiPermissionMode::Confirm;
                let fresh_only = scope.is_some() || requires_fresh_approval(&tool_name);
                let already_granted =
                    !fresh_only && shell.external_mcp_always_allowed.contains(&tool_name);

                if needs_approval && !already_granted {
                    let (dec_tx, dec_rx) = async_channel::bounded(1);
                    let preview = serde_json::to_string(&args).unwrap_or_default();
                    let truncated = if preview.len() > 240 {
                        format!("{}...", &preview[..preview.floor_char_boundary(240)])
                    } else {
                        preview
                    };
                    let target_label = if scope.is_some(){
                        format!("Skills · {}",args["sessionId"].as_str().unwrap_or("Netcatty"))
                    }else if matches!(
                        tool_name.as_str(),
                        "terminal_execute_bulk" | "terminal_start_bulk"
                    ) {
                        let n = args["sessionIds"].as_array().map(|a| a.len()).unwrap_or(0);
                        format!("Bulk fan-out ({n} targets, fresh approval required)")
                    } else {
                        String::new()
                    };
                    shell.notify_external_approval(&tool_name,cx);
                    shell.pending_external_mcp_approvals.push(
                        crate::chrome::overlays::PendingExternalMcpApproval {
                            id: uuid::Uuid::new_v4().to_string(),
                            tool_name: tool_name.clone(),
                            arguments_preview: truncated,
                            target_label,
                            requires_fresh_approval: fresh_only,
                            respond: dec_tx,
                        },
                    );
                    cx.notify();
                    Ok((mode,workspace,Some(dec_rx)))
                } else {
                    Ok((mode,workspace,None))
                }
            });

            let (approved_mode, workspace, decision_rx) = match gate {
                Ok(Ok(rx)) => rx,
                Ok(Err(err)) => {
                    let _ = reply.try_send(Err(err));
                    continue;
                }
                Err(_) => break,
            };

            let activity = read_bridge.6.begin(&args);
            let shell_weak = shell.clone();
            let cancel = scope.as_ref().map_or_else(||netcatty_transport::external_mcp_loopback::shared().child_token(),|s|s.cancel.clone());
            let jobs = if matches!(tool_name.as_str(),"terminal_start"|"terminal_poll"|"terminal_stop"|"terminal_start_bulk"|"terminal_poll_bulk"|"terminal_stop_bulk") {
                cx.update(|app|read_bridge.job_executor(&workspace, &chat, cancel.clone(), Default::default(), app))
            } else { None };
            cx.spawn(async move |cx| {
                let _activity = activity;
                let mut remember = false;
                if let Some(dec_rx) = decision_rx {
                    let decision = tokio::select! {
                        result=dec_rx.recv()=>result.unwrap_or(crate::chrome::overlays::ExternalMcpApprovalDecision::Deny),
                        _=async { tokio::select!{_=cancel.cancelled()=>(),_=reply.closed()=>()} }=>{
                            dec_rx.close();
                            let _=shell_weak.update(cx,|shell,cx|{
                                shell.pending_external_mcp_approvals.retain(|p|!p.respond.is_closed());
                                cx.notify();
                            });
                            return;
                        }
                    };
                    match decision {
                        crate::chrome::overlays::ExternalMcpApprovalDecision::Deny => {
                            let _ = reply.try_send(Err(format!(
                                "Operation denied by user: {tool_name}"
                            )));
                            return;
                        }
                        crate::chrome::overlays::ExternalMcpApprovalDecision::AlwaysAllow => {
                            remember = scope.is_none() && !requires_fresh_approval(&tool_name);
                        }
                        crate::chrome::overlays::ExternalMcpApprovalDecision::ApproveOnce => {}
                    }
                }

                if reply.is_closed() || cancel.is_cancelled() || (scope.is_none() && !external_scope::live(EXTERNAL_MCP_CHAT_SESSION_ID)) {
                    return;
                }
                if !shell_weak.update(cx, |shell,cx| {
                    if scope.as_ref().is_some_and(|s|s.route(shell,&read_bridge,&tool_name,&args,cx).as_ref()!=Ok(&workspace)){return false;}
                    if shell.app_locked || !shell.command_policy(true).is_ok_and(|(mode,_)|mode==approved_mode) {
                        return false;
                    }
                    if remember {
                        shell.external_mcp_always_allowed.insert(tool_name.clone());
                    }
                    true
                }).unwrap_or(false) {
                    let _ = reply.try_send(Err("Permission changed. Request approval again.".into()));
                    return;
                }
                if let Some(binding)=&scope {
                    if let Ok(Some(value))=shell_weak.update(cx,|s,cx|binding.local(s,&tool_name,&args,cx)){
                        let _=reply.try_send(Ok(value));
                        return;
                    }
                }
                if let Some((execute,_)) = jobs {
                    use netcatty_transport::ai::{JobAction, JobPermission};
                    let permission = if approved_mode == AiPermissionMode::Auto {JobPermission::Automatic} else {JobPermission::Manual};
                    let result = if tool_name.ends_with("_bulk") {
                        batches.execute(&execute,&tool_name,&args,permission).await
                    } else {
                        let action = match tool_name.as_str() {
                            "terminal_poll" => JobAction::Poll,
                            "terminal_stop" => JobAction::Stop,
                            _ => JobAction::Start(permission),
                        };
                        execute(action,args).await.and_then(|s|serde_json::from_str(&s).map_err(|e|e.to_string()))
                    };
                    let _ = reply.try_send(result);
                    return;
                }
                if tool_name == "terminal_execute_bulk" {
                    let single = "terminal_execute";
                    let req = match bulk::parse_bulk_request(&args, single) {
                        Ok(r) => r,
                        Err(e) => {
                            let _ = reply.try_send(Err(e));
                            return;
                        }
                    };
                    let transports = shell_weak.update(cx, |shell, cx| {
                        let (_, blocklist) = shell.command_policy(false)?;
                        bulk::preflight_bulk_targets(&req, &blocklist, |sid| shell.ensure_session_scope(EXTERNAL_MCP_CHAT_SESSION_ID,sid,cx))?;
                        let mut out = Vec::with_capacity(req.session_ids.len());
                        for sid in &req.session_ids {
                            let tr = shell
                                .workspace_controller
                                .sessions
                                .get_transport(sid)
                                .ok_or_else(|| format!("Session '{sid}' disconnected"))?;
                            out.push((sid.clone(), tr));
                        }
                        Ok::<_, String>(out)
                    });
                    let transports = match transports {
                        Ok(Ok(t)) => t,
                        Ok(Err(e)) => {
                            let _ = reply.try_send(Err(e));
                            return;
                        }
                        Err(_) => {
                            let _ = reply.try_send(Err("Netcatty window unavailable".into()));
                            return;
                        }
                    };
                    let cmd = req.command.clone();
                    let futs = transports.into_iter().map(|(sid, tr)| {
                        let cmd = cmd.clone();
                        async move {
                            match tr.exec_one_shot(&cmd).await {
                                Ok(out) => bulk::BulkTargetResult {
                                    session_id: sid,
                                    ok: out.exit_code == 0,
                                    exit_code: Some(out.exit_code),
                                    output: if out.stderr.is_empty() {
                                        out.stdout
                                    } else {
                                        format!("{}{}", out.stdout, out.stderr)
                                    },
                                    error: None,
                                },
                                Err(e) => bulk::BulkTargetResult {
                                    session_id: sid,
                                    ok: false,
                                    exit_code: None,
                                    output: String::new(),
                                    error: Some(e.to_string()),
                                },
                            }
                        }
                    });
                    let results = futures::future::join_all(futs).await;
                    let _ = reply.try_send(Ok(bulk::format_bulk_results(&results)));
                    return;
                }

                // Delegate all other scoped tools through ReadToolBridge.
                let (r_tx, r_rx) = async_channel::bounded(1);
                let sftp = cx.update(|app| read_bridge.sftp_turn(&workspace, app));
                let req = ReadRequest {
                    sftp,
                    screen: None,
                    job: None,
                    outputs: None,
                    files: scope.as_ref().map(|s|s.files.clone()).unwrap_or_default(),
                    workspace,
                    chat_id: chat,
                    name: tool_name.clone(),
                    arguments: args,
                    cancel,
                    reply: r_tx,
                };
                if read_bridge.0.send(req).await.is_err() {
                    let _ = reply.try_send(Err("Tool bridge unavailable.".into()));
                    return;
                }
                match r_rx.recv().await {
                    Ok(mut val) => {
                        if scope.is_some() && tool_name=="read_attachment" && netcatty_transport::external_mcp_loopback::shared().privacy().enabled {
                            if let Some(row)=val.as_object_mut(){row.remove("base64Data");}
                        }
                        if val.get("ok") == Some(&Value::Bool(false)) {
                            let err = val
                                .get("error")
                                .and_then(Value::as_str)
                                .unwrap_or("Tool execution failed")
                                .to_string();
                            let _ = reply.try_send(Err(err));
                        } else {
                            let _ = reply.try_send(Ok(val));
                        }
                    }
                    Err(_) => {
                        let _ = reply.try_send(Err("Tool bridge closed.".into()));
                    }
                }
            })
            .detach();
        }
    });
    own_listener(sender, dispatcher, cx);
}

// The global dispatcher and outstanding replies can retain senders after a
// window closes. A listener waiting for another message must not outlive the
// shell or keep a pending receive alive during executor shutdown.
fn own_listener<T: 'static>(
    sender: async_channel::WeakSender<T>,
    listener: Task<()>,
    cx: &mut Context<NetcattyShell>,
) {
    // Dropping a task schedules cancellation. Close the channel first so an
    // outstanding dispatcher cannot queue requests in the intervening turn.
    let shutdown = sender.clone();
    let mut pending = Some(listener);
    let quit = cx.on_app_quit(move |_, _| {
        if let Some(sender) = shutdown.upgrade() { sender.close(); }
        drop(pending.take());
        std::future::ready(())
    });
    cx.on_release(move |_, _| {
        if let Some(sender) = sender.upgrade() { sender.close(); }
        drop(quit);
    }).detach();
}

#[cfg(all(test, feature = "ui-tests"))]
impl ReadToolBridge {
    pub(super) fn listener_status(&self) -> (bool, bool) {
        (self.0.is_closed(), self.7.as_ref().expect("installed dispatcher").is_closed())
    }
}

mod handlers_a;
mod handlers_b;
mod shell_bridge;

#[allow(unused_imports)]
use self::{handlers_a::*, handlers_b::*, shell_bridge::*};
pub(crate) use shell_bridge::specs;
