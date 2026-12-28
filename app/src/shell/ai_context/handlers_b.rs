use super::*;

impl ReadToolBridge {
    pub(in crate::shell) fn install(activity: session_lifetime::ActivityTracker, profile:Option<std::path::PathBuf>,cx: &mut Context<NetcattyShell>) -> Self {
        let (tx, rx) = async_channel::bounded::<ReadRequest>(16);
        let listener = cx.spawn(async move |shell, cx| {
            while let Ok(request) = rx.recv().await {
                if request.cancel.is_cancelled() {
                    continue;
                }
                if let Some(job) = &request.job {
                    let Ok(result) = shell.update(cx, |shell, cx| shell.dispatch_job(&request, job, cx)) else { break };
                    let _ = request.reply.try_send(result.unwrap_or_else(|error| json!({"ok":false,"error":error})));
                    continue;
                }
                if request.name == "tool_output_read" {
                    let read = shell.update(cx, |shell, cx| {
                        let is_ext_mcp = external_scope::live(&request.workspace);
                        let exists = is_ext_mcp
                            || matches!(request.workspace.as_str(), VAULT_TAB_ID | SFTP_TAB_ID)
                            || shell.tabs.iter().any(|tab| tab.id == request.workspace);
                        if !exists || shell.app_locked {
                            return Err("The originating chat is unavailable.".to_string());
                        }
                        let outputs = request.outputs.as_ref().ok_or("Tool output store is unavailable.")?;
                        outputs.prepare_read(request.arguments, |id| {
                            shell.ensure_session_scope(&request.workspace, id, cx)
                        }).map(|read| (crate::tokio_bridge::TokioRuntime::handle(cx), read))
                    });
                    match read {
                        Ok(Ok((io, read))) => {
                            io.spawn_blocking(move || {
                                if !request.cancel.is_cancelled() && !request.reply.is_closed() {
                                    let _ = request.reply.try_send(read());
                                }
                            });
                        }
                        Ok(Err(error)) => {
                            let _ = request.reply.try_send(json!({"ok":false,"error":error}));
                        }
                        Err(_) => break,
                    }
                    continue;
                }
                if request.name == "terminal_execute" {
                    let command = request.arguments["command"].as_str().unwrap_or_default().to_owned();
                    let prepared = shell.update(cx, |shell, cx| {
                        shell.dispatch_visible_command(&request, command, None, cx)
                    });
                    match prepared {
                        Ok(Ok(())) => {}
                        Ok(Err(error)) => {
                            let _ = request.reply.try_send(json!({"ok":false,"error":error}));
                        }
                        Err(_) => break,
                    }
                    continue;
                }
                if request.name == "host_open" {
                    let reply = shell.update(cx, |shell, cx| {
                        let external = external_scope::live(&request.workspace);
                        if !external && !matches!(request.workspace.as_str(),VAULT_TAB_ID|SFTP_TAB_ID) && !shell.tabs.iter().any(|t|t.id == request.workspace) {
                            return json!({"ok":false,"error":"The originating workspace is closed."});
                        }
                        let result = if external {
                            shell.open_host_in_scope(
                                &request.arguments,
                                true,
                                None,
                                Some(request.chat_id.as_str()),
                                cx,
                            )
                        } else {
                            shell.open_host_for_chat(&request.arguments, false, cx)
                        };
                        if result["reused"] == false {
                            if let Some(id) = result["sessionId"].as_str() {
                                shell.catty_opened_sessions.register(&request.chat_id,id);
                                shell.track_ai_session(id, cx);
                                if external && result["silent"] != true {shell.focus_external_host(cx);}
                            }
                        }
                        result
                    });
                    match reply {
                        Ok(value) => {
                            let _ = request.reply.try_send(value);
                        }
                        Err(_) => break,
                    }
                    continue;
                }
                if request.name=="web_search" {
                    let prepared=shell.update(cx,|shell,cx|{
                        let is_ext_mcp = external_scope::live(&request.workspace);
                        let exists=is_ext_mcp || matches!(request.workspace.as_str(),VAULT_TAB_ID|SFTP_TAB_ID) || shell.tabs.iter().any(|t|t.id==request.workspace);
                        if !exists||shell.app_locked{return Err("The originating chat is unavailable.".to_string());}
                        let dir=shell.settings_runtime.as_ref().ok_or("Search settings are unavailable")?.root_dir();
                        let settings=crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(dir.into()).map_err(|e|e.to_string())?;
                        let config=crate::runtime::web_search::config(settings.settings());
                        if !config.ready(){return Err("Web search is not configured.".into());}
                        let vault=shell.vault_runtime.as_ref().ok_or("Vault unavailable")?;
                        let key=crate::runtime::web_search::key(vault,&config).map_err(|e|e.to_string())?;
                        Ok((crate::tokio_bridge::TokioRuntime::handle(cx),config,key))
                    });
                    match prepared{
                        Ok(Ok((io,config,key)))=>{
                            io.spawn(async move{
                                let query=request.arguments["query"].as_str().unwrap_or_default();
                                let limit=request.arguments["maxResults"].as_f64().map(|n|n as i64);
                                let result=tokio::select!{
                                    _=request.cancel.cancelled()=>return,
                                    result=netcatty_transport::web_search::search(&config,key.as_deref(),query,limit)=>result
                                };
                                let value=match result {Ok(results)=>json!({"results":results}),Err(error)=>json!({"ok":false,"error":error.to_string()})};
                                let _=request.reply.try_send(value);
                            });
                        }
                        Ok(Err(error))=>{let _=request.reply.try_send(json!({"ok":false,"error":error}));}
                        Err(_)=>break,
                    }
                    continue;
                }
                if matches!(
                    request.name.as_str(),
                    "remote_desktop_read_screen" | "remote_desktop_act"
                ) {
                    let prepared = shell.update(cx, |shell, cx| {
                        let exists = matches!(request.workspace.as_str(), VAULT_TAB_ID | SFTP_TAB_ID)
                            || shell.tabs.iter().any(|t| t.id == request.workspace);
                        if !exists || shell.app_locked {
                            return Err(json!({"ok":false,"error":"The originating chat is unavailable."}));
                        }
                        let environment = shell.read_chat_tool(
                            &request.workspace,
                            "get_environment",
                            &json!({}),
                            cx,
                        );
                        let is_act = request.name == "remote_desktop_act";
                        let session = remote_desktop_tools::resolve_session(
                            &environment,
                            &request.arguments,
                            is_act,
                        )?;
                        let crop = if is_act {
                            None
                        } else {
                            remote_desktop_tools::parse_crop(&request.arguments).map_err(
                                |error| json!({"ok": false, "code": "INVALID_CROP", "error": error}),
                            )?
                        };
                        let connection = shell.rdp_vnc_controller.get_session(&session.id)
                            .map_err(|_| json!({"ok":false,"code":"SESSION_DISCONNECTED"}))?;
                        Ok((
                            crate::tokio_bridge::TokioRuntime::handle(cx),
                            Arc::clone(&shell.rdp_vnc_controller),
                            session,
                            crop,
                            connection,
                        ))
                    });
                    match prepared {
                        Ok(Ok((io, controller, session, crop, connection))) => {
                            let name = request.name.clone();
                            let arguments = request.arguments.clone();
                            io.spawn(async move {
                                let delivery = request.screen.map(|sender| {
                                    let live = controller.clone();
                                    let id = session.id.clone();
                                    let cancel = request.cancel.clone();
                                    remote_desktop_tools::Delivery {
                                        sender,
                                        current: Box::new(move || !cancel.is_cancelled()
                                            && !crate::chrome::remote_desktop_pane::is_ai_read_blocked(&id)
                                            && live.get_session(&id).is_ok_and(|s| Arc::ptr_eq(&s, &connection))
                                            && live.snapshot(&id).is_some_and(|s| s.status == SessionStatus::Connected)),
                                    }
                                });
                                let value = if name == "remote_desktop_act" {
                                    remote_desktop_tools::act(&controller, &session, &request.chat_id, &arguments, delivery, &request.cancel).await
                                } else {
                                    remote_desktop_tools::read_screen(
                                        &controller, &session, &arguments, crop, delivery,
                                    )
                                    .await
                                };
                                let _ = request.reply.try_send(value);
                            });
                        }
                        Ok(Err(value)) => {
                            let _ = request.reply.try_send(value);
                        }
                        Err(_) => break,
                    }
                    continue;
                }
                if request.name.starts_with("portforward_rules_") {
                    let shell = shell.clone();
                    cx.spawn(async move |cx| {
                        let mut stopped = false;
                        loop {
                            if request.cancel.is_cancelled() {
                                return;
                            }
                            let Ok(step) = shell.update(cx, |shell, cx| {
                                port_forward_tools::rules::apply(shell, &request, stopped, cx)
                            }) else { return };
                            match step {
                                Ok(value) => {
                                    let _ = request.reply.try_send(value);
                                    return;
                                }
                                Err(wait) => {
                                    if let Err(error) = wait.await {
                                        let _ = request.reply.try_send(json!({"ok":false,"error":error}));
                                        return;
                                    }
                                    stopped = true;
                                }
                            }
                        }
                    }).detach();
                    continue;
                }
                if matches!(request.name.as_str(), "portforward_start" | "portforward_stop") {
                    let rule_id = request.arguments["ruleId"]
                        .as_str()
                        .unwrap_or_default()
                        .trim()
                        .to_owned();
                    if request.name == "portforward_start" {
                        let prepared = shell.update(cx, |shell, cx| {
                            port_forward_tools::start(shell, &rule_id, cx)
                                .map(|(ready, id)| (crate::tokio_bridge::TokioRuntime::handle(cx), ready, id))
                        });
                        match prepared {
                            Ok(Ok((io, ready, rule_id))) => {
                                io.spawn(async move {
                                    let result = match ready.await {
                                        Ok(Ok(_)) => Ok(()),
                                        Ok(Err(error)) => Err(error.to_string()),
                                        Err(_) => Err(String::new()),
                                    };
                                    let _ = request
                                        .reply
                                        .try_send(port_forward_tools::start_reply(&rule_id, result));
                                });
                            }
                            Ok(Err(error)) => {
                                let _ = request.reply.try_send(json!({"ok":false,"error":error}));
                            }
                            Err(_) => break,
                        }
                        continue;
                    }
                    let prepared = shell.update(cx, |shell, cx| {
                        let io = crate::tokio_bridge::TokioRuntime::handle(cx);
                        let wait = port_forward_tools::stop(shell, &rule_id, cx);
                        Ok::<_, String>((io, wait))
                    });
                    match prepared {
                        Ok(Ok((io, wait))) => {
                            let rule_id = rule_id.clone();
                            io.spawn(async move {
                                let result = wait.await;
                                let _ = request
                                    .reply
                                    .try_send(port_forward_tools::stop_reply(&rule_id, result));
                            });
                        }
                        Ok(Err(error)) => {
                            let _ = request.reply.try_send(json!({"ok":false,"error":error}));
                        }
                        Err(_) => break,
                    }
                    continue;
                }
                if request.name == "snippets_run" {
                    let resolved = shell.update(cx, |shell, _cx| {
                        let snippets = shell
                            .vault_runtime
                            .as_ref()
                            .ok_or("Vault is unavailable.")?
                            .payload()
                            .snippets
                            .clone();
                        snippet_run::resolve(&snippets, &request.arguments)
                    });
                    let resolved = match resolved {
                        Ok(Ok(resolved)) => resolved,
                        Ok(Err(error)) => {
                            let _ = request.reply.try_send(json!({"ok":false,"error":error}));
                            continue;
                        }
                        Err(_) => break,
                    };
                    if matches!(resolved, snippet_run::Resolved::Script) {
                        let prepared = shell.update(cx, |shell, cx| {
                            let io = crate::tokio_bridge::TokioRuntime::handle(cx);
                            let mut args = request.arguments.clone();
                            args["scriptId"] = args["snippetId"].clone();
                            shell
                                .start_ai_script(&request.workspace, &args, cx)
                                .map(|run| (io, run))
                        });
                        match prepared {
                            Ok(Ok((io, run))) => {
                                let session_id = request.arguments["sessionId"].as_str().unwrap_or_default().trim().to_owned();
                                let wait = scripts::wait_requested(&request.arguments);
                                let cancel = request.cancel.clone();
                                let reply = request.reply.clone();
                                io.spawn(async move {
                                    let value = scripts::run_reply(run, session_id, wait, cancel).await;
                                    let _ = reply.try_send(value);
                                });
                            }
                            Ok(Err(error)) => {
                                let _ = request.reply.try_send(json!({"ok":false,"error":error}));
                            }
                            Err(_) => break,
                        }
                        continue;
                    }
                    let snippet_run::Resolved::Command { snippet_id, command } = resolved else {
                        break;
                    };
                    let prepared = shell.update(cx, |shell, cx| {
                        shell.dispatch_visible_command(&request, command, Some(snippet_id), cx)
                    });
                    match prepared {
                        Ok(Ok(())) => {}
                        Ok(Err(error)) => {
                            let _ = request.reply.try_send(json!({"ok":false,"error":error}));
                        }
                        Err(_) => break,
                    }
                    continue;
                }
                if request.name == "scripts_run" {
                    let prepared = shell.update(cx, |shell, cx| {
                        let io = crate::tokio_bridge::TokioRuntime::handle(cx);
                        shell
                            .start_ai_script(&request.workspace, &request.arguments, cx)
                            .map(|run| (io, run))
                    });
                    match prepared {
                        Ok(Ok((io, run))) => {
                            let session_id = request.arguments["sessionId"].as_str().unwrap_or_default().trim().to_owned();
                            let wait = scripts::wait_requested(&request.arguments);
                            let cancel = request.cancel.clone();
                            let reply = request.reply.clone();
                            io.spawn(async move {
                                let value = scripts::run_reply(run, session_id, wait, cancel).await;
                                let _ = reply.try_send(value);
                            });
                        }
                        Ok(Err(error)) => {
                            let _ = request.reply.try_send(json!({"ok":false,"error":error}));
                        }
                        Err(_) => break,
                    }
                    continue;
                }
                if files::is_session_tool(&request.name) {
                    let name = request.name.clone();
                    let workspace = request.workspace.clone();
                    let session_id = request.arguments["sessionId"].as_str().unwrap_or("").trim().to_string();
                    if session_id.is_empty() {
                        let _ = request.reply.try_send(json!({"ok":false,"error":"sessionId is required."}));
                        continue;
                    }
                    if name == "session_recover" {
                        let workspace = workspace.clone();
                        let session_id = session_id.clone();
                        let reply = request.reply.clone();
                        let cancel = request.cancel.clone();
                        let shell = shell.clone();
                        cx.spawn(async move |cx| {
                            let mut polls = 0u32;
                            loop {
                                if cancel.is_cancelled() {
                                    let _ = reply.try_send(json!({"ok":false,"error":"Turn stopped."}));
                                    break;
                                }
                                let polled = shell.update(cx, |shell, cx| {
                                    shell.poll_session_recover(&workspace, &session_id, cx)
                                });
                                let Ok(polled) = polled else {
                                    let _ = reply.try_send(json!({"ok":false,"error":"The originating chat is unavailable."}));
                                    break;
                                };
                                match polled {
                                    Ok(files::RecoverPoll::Wait) if polls < 40 => {
                                        polls += 1;
                                        cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
                                    }
                                    Ok(poll) => {
                                        let _ = reply.try_send(files::recover_result(&session_id, poll));
                                        break;
                                    }
                                    Err(error) => {
                                        let _ = reply.try_send(error);
                                        break;
                                    }
                                }
                            }
                        }).detach();
                        continue;
                    }
                    let value = shell.update(cx, |shell, cx| {
                        if name == "session_close" {
                            shell.session_close(&workspace, &request.chat_id, &session_id, cx)
                        } else {
                            shell.session_reconnect(&workspace, &session_id, cx)
                        }
                    });
                    if let Ok(value) = value {
                        let _ = request.reply.try_send(value);
                    } else {
                        break;
                    }
                    continue;
                }
                if files::is_sftp_tool(&request.name) {
                    let prepared = shell.update(cx, |shell, cx| {
                        let io = crate::tokio_bridge::TokioRuntime::handle(cx);
                        shell.prepare_sftp_job(
                            request.sftp.as_deref(),
                            &request.workspace,
                            &request.name,
                            &request.arguments,
                            request.cancel.clone(),
                            cx,
                        ).map(|job| (io, job))
                    });
                    match prepared {
                        Ok(Ok((io, mut job))) => {
                            if job.attach.is_some() && matches!(job.name.as_str(), "sftp_download" | "sftp_upload") {
                                let (tx, rx) = async_channel::bounded::<tokio::sync::oneshot::Sender<bool>>(1);
                                job.recheck = Some(tx);
                                let turn = request.sftp.clone();
                                let id = request.arguments["sessionId"].as_str().unwrap_or("").trim().to_owned();
                                cx.spawn(async move |cx| {
                                    while let Ok(reply) = rx.recv().await {
                                        let allowed = cx.update(|cx| turn.as_ref().is_some_and(|t| t.current(&id, cx)));
                                        let _ = reply.send(allowed);
                                    }
                                }).detach();
                            }
                            let reply = request.reply.clone();
                            io.spawn(async move {
                                let value = files::execute_sftp_tool(job).await;
                                let _ = reply.try_send(value);
                            });
                        }
                        Ok(Err(error)) => {
                            let _ = request.reply.try_send(json!({"ok":false,"error":error}));
                        }
                        Err(_) => break,
                    }
                    continue;
                }
                if request.name == "url_fetch" {
                    let prepared = shell.update(cx, |shell, cx| {
                        let exists = matches!(request.workspace.as_str(), VAULT_TAB_ID | SFTP_TAB_ID)
                            || shell.tabs.iter().any(|tab| tab.id == request.workspace);
                        if !exists || shell.app_locked {
                            return Err("The originating chat is unavailable.".to_string());
                        }
                        Ok(crate::tokio_bridge::TokioRuntime::handle(cx))
                    });
                    match prepared {
                        Ok(Ok(io)) => {
                            let url = request.arguments["url"].as_str().unwrap_or_default().to_string();
                            let limit = request.arguments["maxLength"].as_f64().map(|value| value as i64);
                            let cancel = request.cancel.clone();
                            let reply = request.reply.clone();
                            io.spawn(async move {
                                let result = tokio::select! {
                                    _ = cancel.cancelled() => return,
                                    result = netcatty_transport::url_fetch::fetch(&url, limit) => result,
                                };
                                let value = match result {
                                    Ok(value) => value,
                                    Err(error) => json!({"ok":false,"error":error.to_string()}),
                                };
                                let _ = reply.try_send(value);
                            });
                        }
                        Ok(Err(error)) => {
                            let _ = request.reply.try_send(json!({"ok":false,"error":error}));
                        }
                        Err(_) => break,
                    }
                    continue;
                }
                let result = shell.update(cx, |shell, cx| {
                    if let Some(value) = shell.apply_catalog_mutation(&request.workspace, &request.name, &request.arguments, cx) {
                        return value;
                    }
                    if matches!(request.name.as_str(),"list_attachments"|"read_attachment") {
                        let exists=matches!(request.workspace.as_str(),VAULT_TAB_ID|SFTP_TAB_ID) || shell.tabs.iter().any(|t|t.id==request.workspace);
                        if !exists || shell.app_locked {return json!({"ok":false,"error":"The originating chat is unavailable."})}
                        return attachments::read(&request.files,&request.name,&request.arguments);
                    }
                    shell.read_chat_tool(&request.workspace, &request.name, &request.arguments, cx)
                });
                let Ok(value) = result else { break };
                let _ = request.reply.try_send(value);
            }
        });
        own_listener(tx.downgrade(), listener, cx);
        let outputs = profile.as_deref().map(ToolOutputProfile::for_profile);
        let jobs = profile.as_deref().map(jobs::Profile::open);
        Self(tx, cx.entity_id().as_u64(), profile, Some(cx.weak_entity()), outputs, jobs, activity, None)
    }

    /// Web Search readiness, the same check `offered_tools` uses to offer `web_search`.
    pub(crate) fn web_search_ready(&self) -> bool {
        self.2
            .as_ref()
            .and_then(|dir| {
                crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(dir.clone()).ok()
            })
            .is_some_and(|s| crate::runtime::web_search::config(s.settings()).ready())
    }

    /// Context for Electron's Catty system prompt, read from the live shell.
    pub(crate) fn system_prompt_context(
        &self,
        workspace: &str,
        permission_mode: netcatty_transport::types::AiPermissionMode,
        cx: &mut App,
    ) -> Option<netcatty_transport::ai::system_prompt::SystemPromptContext> {
        let shell = self.3.as_ref()?.upgrade()?;
        let web_search_enabled = self.web_search_ready();
        Some(shell.update(cx, |shell, cx| {
            shell.ai_system_prompt_context(workspace, permission_mode, web_search_enabled, cx)
        }))
    }

    pub(crate) fn offered_tools(
        &self,
        scope: Option<&netcatty_transport::ai::system_prompt::SystemPromptContext>,
    ) -> Vec<AiToolSpec> {
        let mut offered = specs();
        let options = netcatty_transport::ai_catalog::CatalogFilterOptions {
            agent_kind: Some(netcatty_transport::ai_catalog::AgentKind::Sidebar),
            allowed_capability_ids: None,
            web_search_configured: scope.map_or_else(|| self.web_search_ready(), |s| s.web_search_enabled),
            has_remote_desktop_session: scope.is_some_and(|s| {
                s.hosts.iter().any(|host| {
                    host.protocol.as_deref().is_some_and(remote_desktop_tools::is_remote_desktop_protocol)
                })
            }),
        };
        let mut seen: std::collections::BTreeSet<String> = offered.iter().map(|tool| tool.name.clone()).collect();
        for tool in netcatty_transport::ai_catalog::build_catty_tool_definitions_from_catalog(&options) {
            if seen.insert(tool.name.clone()) {
                offered.push(AiToolSpec {
                    name: tool.name,
                    description: tool.description,
                    parameters_schema: tool.parameters_schema,
                    is_write_tool: tool.is_write_tool,
                });
            }
        }
        offered
    }

    pub(crate) fn executor(
        self,
        workspace: String,
        chat_id: String,
        cancel: CancellationToken,
        files: Vec<ChatFile>,
        sftp: Option<Arc<SftpTurn>>,
    ) -> (ToolExecutorFn, Option<Arc<ToolOutputTurn>>) {
        let files = Arc::new(files);
        let outputs = self.4.as_ref().map(|profile| {
            let limit = self.2.as_ref()
                .and_then(|dir| crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(dir.clone()).ok())
                .and_then(|settings| settings.settings().ai.extras.get("toolOutputMaxChars")?.as_u64())
                .unwrap_or(crate::chrome::settings::DEFAULT_AI_TOOL_OUTPUT_MAX_CHARS.into());
            Arc::new(profile.turn(&chat_id, limit.min(200_000) as usize))
        });
        let turn = outputs.clone();
        let executor: ToolExecutorFn = Arc::new(move |name, arguments| {
            let outputs = turn.clone();
            let sftp = sftp.clone();
            let files = files.clone();
            let tx = self.0.clone();
            let activity = self.6.begin(&arguments);
            let workspace = workspace.clone();
            let chat_id = chat_id.clone();
            let cancel = cancel.clone();
            Box::pin(async move {
                let _activity = activity;
                let (reply, response) = async_channel::bounded(1);
                let request = ReadRequest {
                    sftp,
                    screen: netcatty_transport::ai::desktop_frame_sender(),
                    job: None,
                    outputs,
                    files,
                    workspace,
                    chat_id,
                    name,
                    arguments,
                    cancel: cancel.clone(),
                    reply,
                };
                tokio::select! {
                    _ = cancel.cancelled() => Err("Turn stopped.".into()),
                    result = async {
                        tx.send(request).await.map_err(|_|"Terminal context reader is unavailable.")?;
                        let value = response.recv().await.map_err(|_|"Terminal context reader is unavailable.".to_string())?;
                        if netcatty_catty_core::harness_state::is_tool_result_error_value(&value) {
                            Err(value.to_string())
                        } else {
                            Ok(value.to_string())
                        }
                    } => result
                }
            })
        });
        (executor, outputs)
    }
}

#[cfg(all(test, feature = "ui-tests"))]
impl NetcattyShell {
    pub(in crate::shell) fn catalog_tool_request(
        &self,
        name: &str,
        arguments: Value,
    ) -> async_channel::Receiver<Value> {
        let (reply, rx) = async_channel::bounded(1);
        self.side_panel_state
            .ai
            .read_tools
            .as_ref()
            .unwrap()
            .0
            .try_send(ReadRequest {
                sftp: None,
                screen: None,
                job: None,
                outputs: None,
                files: Default::default(),
                workspace: VAULT_TAB_ID.into(),
                chat_id: "catalog-test".into(),
                name: name.into(),
                arguments,
                cancel: Default::default(),
                reply,
            })
            .unwrap();
        rx
    }
}
