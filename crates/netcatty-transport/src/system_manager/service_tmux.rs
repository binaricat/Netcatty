use super::*;

impl DefaultSystemManagerService {
    async fn exec_tmux_shell(
        &self,
        session_id: &str,
        script: &str,
        timeout_ms: u64,
        retry_on_empty_output: bool,
    ) -> BridgeExecResult {
        let attempts = [
            wrap_sh_exec(script),
            wrap_login_shell(script),
            script.to_string(),
        ];
        let mut last = BridgeExecResult::err("No exec result");
        for cmd in attempts {
            let raw = self
                .exec_on_session(session_id, &cmd, timeout_ms, SessionExecOptions::default())
                .await;
            last = normalize_exec_result(&raw);
            if last.success && (!retry_on_empty_output || !last.stdout.trim().is_empty()) {
                return last;
            }
        }
        last
    }

    async fn detect_tmux_env(&self, session_id: &str, force: bool) -> CachedTmuxEnv {
        let cached = self.tmux_env_cache.read().get(session_id).cloned();
        if !force {
            if let Some(ref c) = cached {
                if c.detected_at.elapsed() < Duration::from_millis(TMUX_ENV_TTL_MS) {
                    return c.clone();
                }
            }
        }

        let mut env = CachedTmuxEnv {
            version: TmuxVersion::default(),
            binary: "tmux".to_string(),
            sockets: Vec::new(),
            preferred_socket: cached.and_then(|c| c.preferred_socket),
            detected_at: Instant::now(),
        };

        let ver_res = self
            .exec_tmux_shell(session_id, "tmux -V 2>&1", 5000, true)
            .await;
        if ver_res.success && !ver_res.stdout.is_empty() {
            env.version = parse_tmux_version_string(&ver_res.stdout);
        }

        let bin_res = self
            .exec_tmux_shell(
                session_id,
                "command -v tmux 2>/dev/null || which tmux 2>/dev/null",
                5000,
                true,
            )
            .await;
        if bin_res.success && !bin_res.stdout.is_empty() {
            if let Some(bin) = bin_res
                .stdout
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
            {
                env.binary = bin.to_string();
            }
        }

        let sock_res = self
            .exec_tmux_shell(session_id, TMUX_DETECT_SCRIPT, 8000, true)
            .await;
        if sock_res.success {
            let parsed = parse_detect_script_output(&sock_res.stdout);
            if !parsed.version.raw.is_empty() {
                env.version = parsed.version;
            }
            if !parsed.binary.is_empty() {
                env.binary = parsed.binary;
            }
            env.sockets = parsed.sockets;
        }

        self.tmux_env_cache
            .write()
            .insert(session_id.to_string(), env.clone());
        env
    }

    fn build_socket_order(env: &CachedTmuxEnv) -> Vec<Option<String>> {
        let mut order: Vec<Option<String>> = Vec::new();
        if let Some(ref pref) = env.preferred_socket {
            order.push(Some(pref.clone()));
        }
        order.push(None);
        for sock in &env.sockets {
            if !sock.is_empty() && !order.iter().any(|s| s.as_deref() == Some(sock.as_str())) {
                order.push(Some(sock.clone()));
            }
        }
        order
    }

    fn remember_preferred_socket(
        &self,
        session_id: &str,
        env: &CachedTmuxEnv,
        socket_path: Option<&str>,
    ) {
        let mut next = env.clone();
        if let Some(sp) = socket_path {
            next.preferred_socket = Some(sp.to_string());
        }
        next.detected_at = Instant::now();
        self.tmux_env_cache
            .write()
            .insert(session_id.to_string(), next);
    }

    async fn run_tmux(&self, session_id: &str, args: &str, timeout_ms: u64) -> BridgeExecResult {
        let env = self.detect_tmux_env(session_id, false).await;
        let attempts = Self::build_socket_order(&env);
        let mut last_result: Option<BridgeExecResult> = None;

        for socket_path in attempts {
            let cmd = build_tmux_invocation(&env.binary, socket_path.as_deref(), args);
            // Mutating commands execute ONCE on silent success (`retry_on_empty_output = false`).
            let res = self
                .exec_tmux_shell(session_id, &cmd, timeout_ms, false)
                .await;
            let combined = format!("{}\n{}", res.stderr, res.stdout);
            let no_server = is_no_tmux_server_message(&combined, res.code);
            let ok = res.success;
            let has_out = !res.stdout.trim().is_empty();
            let code_zero = res.code == Some(0);
            last_result = Some(res);

            if !ok || no_server {
                continue;
            }
            if has_out || code_zero {
                if has_out {
                    self.remember_preferred_socket(session_id, &env, socket_path.as_deref());
                }
                let final_res = last_result.unwrap();
                if let Some(code) = final_res.code.filter(|&c| c != 0) {
                    return BridgeExecResult {
                        success: false,
                        error: Some(
                            final_res.command_error(&format!("tmux exited with code {code}")),
                        ),
                        ..final_res
                    };
                }
                return final_res;
            }
        }

        let res = last_result.unwrap_or_else(|| BridgeExecResult::err("tmux command failed"));
        if !res.success {
            return res;
        }
        if let Some(code) = res.code.filter(|&c| c != 0) {
            return BridgeExecResult {
                success: false,
                error: Some(res.command_error(&format!("tmux exited with code {code}"))),
                ..res
            };
        }
        res
    }

    pub async fn list_tmux_sessions_rich(&self, session_id: &str) -> TmuxListSessionsOutput {
        let env = self.detect_tmux_env(session_id, true).await;
        let socket_paths = Self::build_socket_order(&env);
        let mut last_output = String::new();
        let version_opt = (!env.version.raw.is_empty()).then(|| env.version.raw.clone());

        for socket_path in &socket_paths {
            let mut cmds = Vec::new();
            // Modern tmux reports a creation timestamp and activity with -F. Plain
            // output is the compatibility path for hosts without format support.
            if let Some(fmt) = get_list_sessions_format(&env.version) {
                cmds.push(build_tmux_invocation(
                    &env.binary,
                    socket_path.as_deref(),
                    &format!("list-sessions -F {}", tmux_format_arg(&fmt)),
                ));
            }
            cmds.push(build_tmux_invocation(&env.binary, socket_path.as_deref(), "list-sessions 2>&1"));
            cmds.push(build_tmux_invocation(&env.binary, socket_path.as_deref(), "list-sessions"));
            cmds.push(build_tmux_invocation(
                &env.binary,
                socket_path.as_deref(),
                "list-sessions -F '#{session_name}'",
            ));

            for cmd in cmds {
                let res = self.exec_tmux_shell(session_id, &cmd, 8000, true).await;
                let output = if !res.stdout.trim().is_empty() {
                    res.stdout.trim().to_string()
                } else {
                    res.stderr.trim().to_string()
                };
                if !output.is_empty() {
                    last_output = output.clone();
                }
                if !res.success || is_no_tmux_server_message(&output, res.code) {
                    continue;
                }
                let sessions = parse_list_output(&output);
                if !sessions.is_empty() {
                    self.remember_preferred_socket(session_id, &env, socket_path.as_deref());
                    return TmuxListSessionsOutput {
                        success: true,
                        sessions,
                        tmux_version: version_opt,
                        error: None,
                    };
                }
            }
        }

        if is_no_tmux_server_message(&last_output, Some(1)) {
            return TmuxListSessionsOutput {
                success: true,
                sessions: Vec::new(),
                tmux_version: version_opt,
                error: None,
            };
        }

        let mut diag = Vec::new();
        diag.push(
            version_opt
                .clone()
                .unwrap_or_else(|| "tmux version unknown".to_string()),
        );
        if !env.binary.is_empty() {
            diag.push(format!("bin={}", env.binary));
        }
        if env.sockets.is_empty() {
            diag.push("sockets=none".to_string());
        } else {
            diag.push(format!("sockets={}", env.sockets.join(",")));
        }
        if last_output.is_empty() {
            diag.push("last=empty".to_string());
        } else {
            diag.push(format!(
                "last={}",
                last_output.chars().take(240).collect::<String>()
            ));
        }
        TmuxListSessionsOutput {
            success: false,
            sessions: Vec::new(),
            tmux_version: version_opt,
            error: Some(format!("Cannot list tmux sessions ({})", diag.join("; "))),
        }
    }

    pub async fn create_tmux_session_rich(
        &self,
        session_id: &str,
        name: &str,
        command: Option<&str>,
    ) -> RuntimeOpOutput<String> {
        let Some(safe_name) = sanitize_tmux_session_name(name) else {
            return RuntimeOpOutput::err("Invalid session name");
        };
        self.tmux_env_cache.write().remove(session_id);
        let res = self
            .run_tmux(
                session_id,
                &format!("new-session -d -s {}", sh_quote(&safe_name)),
                8000,
            )
            .await;
        if !res.success {
            return RuntimeOpOutput::err(res.command_error("tmux new-session failed"));
        }
        if let Some(cmd) = command.map(str::trim).filter(|c| !c.is_empty()) {
            let send_res = self
                .run_tmux(
                    session_id,
                    &format!("send-keys -t {} {} C-m", sh_quote(&safe_name), sh_quote(cmd)),
                    8000,
                )
                .await;
            if !send_res.success {
                return RuntimeOpOutput::err(send_res.command_error("tmux send-keys failed"));
            }
        }
        self.tmux_env_cache.write().remove(session_id);
        RuntimeOpOutput::ok(safe_name)
    }

    pub async fn list_tmux_windows(
        &self,
        session_id: &str,
        session_name: &str,
    ) -> TmuxListWindowsOutput {
        let name = session_name.trim();
        if session_id.is_empty() || name.is_empty() {
            return TmuxListWindowsOutput {
                success: false,
                windows: Vec::new(),
                error: Some("Missing params".into()),
                debug: None,
            };
        }
        let target = tmux_target(name, None, None);
        let target_exact = tmux_target(&format!("={name}"), None, None);
        let env = self.detect_tmux_env(session_id, true).await;
        let socket_paths = Self::build_socket_order(&env);
        let mut last_output = String::new();
        let mut last_error = "Cannot list tmux windows".to_string();
        let mut tried = Vec::new();

        for socket_path in &socket_paths {
            let inv = |a: &str| build_tmux_invocation(&env.binary, socket_path.as_deref(), a);
            let win_fmt = tmux_format_arg(TMUX_LIST_WINDOWS_FMT);
            let all_fmt = tmux_format_arg(TMUX_LIST_ALL_WINDOWS_FMT);
            let cmds = [
                inv(&format!("list-windows -t {target} -F {win_fmt} 2>&1")),
                inv(&format!("list-windows -t {target} 2>&1")),
                inv(&format!("list-windows -t {target_exact} -F {win_fmt} 2>&1")),
                inv(&format!("list-windows -t {target_exact} 2>&1")),
                inv(&format!("list-windows -a -F {all_fmt} 2>&1")),
                inv("list-windows -a 2>&1"),
                inv(&format!("list-windows -t {target} -F {win_fmt}")),
                inv(&format!("list-windows -t {target}")),
            ];
            for cmd in cmds {
                tried.push(cmd.clone());
                let res = self.exec_tmux_shell(session_id, &cmd, 8000, true).await;
                let output = if !res.stdout.trim().is_empty() {
                    res.stdout.trim().to_string()
                } else {
                    res.stderr.trim().to_string()
                };
                if !output.is_empty() {
                    last_output = output.chars().take(500).collect();
                }
                if !res.success && output.is_empty() {
                    last_error = res
                        .command_error(&last_error)
                        .chars()
                        .take(240)
                        .collect();
                    continue;
                }
                if is_no_tmux_server_message(&output, res.code) {
                    continue;
                }
                let windows = if cmd.contains("list-windows -a") {
                    let formatted = parse_tmux_windows_all(&output);
                    if !formatted.is_empty() {
                        filter_windows_for_session(&formatted, name)
                    } else {
                        parse_tmux_windows_all_plain(&output, name)
                    }
                } else {
                    parse_tmux_windows(&output)
                };
                if !windows.is_empty() {
                    self.remember_preferred_socket(session_id, &env, socket_path.as_deref());
                    return TmuxListWindowsOutput {
                        success: true,
                        windows,
                        error: None,
                        debug: None,
                    };
                }
                if !output.is_empty() {
                    last_error = output.chars().take(240).collect();
                }
            }
        }

        let tail_start = tried.len().saturating_sub(8);
        TmuxListWindowsOutput {
            success: false,
            windows: Vec::new(),
            error: Some(last_error),
            debug: Some(TmuxQueryDebug {
                last_output,
                tried: tried[tail_start..].to_vec(),
                sockets: socket_paths,
            }),
        }
    }

    pub async fn list_tmux_panes(
        &self,
        session_id: &str,
        session_name: &str,
        window_index: u32,
    ) -> TmuxListPanesOutput {
        let name = session_name.trim();
        if session_id.is_empty() || name.is_empty() {
            return TmuxListPanesOutput {
                success: false,
                panes: Vec::new(),
                error: Some("Missing params".into()),
                debug: None,
            };
        }
        let target = tmux_target(name, Some(window_index), None);
        let env = self.detect_tmux_env(session_id, true).await;
        let socket_paths = Self::build_socket_order(&env);
        let mut last_output = String::new();
        let mut last_error = "Cannot list tmux panes".to_string();
        let mut tried = Vec::new();

        for socket_path in &socket_paths {
            let inv = |a: &str| build_tmux_invocation(&env.binary, socket_path.as_deref(), a);
            let pane_fmt = tmux_format_arg(TMUX_LIST_PANES_FMT);
            let cmds = [
                inv(&format!("list-panes -t {target} -F {pane_fmt} 2>&1")),
                inv(&format!("list-panes -t {target} 2>&1")),
                inv(&format!("list-panes -t {target} -F {pane_fmt}")),
                inv(&format!("list-panes -t {target}")),
            ];
            for cmd in cmds {
                tried.push(cmd.clone());
                let res = self.exec_tmux_shell(session_id, &cmd, 8000, true).await;
                let output = if !res.stdout.trim().is_empty() {
                    res.stdout.trim().to_string()
                } else {
                    res.stderr.trim().to_string()
                };
                if !output.is_empty() {
                    last_output = output.chars().take(500).collect();
                }
                if !res.success && output.is_empty() {
                    last_error = res
                        .command_error(&last_error)
                        .chars()
                        .take(240)
                        .collect();
                    continue;
                }
                if is_no_tmux_server_message(&output, res.code) {
                    continue;
                }
                let panes = parse_tmux_panes(&output);
                if !panes.is_empty() {
                    self.remember_preferred_socket(session_id, &env, socket_path.as_deref());
                    return TmuxListPanesOutput {
                        success: true,
                        panes,
                        error: None,
                        debug: None,
                    };
                }
                if !output.is_empty() {
                    last_error = output.chars().take(240).collect();
                }
            }
        }

        let tail_start = tried.len().saturating_sub(8);
        TmuxListPanesOutput {
            success: false,
            panes: Vec::new(),
            error: Some(last_error),
            debug: Some(TmuxQueryDebug {
                last_output,
                tried: tried[tail_start..].to_vec(),
                sockets: socket_paths,
            }),
        }
    }

    pub async fn list_tmux_clients(
        &self,
        session_id: &str,
        session_name: Option<&str>,
    ) -> RuntimeOpOutput<Vec<TmuxClientInfo>> {
        let cmd = format!(
            "list-clients -F {}",
            tmux_format_arg(TMUX_LIST_CLIENTS_FMT)
        );
        let res = self.run_tmux(session_id, &cmd, 8000).await;
        if !res.success {
            return RuntimeOpOutput::from_failure(&res);
        }
        RuntimeOpOutput::ok(parse_tmux_clients(&res.stdout, session_name))
    }

    pub async fn tmux_action_rich(
        &self,
        session_id: &str,
        action: RichTmuxAction,
    ) -> RuntimeOpOutput<()> {
        let args = match action {
            RichTmuxAction::KillSession { session_name } => {
                if session_name.is_empty() {
                    return RuntimeOpOutput::err("Missing sessionName");
                }
                format!("kill-session -t {}", tmux_target(&session_name, None, None))
            }
            RichTmuxAction::RenameSession {
                session_name,
                new_name,
            } => {
                let Some(next) = sanitize_tmux_session_name(&new_name) else {
                    return RuntimeOpOutput::err("Missing params");
                };
                if session_name.is_empty() {
                    return RuntimeOpOutput::err("Missing params");
                }
                format!(
                    "rename-session -t {} {}",
                    tmux_target(&session_name, None, None),
                    sh_quote(&next)
                )
            }
            RichTmuxAction::DetachSession { session_name } => {
                if session_name.is_empty() {
                    return RuntimeOpOutput::err("Missing sessionName");
                }
                format!(
                    "detach-client -s {}",
                    tmux_target(&session_name, None, None)
                )
            }
            RichTmuxAction::CreateWindow {
                session_name,
                window_name,
            } => {
                if session_name.is_empty() {
                    return RuntimeOpOutput::err("Missing sessionName");
                }
                let name_arg = window_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| {
                        let clipped: String = s.chars().take(64).collect();
                        format!(" -n {}", sh_quote(&clipped))
                    })
                    .unwrap_or_default();
                format!(
                    "new-window -t {}{}",
                    tmux_target(&session_name, None, None),
                    name_arg
                )
            }
            RichTmuxAction::KillWindow {
                session_name,
                window_index,
            } => {
                if session_name.is_empty() {
                    return RuntimeOpOutput::err("Missing params");
                }
                format!(
                    "kill-window -t {}",
                    tmux_target(&session_name, Some(window_index), None)
                )
            }
            RichTmuxAction::RenameWindow {
                session_name,
                window_index,
                new_name,
            } => {
                let next: String = new_name.trim().chars().take(64).collect();
                if session_name.is_empty() || next.is_empty() {
                    return RuntimeOpOutput::err("Missing params");
                }
                format!(
                    "rename-window -t {} {}",
                    tmux_target(&session_name, Some(window_index), None),
                    sh_quote(&next)
                )
            }
            RichTmuxAction::KillPane {
                session_name,
                window_index,
                pane_index,
            } => {
                if session_name.is_empty() {
                    return RuntimeOpOutput::err("Missing params");
                }
                format!(
                    "kill-pane -t {}",
                    tmux_target(&session_name, Some(window_index), Some(pane_index))
                )
            }
            RichTmuxAction::SplitPane {
                session_name,
                window_index,
                pane_index,
                direction,
            } => {
                if session_name.is_empty() {
                    return RuntimeOpOutput::err("Missing params");
                }
                let flag = match direction {
                    TmuxSplitDirection::Vertical => "-v",
                    TmuxSplitDirection::Horizontal => "-h",
                };
                format!(
                    "split-window -t {} {flag}",
                    tmux_target(&session_name, Some(window_index), pane_index)
                )
            }
            RichTmuxAction::SendKeys {
                session_name,
                window_index,
                pane_index,
                keys,
                enter,
            } => {
                if session_name.is_empty() {
                    return RuntimeOpOutput::err("Missing params");
                }
                let enter_suffix = if enter { " C-m" } else { "" };
                format!(
                    "send-keys -t {} {}{}",
                    tmux_target(&session_name, Some(window_index), Some(pane_index)),
                    sh_quote(&keys),
                    enter_suffix
                )
            }
            RichTmuxAction::SelectWindow {
                session_name,
                window_index,
            } => {
                if session_name.is_empty() {
                    return RuntimeOpOutput::err("Missing params");
                }
                format!(
                    "select-window -t {}",
                    tmux_target(&session_name, Some(window_index), None)
                )
            }
            RichTmuxAction::KillServer => "kill-server".to_string(),
        };

        let res = self.run_tmux(session_id, &args, 8000).await;
        if !res.success {
            return RuntimeOpOutput::from_failure(&res);
        }
        RuntimeOpOutput::ok(())
    }
}
