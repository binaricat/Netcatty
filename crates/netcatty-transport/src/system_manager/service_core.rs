use super::*;

impl DefaultSystemManagerService {
    pub fn new() -> Self {
        Self::default()
    }

    /// Construct a service backed by a custom async executor (for deterministic tests).
    pub fn with_custom_exec(exec_fn: CustomExecFn) -> Self {
        Self {
            custom_exec: RwLock::new(Some(exec_fn)),
            ..Self::default()
        }
    }

    pub fn register_session(&self, transport: Arc<dyn TerminalTransport>) {
        let sid = transport.session_id().to_string();
        self.sessions.write().insert(sid.clone(), transport);
        self.session_meta.write().entry(sid).or_default();
    }

    pub fn register_session_with_meta(
        &self,
        transport: Arc<dyn TerminalTransport>,
        meta: SessionExecMeta,
    ) {
        let sid = transport.session_id().to_string();
        self.sessions.write().insert(sid.clone(), transport);
        self.session_meta.write().insert(sid, meta);
    }

    pub fn set_session_meta(&self, session_id: &str, meta: SessionExecMeta) {
        self.session_meta
            .write()
            .insert(session_id.to_string(), meta);
    }

    pub fn get_session_meta(&self, session_id: &str) -> Option<SessionExecMeta> {
        self.session_meta.read().get(session_id).cloned()
    }

    /// Round-trip time in milliseconds of an SSH transport ping on the session's existing
    /// connection; `None` for transports without one, a disabled keepalive, or a timeout.
    pub async fn transport_ping(&self, session_id: &str, timeout_ms: u64) -> Option<f64> {
        let transport = {
            let sessions = self.sessions.read();
            sessions.get(session_id).cloned()
        }?;
        transport
            .transport_ping(std::time::Duration::from_millis(timeout_ms))
            .await
    }

    pub fn unregister_session(&self, session_id: &str) {
        self.sessions.write().remove(session_id);
        self.session_meta.write().remove(session_id);
        self.exec_queues.write().remove(session_id);
        self.tmux_env_cache.write().remove(session_id);
    }

    fn queue_for_session(&self, session_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut queues = self.exec_queues.write();
        queues
            .entry(session_id.to_string())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }

    fn maybe_prune_queue(&self, session_id: &str, lock: &Arc<tokio::sync::Mutex<()>>) {
        let mut queues = self.exec_queues.write();
        // Only prune if no other tasks hold a clone (1 in map + 1 in local `lock`).
        if let Some(existing) = queues.get(session_id) {
            if Arc::ptr_eq(existing, lock) && Arc::strong_count(existing) <= 2 {
                queues.remove(session_id);
            }
        }
    }

    /// Share one in-flight read of a repeated monitor command for this session.
    /// A failed read leaves the previous successful result available to other callers.
    pub async fn sample_shared_command(
        self: &Arc<Self>,
        session_id: &str,
        sample_key: &str,
        command: &str,
        timeout_ms: u64,
        full: bool,
    ) -> BridgeExecResult {
        let key = format!("{sample_key}:{session_id}");
        let service = Arc::clone(self);
        let session_id = session_id.to_owned();
        let command = command.to_owned();
        match monitor_stat_gate()
            .sample(
                &key,
                full,
                std::time::Duration::from_secs(4),
                std::time::Instant::now(),
                move |_| {
                    let service = Arc::clone(&service);
                    let session_id = session_id.clone();
                    let command = command.clone();
                    async move {
                        let out = service
                            .exec_on_session(
                                &session_id,
                                &command,
                                timeout_ms,
                                SessionExecOptions::default(),
                            )
                            .await;
                        if out.success {
                            Ok(out)
                        } else {
                            Err(out
                                .error
                                .clone()
                                .unwrap_or_else(|| "Failed to collect server stats".into()))
                        }
                    }
                },
            )
            .await
        {
            Ok(out) => out,
            Err(error) => {
                if let Some(cached) = monitor_stat_gate().cached(&key).await {
                    cached
                } else {
                    BridgeExecResult::err(error)
                }
            }
        }
    }

    /// Serialized per-session command execution (`execOnSession.cjs`).
    pub async fn exec_on_session(
        &self,
        session_id: &str,
        command: &str,
        timeout_ms: u64,
        options: SessionExecOptions,
    ) -> BridgeExecResult {
        let queue = self.queue_for_session(session_id);
        let _guard = queue.lock().await;
        let result = self
            .exec_on_session_inner(session_id, command, timeout_ms, options)
            .await;
        drop(_guard);
        self.maybe_prune_queue(session_id, &queue);
        result
    }

    async fn exec_on_session_inner(
        &self,
        session_id: &str,
        command: &str,
        timeout_ms: u64,
        options: SessionExecOptions,
    ) -> BridgeExecResult {
        let meta = self.session_meta.read().get(session_id).cloned();
        if let Some(ref m) = meta {
            if m.single_channel_ssh {
                return BridgeExecResult {
                    success: false,
                    stdout: String::new(),
                    stderr: String::new(),
                    code: None,
                    error: Some("Remote SSH server does not support extra exec channels".into()),
                    error_code: Some(ERR_SINGLE_CHANNEL_BASTION.into()),
                    pending: false,
                };
            }
            if m.mosh_handshake_pending {
                return BridgeExecResult::pending("Mosh handshake in progress");
            }
        }

        let custom_opt = self.custom_exec.read().clone();
        if let Some(custom) = custom_opt {
            return custom(session_id.to_string(), command.to_string(), timeout_ms, options).await;
        }

        let transport = self.sessions.read().get(session_id).cloned();
        let Some(transport) = transport else {
            self.exec_queues.write().remove(session_id);
            return BridgeExecResult::err("Session not found");
        };

        let max_buf = normalize_exec_max_buffer(options.max_buffer, DEFAULT_EXEC_MAX_BUFFER);
        let timeout = timeout_ms.max(1000);
        let dur = Duration::from_millis(timeout);
        let exec_opts = crate::types::ExecOneShotOptions {
            stdin: options.stdin.map(String::into_bytes),
            run_timeout_ms: Some(timeout),
            max_output_bytes: Some(max_buf),
            invalidate_on_open_timeout: false,
            invalidate_transport_on_abort: false,
            guard_single_channel_ssh: true,
            ..Default::default()
        };
        match tokio::time::timeout(dur, transport.exec_one_shot_with_options(command, exec_opts))
            .await
        {
            Ok(Ok(out)) => {
                if out.stdout.len() > max_buf {
                    return BridgeExecResult::err("SSH command maxBuffer exceeded");
                }
                BridgeExecResult::ok(out.stdout, out.stderr, out.exit_code)
            }
            Ok(Err(e)) => BridgeExecResult::err(e.to_string()),
            Err(_) => BridgeExecResult::err(format!(
                "SSH command execution timed out after {timeout_ms} ms"
            )),
        }
    }

    async fn exec(&self, session_id: &str, command: &str) -> Result<ExecOutput, TransportError> {
        let res = self
            .exec_on_session(session_id, command, 12_000, SessionExecOptions::default())
            .await;
        if res.success {
            Ok(ExecOutput {
                stdout: res.stdout,
                stderr: res.stderr,
                exit_code: res.code.unwrap_or(0),
            })
        } else {
            Err(TransportError::Io(
                res.error.unwrap_or_else(|| "exec failed".to_string()),
            ))
        }
    }

    // -----------------------------------------------------------------------
    // Rich Capabilities, Processes, Signals & OSC 7 (`systemManagerBridge.cjs`)
    // -----------------------------------------------------------------------

    pub async fn probe_capabilities_extended(
        &self,
        session_id: &str,
    ) -> RuntimeOpOutput<ExtendedSystemCapabilities> {
        let meta = self.get_session_meta(session_id).unwrap_or_default();
        if meta.is_local_windows() {
            let res = self
                .exec_on_session(
                    session_id,
                    CAPABILITY_SCRIPT_WINDOWS,
                    8000,
                    SessionExecOptions::default(),
                )
                .await;
            if res.pending {
                return RuntimeOpOutput::from_failure(&res);
            }
            if !res.success {
                return RuntimeOpOutput::err(res.command_error("Probe failed"));
            }
            return RuntimeOpOutput::ok(parse_extended_capabilities(&res.stdout, true, "win32"));
        }

        let script = capability_script_posix();
        let res = self
            .exec_on_session(session_id, &script, 8000, SessionExecOptions::default())
            .await;
        if res.pending {
            return RuntimeOpOutput::from_failure(&res);
        }
        if !res.success {
            return RuntimeOpOutput::err(res.command_error("Probe failed"));
        }
        RuntimeOpOutput::ok(parse_extended_capabilities(
            &res.stdout,
            meta.is_local,
            meta.effective_platform(),
        ))
    }

    pub async fn list_processes_extended(
        &self,
        session_id: &str,
    ) -> RuntimeOpOutput<Vec<ExtendedProcessInfo>> {
        let meta = self.get_session_meta(session_id).unwrap_or_default();
        if meta.is_local_windows() {
            let res = self
                .exec_on_session(
                    session_id,
                    PROCESS_LIST_SCRIPT_WINDOWS,
                    10_000,
                    SessionExecOptions {
                        stdin: None,
                        max_buffer: Some(PROCESS_LIST_MAX_BUFFER),
                    },
                )
                .await;
            if !res.success {
                return RuntimeOpOutput::from_failure(&res);
            }
            return match parse_windows_processes_json(&res.stdout) {
                Ok(procs) => RuntimeOpOutput::ok(procs),
                Err(_) => RuntimeOpOutput::err("Failed to parse process list"),
            };
        }

        let res = self
            .exec_on_session(
                session_id,
                PROCESS_LIST_SCRIPT_POSIX,
                12_000,
                SessionExecOptions {
                    stdin: None,
                    max_buffer: Some(PROCESS_LIST_MAX_BUFFER),
                },
            )
            .await;
        if res.pending {
            return RuntimeOpOutput::from_failure(&res);
        }
        if !res.success {
            return RuntimeOpOutput::err(res.command_error("Failed to list processes"));
        }
        RuntimeOpOutput::ok(parse_process_lines(&res.stdout))
    }

    pub async fn signal_process_extended(
        &self,
        session_id: &str,
        pid: u32,
        signal: Option<&str>,
        nice: Option<i32>,
    ) -> BridgeExecResult {
        if pid == 0 {
            return BridgeExecResult::err("Invalid pid");
        }
        let meta = self.get_session_meta(session_id).unwrap_or_default();
        if meta.is_local_windows() {
            if nice.is_some() {
                return BridgeExecResult::err("renice is not supported on Windows");
            }
            let sig = signal.unwrap_or("TERM").to_ascii_uppercase();
            if !matches!(sig.as_str(), "TERM" | "15" | "KILL" | "9") {
                return BridgeExecResult::err(format!("signal {sig} is not supported on Windows"));
            }
            let force = sig == "KILL" || sig == "9";
            let ps = if force {
                format!("Stop-Process -Id {pid} -Force -ErrorAction Stop")
            } else {
                format!("Stop-Process -Id {pid} -ErrorAction Stop")
            };
            let res = self
                .exec_on_session(session_id, &ps, 5000, SessionExecOptions::default())
                .await;
            if !res.success {
                return BridgeExecResult::err(res.command_error("Stop-Process failed"));
            }
            if let Some(code) = res.code.filter(|&c| c != 0) {
                return BridgeExecResult {
                    success: false,
                    stdout: res.stdout.clone(),
                    stderr: res.stderr.clone(),
                    code: Some(code),
                    error: Some(res.command_error(&format!("Stop-Process exited with code {code}"))),
                    error_code: None,
                    pending: false,
                };
            }
            return res;
        }

        let built = match build_process_signal_command(pid, signal, nice) {
            Ok(cmd) => cmd,
            Err(err) => return BridgeExecResult::err(err),
        };
        let wrapped = format!("exec sh -c {}", serde_json::to_string(&built).unwrap());
        let res = self
            .exec_on_session(session_id, &wrapped, 5000, SessionExecOptions::default())
            .await;
        if res.pending || !res.success {
            return res;
        }
        if let Some(code) = res.code.filter(|&c| c != 0) {
            return BridgeExecResult {
                success: false,
                stdout: res.stdout.clone(),
                stderr: res.stderr.clone(),
                code: Some(code),
                error: Some(res.command_error(&format!("kill exited with code {code}"))),
                error_code: None,
                pending: false,
            };
        }
        res
    }

    pub async fn setup_osc7_tracking(&self, session_id: &str, command: &str) -> BridgeExecResult {
        if session_id.is_empty() || command.trim().is_empty() {
            return BridgeExecResult::err("Missing sessionId or command");
        }
        let res = self
            .exec_on_session(session_id, command, 10_000, SessionExecOptions::default())
            .await;
        if res.pending {
            return res;
        }
        if !res.success {
            return BridgeExecResult::err(res.command_error("Directory tracking setup failed"));
        }
        if let Some(code) = res.code.filter(|&c| c != 0) {
            return BridgeExecResult {
                success: false,
                stdout: res.stdout.clone(),
                stderr: res.stderr.clone(),
                code: Some(code),
                error: Some(res.command_error(&format!(
                    "Directory tracking setup failed with exit code {code}"
                ))),
                error_code: None,
                pending: false,
            };
        }
        res
    }

    // -----------------------------------------------------------------------
    // Container Ops (`dockerOps.cjs`: docker / podman / nerdctl + 3-stage sudo)
    // -----------------------------------------------------------------------

}

#[async_trait]
impl SystemManagerService for DefaultSystemManagerService {
    async fn probe_capabilities(
        &self,
        session_id: &str,
    ) -> Result<SystemCapabilities, TransportError> {
        let res = self.probe_capabilities_extended(session_id).await;
        if let Some(caps) = res.data {
            Ok(caps.to_legacy())
        } else {
            Err(TransportError::Io(
                res.error.unwrap_or_else(|| "Probe failed".into()),
            ))
        }
    }

    async fn list_processes(&self, session_id: &str) -> Result<Vec<ProcessInfo>, TransportError> {
        let res = self.list_processes_extended(session_id).await;
        if let Some(procs) = res.data {
            Ok(procs.into_iter().map(|p| p.to_legacy()).collect())
        } else {
            Err(TransportError::Io(
                res.error.unwrap_or_else(|| "Failed to list processes".into()),
            ))
        }
    }

    async fn signal_process(
        &self,
        session_id: &str,
        pid: u32,
        signal: i32,
    ) -> Result<(), TransportError> {
        if pid == 0 {
            return Err(TransportError::Protocol("refusing to signal PID 0".into()));
        }
        let sig_str = signal.abs().to_string();
        let res = self
            .signal_process_extended(session_id, pid, Some(&sig_str), None)
            .await;
        if res.success {
            Ok(())
        } else {
            Err(TransportError::Io(
                res.error.unwrap_or_else(|| "signal failed".into()),
            ))
        }
    }

    async fn list_tmux(&self, session_id: &str) -> Result<Vec<TmuxSessionInfo>, TransportError> {
        let res = self.list_tmux_sessions_rich(session_id).await;
        if res.success {
            Ok(res.sessions.into_iter().map(|s| s.to_legacy()).collect())
        } else {
            Err(TransportError::Io(
                res.error.unwrap_or_else(|| "list tmux failed".into()),
            ))
        }
    }

    async fn tmux_action(
        &self,
        session_id: &str,
        action: TmuxAction,
    ) -> Result<String, TransportError> {
        match action {
            TmuxAction::NewSession { name } => {
                let res = self.create_tmux_session_rich(session_id, &name, None).await;
                res.data
                    .ok_or_else(|| TransportError::Io(res.error.unwrap_or_default()))
            }
            TmuxAction::KillSession { name } => {
                let res = self
                    .tmux_action_rich(
                        session_id,
                        RichTmuxAction::KillSession {
                            session_name: name.clone(),
                        },
                    )
                    .await;
                if res.success {
                    Ok(name)
                } else {
                    Err(TransportError::Io(res.error.unwrap_or_default()))
                }
            }
            TmuxAction::RenameSession { name, new_name } => {
                let res = self
                    .tmux_action_rich(
                        session_id,
                        RichTmuxAction::RenameSession {
                            session_name: name,
                            new_name: new_name.clone(),
                        },
                    )
                    .await;
                if res.success {
                    Ok(new_name)
                } else {
                    Err(TransportError::Io(res.error.unwrap_or_default()))
                }
            }
            TmuxAction::AttachCommand { name } => {
                validate_identifier(&name, "tmux session")?;
                Ok(build_tmux_attach_command(&name, None))
            }
        }
    }

    async fn list_docker(
        &self,
        session_id: &str,
    ) -> Result<Vec<DockerContainerInfo>, TransportError> {
        let res = self
            .list_containers_for_runtime(session_id, ContainerRuntime::Docker)
            .await;
        if let Some(list) = res.data {
            Ok(list.into_iter().map(|c| c.to_legacy()).collect())
        } else {
            Err(TransportError::Io(res.error.unwrap_or_default()))
        }
    }

    async fn list_docker_images(
        &self,
        session_id: &str,
    ) -> Result<Vec<DockerImageInfo>, TransportError> {
        let res = self
            .list_images_for_runtime(session_id, ContainerRuntime::Docker)
            .await;
        if let Some(list) = res.data {
            Ok(list.into_iter().map(|i| i.to_legacy()).collect())
        } else {
            Err(TransportError::Io(res.error.unwrap_or_default()))
        }
    }

    async fn docker_stats(
        &self,
        session_id: &str,
    ) -> Result<Vec<DockerContainerStats>, TransportError> {
        let res = self
            .get_container_stats_for_runtime(session_id, &[], ContainerRuntime::Docker)
            .await;
        if let Some(list) = res.data {
            Ok(list.into_iter().map(|s| s.to_legacy()).collect())
        } else {
            Err(TransportError::Io(res.error.unwrap_or_default()))
        }
    }

    async fn docker_inspect(
        &self,
        session_id: &str,
        container_id: &str,
    ) -> Result<String, TransportError> {
        let res = self
            .inspect_container_summary(session_id, container_id, ContainerRuntime::Docker)
            .await;
        if let Some(val) = res.data {
            serde_json::to_string_pretty(&val)
                .map_err(|e| TransportError::Protocol(e.to_string()))
        } else {
            Err(TransportError::Io(res.error.unwrap_or_default()))
        }
    }

    async fn docker_action(
        &self,
        session_id: &str,
        container_id: &str,
        action: DockerAction,
    ) -> Result<(), TransportError> {
        let rich = match action {
            DockerAction::Start => RichDockerAction::Start,
            DockerAction::Stop => RichDockerAction::Stop,
            DockerAction::Restart => RichDockerAction::Restart,
            DockerAction::Pause => RichDockerAction::Pause,
            DockerAction::Unpause => RichDockerAction::Unpause,
            DockerAction::Remove => RichDockerAction::Remove,
        };
        let res = self
            .container_action_rich(session_id, container_id, rich, ContainerRuntime::Docker)
            .await;
        if res.success {
            Ok(())
        } else {
            Err(TransportError::Io(res.error.unwrap_or_default()))
        }
    }

    async fn list_listening_ports(
        &self,
        session_id: &str,
    ) -> Result<Vec<ListeningPortInfo>, TransportError> {
        let res = self.list_listening_ports_rich(session_id).await;
        if let Some(list) = res.data {
            Ok(list.into_iter().map(|p| p.to_legacy()).collect())
        } else {
            Err(TransportError::Io(res.error.unwrap_or_default()))
        }
    }

    async fn list_systemd_units(
        &self,
        session_id: &str,
    ) -> Result<Vec<SystemdUnitInfo>, TransportError> {
        let res = self.list_services_rich(session_id).await;
        if let Some(list) = res.data {
            Ok(list.into_iter().map(|u| u.to_legacy()).collect())
        } else {
            Err(TransportError::Io(res.error.unwrap_or_default()))
        }
    }

    async fn systemd_action(
        &self,
        session_id: &str,
        unit: &str,
        action: SystemdAction,
    ) -> Result<(), TransportError> {
        let res = self
            .service_action_with_scope(session_id, unit, action, ServiceScope::System)
            .await;
        if res.success {
            Ok(())
        } else {
            Err(TransportError::Io(res.error.unwrap_or_default()))
        }
    }

    async fn list_gpus(
        &self,
        session_id: &str,
    ) -> Result<Vec<GpuAcceleratorInfo>, TransportError> {
        let res = self.list_accelerators(session_id).await;
        if let Some(snap) = res.data {
            Ok(snap.devices.into_iter().map(|d| d.to_legacy()).collect())
        } else {
            Err(TransportError::Io(res.error.unwrap_or_default()))
        }
    }

    async fn list_kubectl_pods(
        &self,
        session_id: &str,
        namespace: Option<&str>,
    ) -> Result<Vec<KubectlPodInfo>, TransportError> {
        let ns_flag = match namespace {
            Some(ns) if !ns.trim().is_empty() && ns != "all" => {
                validate_identifier(ns, "namespace")?;
                format!("-n {}", sh_quote(ns))
            }
            _ => "--all-namespaces".into(),
        };
        let cmd = format!("kubectl get pods {ns_flag} -o json");
        let out = self.exec(session_id, &cmd).await?;
        if out.exit_code != 0 {
            let err = out.stderr.trim();
            return Err(TransportError::Io(if err.is_empty() {
                format!("kubectl exited with code {}", out.exit_code)
            } else {
                err.to_string()
            }));
        }
        let pods = parse_kubectl_pod_list(&out.stdout, now_epoch_ms() as i64)
            .map_err(|_| TransportError::Protocol("Failed to parse Kubernetes pods".into()))?;
        Ok(pods.into_iter().map(|p| p.to_legacy()).collect())
    }
}
