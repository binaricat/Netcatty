use super::*;

impl DefaultSystemManagerService {
    async fn run_container_cmd(
        &self,
        session_id: &str,
        args: &str,
        timeout_ms: u64,
        runtime: ContainerRuntime,
    ) -> BridgeExecResult {
        let bin = runtime.binary();
        let cmd = build_runtime_command(runtime, args);
        let result = self
            .exec_on_session(session_id, &cmd, timeout_ms, SessionExecOptions::default())
            .await;
        if result.is_successful_command() {
            return result;
        }

        if is_runtime_socket_permission_error(runtime, &result) {
            let probe = if runtime == ContainerRuntime::Docker {
                format!("env LC_ALL=C sudo -n {cmd}")
            } else {
                format!("sudo {cmd}")
            };
            let nopasswd = self
                .exec_on_session(
                    session_id,
                    &probe,
                    timeout_ms,
                    SessionExecOptions::default(),
                )
                .await;
            if nopasswd.is_successful_command() {
                return nopasswd;
            }
            // The command queue serializes exec, not credential lookup. A second
            // table must wait for a pending password attempt before reading it.
            let _auth = if runtime == ContainerRuntime::Docker {
                if !nopasswd.stderr.lines().any(|line| line.trim() == "sudo: a password is required") {
                    return user_facing_runtime_failure(runtime, &nopasswd, "sudo docker failed");
                }
                Some(self.docker_auth.lock().await)
            } else {
                None
            };
            let sudo_password = self
                .get_session_meta(session_id)
                .and_then(|m| m.sudo_password().map(ToString::to_string));
            if runtime == ContainerRuntime::Docker && sudo_password.is_none() {
                return BridgeExecResult {
                    error_code: Some("dockerSudoRequired".into()),
                    ..BridgeExecResult::err("sudo: a password is required")
                };
            }
            let mut last_sudo = nopasswd;

            if let Some(pw) = sudo_password {
                let with_pw = self
                    .exec_on_session(
                        session_id,
                        &format!("sudo -S -p '' {cmd}"),
                        timeout_ms,
                        SessionExecOptions {
                            stdin: Some(format!("{pw}\n")),
                            max_buffer: None,
                        },
                    )
                    .await;
                if with_pw.is_successful_command() {
                    return with_pw;
                }
                if runtime == ContainerRuntime::Docker {
                    // A failed password must never be replayed by background polling.
                    if let Some(meta) = self.session_meta.write().get_mut(session_id) {
                        meta.system_manager_sudo_password = None;
                    }
                    let message = with_pw.command_error("sudo docker failed");
                    let reason = message.lines().filter(|line| !line.starts_with("Could not chdir to home directory "))
                        .collect::<Vec<_>>().join("\n");
                    return BridgeExecResult::err(reason.replace(&pw, "***"));
                }
                last_sudo = with_pw;
            }

            let fallback = format!(
                "sudo {bin} exited with code {}",
                last_sudo
                    .code
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| "unknown".into())
            );
            return user_facing_runtime_failure(runtime, &last_sudo, &fallback);
        }

        if !result.success {
            if runtime == ContainerRuntime::Nerdctl
                && is_nerdctl_unreachable_error(&result.command_error(""))
            {
                return user_facing_runtime_failure(runtime, &result, &format!("{bin} failed"));
            }
            return result;
        }
        if let Some(code) = result.code.filter(|&c| c != 0) {
            return user_facing_runtime_failure(
                runtime,
                &result,
                &format!("{bin} exited with code {code}"),
            );
        }
        result
    }

    pub async fn list_containers_for_runtime(
        &self,
        session_id: &str,
        runtime: ContainerRuntime,
    ) -> RuntimeOpOutput<Vec<RichDockerContainerInfo>> {
        let res = self
            .run_container_cmd(session_id, "ps -a --format '{{json .}}'", 12_000, runtime)
            .await;
        if !res.success {
            return RuntimeOpOutput::from_failure(&res);
        }
        RuntimeOpOutput::ok(parse_docker_containers_rich(&res.stdout))
    }

    pub async fn list_images_for_runtime(
        &self,
        session_id: &str,
        runtime: ContainerRuntime,
    ) -> RuntimeOpOutput<Vec<RichDockerImageInfo>> {
        let res = self
            .run_container_cmd(session_id, "images --format '{{json .}}'", 12_000, runtime)
            .await;
        if !res.success {
            return RuntimeOpOutput::from_failure(&res);
        }
        RuntimeOpOutput::ok(parse_docker_images_rich(&res.stdout))
    }

    pub async fn get_container_stats_for_runtime(
        &self,
        session_id: &str,
        ids: &[String],
        runtime: ContainerRuntime,
    ) -> RuntimeOpOutput<Vec<RichDockerStatInfo>> {
        let id_arg: Vec<String> = ids
            .iter()
            .map(|id| sanitize_docker_id(id))
            .filter(|id| !id.is_empty())
            .collect();
        let args = if id_arg.is_empty() {
            "stats --no-stream --format '{{json .}}'".to_string()
        } else {
            format!(
                "stats --no-stream --format '{{{{json .}}}}' {}",
                id_arg.join(" ")
            )
        };
        let res = self
            .run_container_cmd(session_id, &args, 15_000, runtime)
            .await;
        if !res.success {
            return RuntimeOpOutput::from_failure(&res);
        }
        RuntimeOpOutput::ok(parse_docker_stats_rich(&res.stdout))
    }

    pub async fn inspect_container_summary(
        &self,
        session_id: &str,
        container_id: &str,
        runtime: ContainerRuntime,
    ) -> RuntimeOpOutput<Value> {
        let safe_id = sanitize_docker_id(container_id);
        if safe_id.is_empty() {
            return RuntimeOpOutput::err("Missing params");
        }
        let res = self
            .run_container_cmd(session_id, &format!("inspect {safe_id}"), 10_000, runtime)
            .await;
        if !res.success {
            return RuntimeOpOutput::from_failure(&res);
        }
        match parse_json_value(&res.stdout) {
            Ok(parsed) => {
                let info = if let Some(arr) = parsed.as_array() {
                    arr.first()
                } else {
                    Some(&parsed)
                };
                match info.and_then(summarize_container_inspect) {
                    Some(summary) => RuntimeOpOutput::ok(summary),
                    None => RuntimeOpOutput::err("Failed to parse inspect output"),
                }
            }
            Err(_) => RuntimeOpOutput::err("Failed to parse inspect output"),
        }
    }

    pub async fn inspect_image_summary(
        &self,
        session_id: &str,
        image_id: &str,
        runtime: ContainerRuntime,
    ) -> RuntimeOpOutput<Value> {
        let safe_id = sanitize_docker_id(image_id);
        if safe_id.is_empty() {
            return RuntimeOpOutput::err("Missing params");
        }
        let res = self
            .run_container_cmd(
                session_id,
                &format!("image inspect {safe_id}"),
                10_000,
                runtime,
            )
            .await;
        if !res.success {
            return RuntimeOpOutput::from_failure(&res);
        }
        match parse_json_value(&res.stdout) {
            Ok(parsed) => {
                let info = if let Some(arr) = parsed.as_array() {
                    arr.first()
                } else {
                    Some(&parsed)
                };
                match info.and_then(summarize_image_inspect) {
                    Some(summary) => RuntimeOpOutput::ok(summary),
                    None => RuntimeOpOutput::err("Failed to parse image inspect output"),
                }
            }
            Err(_) => RuntimeOpOutput::err("Failed to parse image inspect output"),
        }
    }

    pub async fn container_action_rich(
        &self,
        session_id: &str,
        container_id: &str,
        action: RichDockerAction,
        runtime: ContainerRuntime,
    ) -> RuntimeOpOutput<()> {
        let safe_id = sanitize_docker_id(container_id);
        if safe_id.is_empty() {
            return RuntimeOpOutput::err("Missing params");
        }
        let args = match action {
            RichDockerAction::Start => format!("start {safe_id}"),
            RichDockerAction::Stop => format!("stop {safe_id}"),
            RichDockerAction::Restart => format!("restart {safe_id}"),
            RichDockerAction::Remove => format!("rm -f {safe_id}"),
            RichDockerAction::Pause => format!("pause {safe_id}"),
            RichDockerAction::Unpause => format!("unpause {safe_id}"),
            RichDockerAction::Kill => format!("kill {safe_id}"),
            RichDockerAction::Rename { new_name } => {
                let Some(next) = sanitize_container_name(&new_name) else {
                    return RuntimeOpOutput::err("Invalid container name");
                };
                format!("rename {safe_id} {}", sh_quote(&next))
            }
        };
        let res = self
            .run_container_cmd(session_id, &args, 15_000, runtime)
            .await;
        if !res.success {
            return RuntimeOpOutput::from_failure(&res);
        }
        RuntimeOpOutput::ok(())
    }

    pub async fn image_action(
        &self,
        session_id: &str,
        action: ContainerImageAction,
        runtime: ContainerRuntime,
    ) -> RuntimeOpOutput<String> {
        let (args, timeout_ms) = match action {
            ContainerImageAction::Pull { image_ref } => {
                let Some(r) = sanitize_image_ref(&image_ref) else {
                    return RuntimeOpOutput::err("Missing image reference");
                };
                (format!("pull {}", sh_quote(&r)), 600_000)
            }
            ContainerImageAction::Remove {
                image_id,
                force,
                repository,
                tag,
            } => {
                let repo = repository.unwrap_or_default().trim().to_string();
                let tag_name = tag.unwrap_or_default().trim().to_string();
                let tagged =
                    !repo.is_empty() && !tag_name.is_empty() && repo != "<none>" && tag_name != "<none>";
                if tagged {
                    let Some(r) = sanitize_image_ref(&format!("{repo}:{tag_name}")) else {
                        return RuntimeOpOutput::err("Invalid image reference");
                    };
                    (format!("rmi {}", sh_quote(&r)), 15_000)
                } else {
                    let safe_id = sanitize_docker_id(&image_id);
                    if safe_id.is_empty() {
                        return RuntimeOpOutput::err("Missing image id");
                    }
                    let force_flag = if force { " -f" } else { "" };
                    (format!("rmi{force_flag} {safe_id}"), 15_000)
                }
            }
            ContainerImageAction::Prune { all } => {
                let all_flag = if all { " -a" } else { "" };
                (format!("image prune{all_flag} -f"), 120_000)
            }
            ContainerImageAction::Tag {
                image_id,
                repository,
                tag,
            } => {
                let safe_id = sanitize_docker_id(&image_id);
                let repo = sanitize_image_ref(&repository);
                let tag_name: String = tag
                    .unwrap_or_default()
                    .trim()
                    .chars()
                    .take(128)
                    .collect();
                let tag_name = if tag_name.is_empty() {
                    "latest".to_string()
                } else {
                    tag_name
                };
                let (Some(repo), false) = (repo, safe_id.is_empty()) else {
                    return RuntimeOpOutput::err("Missing params");
                };
                (
                    format!("tag {safe_id} {}", sh_quote(&format!("{repo}:{tag_name}"))),
                    15_000,
                )
            }
        };

        let res = self
            .run_container_cmd(session_id, &args, timeout_ms, runtime)
            .await;
        if !res.success {
            return RuntimeOpOutput::from_failure(&res);
        }
        RuntimeOpOutput::ok(res.stdout)
    }

    // -----------------------------------------------------------------------
    // Kubernetes Ops (`kubectlOps.cjs`)
    // -----------------------------------------------------------------------

    pub async fn kubectl_run(&self, session_id: &str, op: KubectlOp) -> KubectlOpOutput {
        let meta = self.get_session_meta(session_id).unwrap_or_default();
        let shell = if meta.is_local_windows() {
            PopupShell::Powershell
        } else {
            PopupShell::Posix
        };

        let fail = |res: &BridgeExecResult, fallback: &str| -> KubectlOpOutput {
            let raw = res.command_error(fallback);
            if is_kubectl_unreachable_error(&raw) {
                tracing::error!(target: "netcatty::kubectl", "{raw}");
                return KubectlOpOutput {
                    success: false,
                    error: None,
                    error_code: Some("clusterUnreachable".to_string()),
                    contexts: None,
                    namespaces: None,
                    pods: None,
                };
            }
            KubectlOpOutput {
                success: false,
                error: Some(raw),
                error_code: None,
                contexts: None,
                namespaces: None,
                pods: None,
            }
        };

        match op {
            KubectlOp::Contexts => {
                let res = self
                    .exec_on_session(
                        session_id,
                        build_kubectl_contexts_command(),
                        10_000,
                        SessionExecOptions::default(),
                    )
                    .await;
                if !res.is_successful_command() {
                    return fail(&res, "kubectl exited");
                }
                match parse_kubeconfig_contexts(&res.stdout) {
                    Ok(parsed) => KubectlOpOutput {
                        success: true,
                        error: None,
                        error_code: None,
                        contexts: Some(parsed),
                        namespaces: None,
                        pods: None,
                    },
                    Err(_) => KubectlOpOutput {
                        success: false,
                        error: Some("Failed to parse Kubernetes contexts".into()),
                        error_code: None,
                        contexts: None,
                        namespaces: None,
                        pods: None,
                    },
                }
            }
            KubectlOp::Namespaces { context } => {
                let Some(cmd) = build_kubectl_namespaces_command(&context, shell) else {
                    return KubectlOpOutput {
                        success: false,
                        error: Some("Invalid context".into()),
                        error_code: None,
                        contexts: None,
                        namespaces: None,
                        pods: None,
                    };
                };
                let res = self
                    .exec_on_session(session_id, &cmd, 12_000, SessionExecOptions::default())
                    .await;
                if !res.is_successful_command() {
                    return fail(&res, "kubectl exited");
                }
                match parse_namespace_list(&res.stdout) {
                    Ok(ns) => KubectlOpOutput {
                        success: true,
                        error: None,
                        error_code: None,
                        contexts: None,
                        namespaces: Some(ns),
                        pods: None,
                    },
                    Err(_) => KubectlOpOutput {
                        success: false,
                        error: Some("Failed to parse Kubernetes namespaces".into()),
                        error_code: None,
                        contexts: None,
                        namespaces: None,
                        pods: None,
                    },
                }
            }
            KubectlOp::Pods { context, namespace } => {
                let Some(cmd) = build_kubectl_pods_command(&context, Some(&namespace), shell) else {
                    return KubectlOpOutput {
                        success: false,
                        error: Some("Invalid context or namespace".into()),
                        error_code: None,
                        contexts: None,
                        namespaces: None,
                        pods: None,
                    };
                };
                let res = self
                    .exec_on_session(session_id, &cmd, 15_000, SessionExecOptions::default())
                    .await;
                if !res.is_successful_command() {
                    return fail(&res, "kubectl exited");
                }
                match parse_kubectl_pod_list(&res.stdout, now_epoch_ms() as i64) {
                    Ok(pods) => KubectlOpOutput {
                        success: true,
                        error: None,
                        error_code: None,
                        contexts: None,
                        namespaces: None,
                        pods: Some(pods),
                    },
                    Err(_) => KubectlOpOutput {
                        success: false,
                        error: Some("Failed to parse Kubernetes pods".into()),
                        error_code: None,
                        contexts: None,
                        namespaces: None,
                        pods: None,
                    },
                }
            }
            KubectlOp::Delete {
                context,
                namespace,
                pod,
            } => {
                let Some(cmd) =
                    build_kubectl_delete_pod_command(&context, &namespace, &pod, shell)
                else {
                    return KubectlOpOutput {
                        success: false,
                        error: Some("Invalid pod".into()),
                        error_code: None,
                        contexts: None,
                        namespaces: None,
                        pods: None,
                    };
                };
                let res = self
                    .exec_on_session(session_id, &cmd, 20_000, SessionExecOptions::default())
                    .await;
                if !res.is_successful_command() {
                    return fail(&res, "kubectl delete failed");
                }
                KubectlOpOutput {
                    success: true,
                    error: None,
                    error_code: None,
                    contexts: None,
                    namespaces: None,
                    pods: None,
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // Accelerator Ops (`gpuOps.cjs`: NVIDIA + Huawei Ascend NPU)
    // -----------------------------------------------------------------------

    pub async fn list_accelerators(&self, session_id: &str) -> RuntimeOpOutput<AcceleratorSnapshot> {
        let meta = self.get_session_meta(session_id).unwrap_or_default();
        let script = if meta.is_local_windows() {
            accelerator_collect_script_windows()
        } else {
            accelerator_collect_script_posix()
        };
        let res = self
            .exec_on_session(session_id, &script, 15_000, SessionExecOptions::default())
            .await;
        if res.pending {
            return RuntimeOpOutput::from_failure(&res);
        }
        if !res.success {
            return RuntimeOpOutput::err(res.command_error("Failed to query accelerators"));
        }
        RuntimeOpOutput::ok(parse_accelerator_snapshot(&res.stdout))
    }

    // -----------------------------------------------------------------------
    // Listening Ports Ops (`portOps.cjs`)
    // -----------------------------------------------------------------------

    pub async fn list_listening_ports_rich(
        &self,
        session_id: &str,
    ) -> RuntimeOpOutput<Vec<RichListeningPortInfo>> {
        let meta = self.get_session_meta(session_id).unwrap_or_default();
        let script = if meta.is_local_windows() {
            LISTEN_PORTS_SCRIPT_WINDOWS.to_string()
        } else {
            listen_ports_script_posix()
        };
        let res = self
            .exec_on_session(
                session_id,
                &script,
                12_000,
                SessionExecOptions {
                    stdin: None,
                    max_buffer: Some(LISTEN_PORTS_MAX_BUFFER),
                },
            )
            .await;
        if res.pending {
            return RuntimeOpOutput::from_failure(&res);
        }
        if !res.success {
            return RuntimeOpOutput::err(res.command_error("Failed to list ports"));
        }
        RuntimeOpOutput::ok(parse_listening_ports_rich(&res.stdout))
    }

    // -----------------------------------------------------------------------
    // Systemd Service Ops (`serviceOps.cjs`: system + --user + 3-stage sudo)
    // -----------------------------------------------------------------------

    pub async fn list_services_rich(
        &self,
        session_id: &str,
    ) -> RuntimeOpOutput<Vec<RichSystemdUnitInfo>> {
        let script = list_services_script_posix();
        let res = self
            .exec_on_session(
                session_id,
                &script,
                20_000,
                SessionExecOptions {
                    stdin: None,
                    max_buffer: Some(SERVICES_MAX_BUFFER),
                },
            )
            .await;
        if res.pending {
            return RuntimeOpOutput::from_failure(&res);
        }
        if !res.success {
            return RuntimeOpOutput::err(res.command_error("Failed to list services"));
        }
        RuntimeOpOutput::ok(parse_service_list(&res.stdout))
    }

    pub async fn service_action_with_scope(
        &self,
        session_id: &str,
        unit_name: &str,
        action: SystemdAction,
        scope: ServiceScope,
    ) -> RuntimeOpOutput<()> {
        let Some(unit) = sanitize_unit_name(unit_name) else {
            return RuntimeOpOutput::err("Missing sessionId or unitName");
        };
        let verb = match action {
            SystemdAction::Start => "start",
            SystemdAction::Stop => "stop",
            SystemdAction::Restart => "restart",
            SystemdAction::Reload => "reload",
            SystemdAction::Enable => "enable",
            SystemdAction::Disable => "disable",
        };
        let user_flag = if scope == ServiceScope::User {
            "--user "
        } else {
            ""
        };
        let base_cmd = format!("systemctl {user_flag}{verb} {}", sh_quote(&unit));
        let wrapped = format!("exec sh -c {}", serde_json::to_string(&base_cmd).unwrap());
        let res = self
            .exec_on_session(session_id, &wrapped, 30_000, SessionExecOptions::default())
            .await;
        if res.pending {
            return RuntimeOpOutput::from_failure(&res);
        }
        if res.is_successful_command() {
            return RuntimeOpOutput::ok(());
        }

        // User-scope units never escalate via sudo.
        if scope == ServiceScope::User || !is_service_permission_denied(&res) {
            return RuntimeOpOutput::err(res.command_error(&format!("systemctl {verb} failed")));
        }

        let sudo_password = self
            .get_session_meta(session_id)
            .and_then(|m| m.sudo_password().map(ToString::to_string));

        let pwless_cmd = format!(
            "exec sh -c {}",
            serde_json::to_string(&format!("sudo systemctl {verb} {}", sh_quote(&unit))).unwrap()
        );
        let pwless = self
            .exec_on_session(
                session_id,
                &pwless_cmd,
                30_000,
                SessionExecOptions::default(),
            )
            .await;
        if pwless.pending {
            return RuntimeOpOutput::from_failure(&pwless);
        }
        if pwless.is_successful_command() {
            return RuntimeOpOutput::ok(());
        }

        if let Some(pw) = sudo_password {
            let with_pw_cmd = format!(
                "exec sh -c {}",
                serde_json::to_string(&format!(
                    "sudo -S -p '' systemctl {verb} {}",
                    sh_quote(&unit)
                ))
                .unwrap()
            );
            let with_pw = self
                .exec_on_session(
                    session_id,
                    &with_pw_cmd,
                    30_000,
                    SessionExecOptions {
                        stdin: Some(format!("{pw}\n")),
                        max_buffer: None,
                    },
                )
                .await;
            if with_pw.pending {
                return RuntimeOpOutput::from_failure(&with_pw);
            }
            if with_pw.is_successful_command() {
                return RuntimeOpOutput::ok(());
            }
            return RuntimeOpOutput::err(
                with_pw.command_error(&format!("sudo systemctl {verb} failed")),
            );
        }

        let source_err = if !pwless.success { &pwless } else { &res };
        RuntimeOpOutput::err(
            source_err.command_error(&format!("systemctl {verb} failed (sudo required)")),
        )
    }

    // -----------------------------------------------------------------------
    // Tmux Ops (`tmuxEnv.cjs` + `tmuxOps.cjs`: socket discovery & 11 actions)
    // -----------------------------------------------------------------------

}
