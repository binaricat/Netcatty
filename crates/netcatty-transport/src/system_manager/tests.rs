use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

// -----------------------------------------------------------------------
// 1. execConnHealth.test.cjs + execOnSession.stdin.test.cjs
// -----------------------------------------------------------------------

#[test]
fn transport_exec_error_detects_all_nine_signatures_and_ignores_command_errors() {
    assert!(is_transport_exec_error("Not connected"));
    assert!(is_transport_exec_error("Connection lost"));
    assert!(is_transport_exec_error("socket hang up"));
    assert!(is_transport_exec_error("read ECONNRESET"));
    assert!(is_transport_exec_error("stream closed"));
    assert!(is_transport_exec_error("socket destroyed"));
    assert!(is_transport_exec_error("Channel open failure: open failed"));
    assert!(is_transport_exec_error("Unable to exec"));
    assert!(is_transport_exec_error("No response from server"));

    assert!(!is_transport_exec_error("docker: no such container"));
    assert!(!is_transport_exec_error("permission denied"));
}

#[tokio::test]
async fn single_channel_bastion_refuses_exec_without_calling_executor() {
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_c = calls.clone();
    let svc = DefaultSystemManagerService::with_custom_exec(Arc::new(move |_, _, _, _| {
        calls_c.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { BridgeExecResult::ok("ok", "", 0) })
    }));
    svc.set_session_meta(
        "bastion",
        SessionExecMeta {
            single_channel_ssh: true,
            ..Default::default()
        },
    );
    let res = svc
        .exec_on_session("bastion", "uname -s", 5000, SessionExecOptions::default())
        .await;
    assert!(!res.success);
    assert_eq!(res.error_code.as_deref(), Some(ERR_SINGLE_CHANNEL_BASTION));
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn exec_queue_serializes_concurrent_calls_per_session() {
    let in_flight = Arc::new(AtomicUsize::new(0));
    let max_concurrent = Arc::new(AtomicUsize::new(0));
    let inf = in_flight.clone();
    let maxc = max_concurrent.clone();
    let svc = Arc::new(DefaultSystemManagerService::with_custom_exec(Arc::new(
        move |_, _, _, _| {
            let inf = inf.clone();
            let maxc = maxc.clone();
            Box::pin(async move {
                let cur = inf.fetch_add(1, Ordering::SeqCst) + 1;
                maxc.fetch_max(cur, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(15)).await;
                inf.fetch_sub(1, Ordering::SeqCst);
                BridgeExecResult::ok("done", "", 0)
            })
        },
    )));
    let (r1, r2, r3) = tokio::join!(
        svc.exec_on_session("s1", "cmd1", 5000, SessionExecOptions::default()),
        svc.exec_on_session("s1", "cmd2", 5000, SessionExecOptions::default()),
        svc.exec_on_session("s1", "cmd3", 5000, SessionExecOptions::default()),
    );
    assert!(r1.success && r2.success && r3.success);
    assert_eq!(max_concurrent.load(Ordering::SeqCst), 1);
}

// -----------------------------------------------------------------------
// 2. systemManagerBridge.processes.test.cjs
// -----------------------------------------------------------------------

#[test]
fn capability_script_and_parser_cover_all_twelve_flags_and_ignore_echoed_lines() {
    let script = capability_script_posix();
    assert!(script.contains("command -v docker"));
    assert!(script.contains("command -v podman"));
    assert!(script.contains("command -v nerdctl"));
    assert!(script.contains("nerdctl info"));
    assert!(script.contains("permission denied"));
    assert!(script.contains("command -v kubectl"));
    assert!(script.contains("command -v nvidia-smi"));
    assert!(script.contains("command -v npu-smi"));
    assert!(script.contains("command -v ss"));
    assert!(script.contains("command -v netstat"));
    assert!(script.contains("command -v lsof"));
    assert!(script.contains("command -v systemctl"));
    assert!(!script.contains("docker info"));
    assert!(!script.contains("docker.sock"));

    let echoed = [
        "command -v docker >/dev/null && printf __NC_DOCKER__=1",
        "__NC_OS__=Linux",
        "ID=alpine",
        "__NC_DOCKER__=1",
        "__NC_PODMAN__=1",
        "echo __NC_NERDCTL__=1 trailing",
        "__NC_KUBECTL__=1",
        "__NC_NVIDIA_SMI__=1",
        "__NC_SS__=1",
        "__NC_SYSTEMCTL__=1",
    ]
    .join("\n");
    let caps = parse_extended_capabilities(&echoed, false, "darwin");
    assert_eq!(caps.target_os, "linux");
    assert_eq!(caps.distro.as_deref(), Some("alpine"));
    assert!(caps.has_docker);
    assert!(caps.has_podman);
    assert!(!caps.has_nerdctl);
    assert!(caps.has_kubectl);
    assert!(caps.has_nvidia_smi);
    assert!(!caps.has_npu_smi);
    assert!(caps.has_ss);
    assert!(caps.has_systemctl);
}

#[test]
fn process_parser_handles_centos7_posix_and_busybox_top_and_ps() {
    assert!(PROCESS_LIST_SCRIPT_POSIX.contains(
        "ps -eo pid= -o ppid= -o user= -o stat= -o pcpu= -o pmem= -o rss= -o vsz= -o etime= -o args="
    ));
    assert!(!PROCESS_LIST_SCRIPT_POSIX.contains("head -n 2000"));
    assert!(PROCESS_LIST_SCRIPT_POSIX.contains("top -b -n 1"));
    assert!(PROCESS_LIST_SCRIPT_POSIX.contains("ps ww"));

    // CentOS 7 POSIX ps
    let posix = "     1      0 root     Ss    0.0  0.0  4060 191024  2-19:23:42 /usr/lib/systemd/systemd --switched-root --system --deserialize 21\n";
    let p = parse_process_lines(posix);
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].pid, 1);
    assert_eq!(p[0].vsz_kb, 191024);
    assert_eq!(p[0].elapsed, "2-19:23:42");
    assert_eq!(
        p[0].command,
        "/usr/lib/systemd/systemd --switched-root --system --deserialize 21"
    );

    // BusyBox top without CPU column + with %
    let bb_top = "  PID  PPID USER     STAT   VSZ %VSZ %CPU COMMAND\n    1     0 root     S     1356   1%   2% /sbin/procd\n  411     1 root     R    97.6m  10%   7% /sbin/ubusd\n";
    let p2 = parse_process_lines(bb_top);
    assert_eq!(p2.len(), 2);
    assert_eq!(p2[0].cpu_percent, 2.0);
    assert_eq!(p2[0].mem_percent, 1.0);
    assert_eq!(p2[1].vsz_kb, 99942);
    assert_eq!(p2[1].cpu_percent, 7.0);
    assert_eq!(p2[1].mem_percent, 10.0);

    // BusyBox top WITH CPU column & without %
    let bb_top_cpu = "    1     0 root     S     1356   1.0   0   2.0 /sbin/procd\n  411     1 root     R    97.6m  10.0   3   7.0 /sbin/ubusd\n";
    let p3 = parse_process_lines(bb_top_cpu);
    assert_eq!(p3.len(), 2);
    assert_eq!(p3[0].cpu_percent, 2.0);
    assert_eq!(p3[1].mem_percent, 10.0);
    assert_eq!(p3[1].command, "/sbin/ubusd");

    // Plain BusyBox ps
    let bb_ps = "  PID USER       VSZ STAT COMMAND\n    1 root      1356 S    /sbin/procd\n  411 root     97.6m S    /sbin/ubusd\n";
    let p4 = parse_process_lines(bb_ps);
    assert_eq!(p4.len(), 2);
    assert_eq!(p4[0].command, "/sbin/procd");
    assert_eq!(p4[1].vsz_kb, 99942);
}

#[tokio::test]
async fn signal_process_enforces_whitelist_renice_windows_and_pending() {
    assert_eq!(
        build_process_signal_command(42, Some("KILL"), None).unwrap(),
        "kill -9 42"
    );
    assert_eq!(
        build_process_signal_command(42, Some("TERM"), None).unwrap(),
        "kill -15 42"
    );
    assert_eq!(
        build_process_signal_command(42, Some("STOP"), None).unwrap(),
        "kill -s STOP 42"
    );
    assert_eq!(
        build_process_signal_command(42, None, Some(-5)).unwrap(),
        "renice -5 -p 42"
    );
    assert!(build_process_signal_command(42, None, Some(25)).is_err());
    assert!(build_process_signal_command(42, Some("SEGV"), None).is_err());
    assert!(build_process_signal_command(0, Some("TERM"), None).is_err());

    // Windows local rejects STOP and renice
    let svc = DefaultSystemManagerService::with_custom_exec(Arc::new(|_, _, _, _| {
        Box::pin(async { BridgeExecResult::ok("", "", 0) })
    }));
    svc.set_session_meta(
        "local-win",
        SessionExecMeta {
            is_local: true,
            platform: "win32".into(),
            ..Default::default()
        },
    );
    let stop_res = svc
        .signal_process_extended("local-win", 42, Some("STOP"), None)
        .await;
    assert!(!stop_res.success);
    assert!(stop_res.error.unwrap().to_ascii_lowercase().contains("not supported on windows"));

    let nice_res = svc
        .signal_process_extended("local-win", 42, None, Some(5))
        .await;
    assert!(!nice_res.success);

    // Mosh pending propagation
    svc.set_session_meta(
        "mosh1",
        SessionExecMeta {
            mosh_handshake_pending: true,
            ..Default::default()
        },
    );
    let pending_res = svc
        .signal_process_extended("mosh1", 42, Some("TERM"), None)
        .await;
    assert!(!pending_res.success);
    assert!(pending_res.pending);
}

#[tokio::test]
async fn setup_osc7_tracking_propagates_stdout_and_nonzero_errors() {
    let svc = DefaultSystemManagerService::with_custom_exec(Arc::new(|_, cmd, _, _| {
        Box::pin(async move {
            if cmd.contains("fail") {
                BridgeExecResult::ok("", "unsupported shell\n", 2)
            } else {
                BridgeExecResult::ok("__NETCATTY_OSC7_SETUP_SHELL__=bash\n", "", 0)
            }
        })
    }));
    let ok = svc.setup_osc7_tracking("s1", "printf setup").await;
    assert!(ok.success);
    assert_eq!(ok.stdout, "__NETCATTY_OSC7_SETUP_SHELL__=bash\n");

    let bad = svc.setup_osc7_tracking("s1", "fail").await;
    assert!(!bad.success);
    assert_eq!(bad.code, Some(2));
    assert!(bad.error.unwrap().contains("unsupported shell"));
}

// -----------------------------------------------------------------------
// 3. dockerOps.test.cjs + containerRuntime.shared.test.cjs
// -----------------------------------------------------------------------

#[tokio::test]
async fn docker_sudo_challenge_survives_home_warning_without_replaying_a_rejected_password() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let counter = attempts.clone();
    let svc = DefaultSystemManagerService::with_custom_exec(Arc::new(move |_, cmd, _, opts| {
        let stderr = if let Some(input) = opts.stdin {
            assert_eq!(input, "wrong\n");
            counter.fetch_add(1, Ordering::SeqCst);
            "Could not chdir to home directory /home/lab: No such file or directory\nsudo: 1 incorrect password attempt (wrong)"
        } else if cmd.contains("sudo -n") {
            "Could not chdir to home directory /home/lab: No such file or directory\nsudo: a password is required\n"
        } else {
            "permission denied while trying to connect to /var/run/docker.sock"
        };
        Box::pin(async move {
            tokio::task::yield_now().await;
            BridgeExecResult::ok("", stderr, 1)
        })
    }));
    svc.set_session_meta("lab", SessionExecMeta {
        system_manager_sudo_password: Some("wrong".into()),
        ..Default::default()
    });
    let (containers, images) = tokio::join!(
        svc.list_containers_for_runtime("lab", ContainerRuntime::Docker),
        svc.list_images_for_runtime("lab", ContainerRuntime::Docker),
    );
    let errors = [containers.error, images.error];
    assert!(errors.iter().any(|error| error.as_deref() == Some("sudo: 1 incorrect password attempt (***)")));
    assert!([containers.error_code, images.error_code].iter().any(|code| code.as_deref() == Some("dockerSudoRequired")));
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn docker_ops_three_stage_sudo_fallback_and_podman_and_nerdctl() {
    let calls = Arc::new(RwLock::new(Vec::<(String, Option<String>)>::new()));
    let calls_c = calls.clone();
    let svc = DefaultSystemManagerService::with_custom_exec(Arc::new(
        move |_, cmd, _, opts| {
            let mut log = calls_c.write();
            log.push((cmd.clone(), opts.stdin.clone()));
            let step = log.len();
            Box::pin(async move {
                if step == 1 {
                    BridgeExecResult::ok(
                        "",
                        "permission denied while trying to connect to the Docker daemon socket",
                        1,
                    )
                } else if step == 2 {
                    BridgeExecResult::ok("", "sudo: a password is required", 1)
                } else {
                    BridgeExecResult::ok(
                        r#"{"ID":"abc123","Names":"web","Image":"nginx","State":"running"}"#,
                        "",
                        0,
                    )
                }
            })
        },
    ));
    svc.set_session_meta(
        "s1",
        SessionExecMeta {
            system_manager_sudo_password: Some("host-secret".into()),
            ..Default::default()
        },
    );
    let res = svc
        .list_containers_for_runtime("s1", ContainerRuntime::Docker)
        .await;
    assert!(res.success);
    assert_eq!(res.data.as_ref().unwrap().len(), 1);
    let recorded = calls.read().clone();
    assert_eq!(recorded.len(), 3);
    assert_eq!(recorded[0].0, "docker ps -a --format '{{json .}}'");
    assert_eq!(recorded[0].1, None);
    assert_eq!(recorded[1].0, "env LC_ALL=C sudo -n docker ps -a --format '{{json .}}'");
    assert_eq!(recorded[1].1, None);
    assert_eq!(
        recorded[2].0,
        "sudo -S -p '' docker ps -a --format '{{json .}}'"
    );
    assert_eq!(recorded[2].1.as_deref(), Some("host-secret\n"));

    // Nerdctl unreachable returns stable errorCode without leaking XDG_RUNTIME_DIR
    let nerd_svc = DefaultSystemManagerService::with_custom_exec(Arc::new(|_, _, _, _| {
        Box::pin(async {
            BridgeExecResult::ok(
                "",
                r#"time="2026-10-20T18:31:27+08:00" level=fatal msg="rootless containerd not running? environment variable XDG_RUNTIME_DIR is not set""#,
                1,
            )
        })
    }));
    let nerd_res = nerd_svc
        .list_containers_for_runtime("s1", ContainerRuntime::Nerdctl)
        .await;
    assert!(!nerd_res.success);
    assert_eq!(nerd_res.error_code.as_deref(), Some("nerdctlUnreachable"));
    assert!(nerd_res.error.is_none());
}

#[tokio::test]
async fn docker_image_rm_targets_tag_and_dangling_by_id() {
    let cmds = Arc::new(RwLock::new(Vec::<String>::new()));
    let cmds_c = cmds.clone();
    let svc = DefaultSystemManagerService::with_custom_exec(Arc::new(move |_, cmd, _, _| {
        cmds_c.write().push(cmd);
        Box::pin(async { BridgeExecResult::ok("", "", 0) })
    }));
    let tagged = svc
        .image_action(
            "s1",
            ContainerImageAction::Remove {
                image_id: "abc123".into(),
                force: false,
                repository: Some("localhost/alpine".into()),
                tag: Some("dev".into()),
            },
            ContainerRuntime::Podman,
        )
        .await;
    assert!(tagged.success);

    let dangling = svc
        .image_action(
            "s1",
            ContainerImageAction::Remove {
                image_id: "abc123".into(),
                force: true,
                repository: Some("<none>".into()),
                tag: Some("<none>".into()),
            },
            ContainerRuntime::Podman,
        )
        .await;
    assert!(dangling.success);

    let recorded = cmds.read().clone();
    assert_eq!(recorded[0], "podman rmi 'localhost/alpine:dev'");
    assert_eq!(recorded[1], "podman rmi -f abc123");
}

#[test]
fn docker_parsers_cover_podman_ports_images_and_network_sum() {
    let podman_c = parse_docker_containers_rich(
        r#"{
          "Id": "def",
          "Names": ["api"],
          "Ports": [
            { "host_ip": "127.0.0.1", "container_port": 80, "host_port": 8080, "range": 1, "protocol": "tcp" },
            { "host_ip": "", "container_port": 53, "host_port": 5353, "range": 2, "protocol": "udp" },
            { "host_ip": "::", "container_port": 443, "host_port": 8443, "protocol": "tcp,udp" }
          ],
          "ExposedPorts": { "80": ["tcp"], "443": ["tcp"], "90": ["tcp"] }
        }"#,
    );
    assert_eq!(podman_c[0].name, "api");
    assert_eq!(
        podman_c[0].ports,
        "127.0.0.1:8080->80/tcp, 0.0.0.0:5353-5354->53-54/udp, [::]:8443->443/tcp, [::]:8443->443/udp, 90/tcp"
    );

    let podman_imgs = parse_docker_images_rich(
        r#"[{
          "Id": "abc123",
          "Names": ["docker.io/library/alpine:3.20", "localhost/alpine:dev"],
          "Size": 7340032,
          "Created": 1700000000,
          "Digest": "sha256:deadbeef"
        }]"#,
    );
    assert_eq!(podman_imgs.len(), 2);
    assert_eq!(podman_imgs[0].repository, "docker.io/library/alpine");
    assert_eq!(podman_imgs[0].tag, "3.20");
    assert_eq!(podman_imgs[0].size, "7MB");
    assert_eq!(podman_imgs[1].name, "localhost/alpine:dev");

    let podman_stats = parse_docker_stats_rich(
        r#"[{
          "ContainerID": "abc123def456",
          "Name": "web",
          "CPU": 1.5,
          "MemUsage": 2097152,
          "MemLimit": 1073741824,
          "MemPerc": 0.2,
          "Network": {
            "eth0": { "RxBytes": 1000, "TxBytes": 2000 },
            "eth1": { "RxBytes": 500, "TxBytes": 250 }
          },
          "PIDs": 4
        }]"#,
    );
    assert_eq!(podman_stats[0].net_io, "1.5KB / 2.2KB");
    assert_eq!(podman_stats[0].mem_usage, "2MB / 1GB");
    assert_eq!(podman_stats[0].pids, 4);
}

#[test]
fn container_runtime_source_reconciliation_and_popup_builders() {
    let nerd = ContainerRuntimePreference {
        source: Some(ContainerSource::Nerdctl),
        engine: Some(ContainerRuntime::Nerdctl),
    };
    assert_eq!(
        reconcile_container_source(
            &[ContainerSource::Docker, ContainerSource::Podman],
            Some(ContainerSource::Nerdctl),
            Some(&nerd),
        ),
        Some(ContainerSource::Docker)
    );
    assert!(is_automatic_runtime_fallback(
        Some(&nerd),
        ContainerSource::Docker,
        &[ContainerSource::Docker, ContainerSource::Podman]
    ));
    assert_eq!(
        reconcile_container_source(
            &[
                ContainerSource::Docker,
                ContainerSource::Podman,
                ContainerSource::Nerdctl
            ],
            Some(ContainerSource::Docker),
            Some(&nerd),
        ),
        Some(ContainerSource::Nerdctl)
    );

    let docker_sh = build_container_exec_shell_command(
        ContainerRuntime::Docker,
        "587abcdef123",
        PopupShell::Posix,
    );
    assert!(docker_sh.starts_with("sh -c "));
    assert!(docker_sh.contains("docker inspect 587abcdef123"));
    assert!(docker_sh.contains("exec sudo docker exec -it 587abcdef123"));
    assert!(!docker_sh.contains('\n'));
    assert!(!docker_sh.contains("sudo -S"));

    let ps_logs =
        build_container_logs_command(ContainerRuntime::Podman, "abc123", PopupShell::Powershell);
    assert!(ps_logs.contains("$__nc_popup='__NC_POPUP__'; podman inspect abc123 >$null;"));

    let cmd_sh =
        build_container_exec_shell_command(ContainerRuntime::Nerdctl, "abc123", PopupShell::Cmd);
    assert!(cmd_sh.starts_with(
        "set \"__NC_POPUP__=1\"& nerdctl inspect abc123 >nul && nerdctl exec -it abc123"
    ));
}

// -----------------------------------------------------------------------
// 4. kubectlOps.test.cjs + containerRuntime.shared.test.cjs (K8s)
// -----------------------------------------------------------------------

#[test]
fn kubectl_parsers_and_command_builders_match_official() {
    let ctx = parse_kubeconfig_contexts(
        r#"{
          "current-context": "kind-kind",
          "contexts": [
            { "name": "kind-kind", "context": { "cluster": "kind-kind", "user": "kind-kind", "namespace": "app" } },
            { "name": "arn:aws:eks:us-west-2:123:cluster/prod", "context": { "cluster": "prod", "user": "admin" } }
          ],
          "users": [{ "name": "admin", "user": { "token": "secret-token" } }]
        }"#,
    )
    .unwrap();
    assert_eq!(ctx.current, "kind-kind");
    assert_eq!(ctx.contexts.len(), 2);
    assert_eq!(ctx.contexts[0].namespace, "app");
    assert!(ctx.contexts[0].current);
    assert_eq!(ctx.contexts[1].namespace, "default");

    let ns = parse_namespace_list(
        "[WARN] connection is using an insecure certificate\n{\"items\":[{\"metadata\":{\"name\":\"default\"}},{\"metadata\":{\"name\":\"kube-system\"}}]}",
    )
    .unwrap();
    assert_eq!(ns, vec!["default", "kube-system"]);

    let now = DateTime::parse_from_rfc3339("2026-10-20T00:10:00Z")
        .unwrap()
        .timestamp_millis();
    let pods = parse_kubectl_pod_list(
        r#"{
          "items": [
            {
              "metadata": { "name": "api", "namespace": "default", "creationTimestamp": "2026-10-20T00:08:30Z" },
              "spec": { "containers": [{"name":"app"},{"name":"sidecar"}], "initContainers": [{"name":"init"}] },
              "status": {
                "phase": "Running",
                "initContainerStatuses": [{"name":"init","restartCount":0,"state":{"terminated":{"reason":"Completed"}}}],
                "containerStatuses": [
                  {"name":"app","ready":false,"restartCount":4,"state":{"waiting":{"reason":"CrashLoopBackOff"}}},
                  {"name":"sidecar","ready":true,"restartCount":1,"state":{"running":{}}}
                ]
              }
            },
            {
              "metadata": { "name": "batch", "namespace": "jobs", "creationTimestamp": "2026-10-18T00:10:00Z" },
              "spec": { "containers": [{"name":"worker"}] },
              "status": {
                "phase": "Succeeded",
                "containerStatuses": [{"name":"worker","ready":false,"restartCount":0,"state":{"terminated":{"reason":"Completed"}}}]
              }
            }
          ]
        }"#,
        now,
    )
    .unwrap();
    assert_eq!(pods.len(), 2);
    assert_eq!(pods[0].status, "CrashLoopBackOff");
    assert_eq!(pods[0].restarts, 5);
    assert_eq!(pods[0].ready, "1/2");
    assert_eq!(pods[0].age, "1m");
    assert_eq!(pods[0].containers, vec!["app", "sidecar", "init"]);
    assert_eq!(pods[0].shell_containers, vec!["sidecar"]);
    assert_eq!(pods[1].status, "Completed");
    assert_eq!(pods[1].age, "2d");
    assert!(pods[1].shell_containers.is_empty());

    assert_eq!(
        build_kubectl_pods_command("kind-kind", Some("default"), PopupShell::Posix).as_deref(),
        Some("kubectl --context 'kind-kind' -n 'default' get pods -o json")
    );
    assert_eq!(
        build_kubectl_delete_pod_command("ctx", "kube-system", "coredns-a", PopupShell::Posix)
            .as_deref(),
        Some("kubectl --context 'ctx' -n 'kube-system' delete pod 'coredns-a' --wait=false")
    );
    assert!(build_kubectl_delete_pod_command("ctx", "default", "bad\nname", PopupShell::Posix).is_none());
    assert_eq!(
        build_kubectl_describe_command("prod-%USERNAME%", "default", "api", PopupShell::Cmd),
        "echo \"Invalid context\""
    );
}

#[tokio::test]
async fn kubectl_run_maps_unreachable_and_keeps_forbidden() {
    let svc = DefaultSystemManagerService::with_custom_exec(Arc::new(|_, cmd, _, _| {
        Box::pin(async move {
            if cmd.contains("get pods") {
                BridgeExecResult::ok(
                    "",
                    "memcache.go:381] \"Couldn't get current server API group list\"\ndial tcp 127.0.0.1:6443: connect: connection refused",
                    1,
                )
            } else {
                BridgeExecResult::ok(
                    "",
                    "Error from server (Forbidden): namespaces is forbidden",
                    1,
                )
            }
        })
    }));
    let pods_res = svc
        .kubectl_run(
            "s1",
            KubectlOp::Pods {
                context: "broken".into(),
                namespace: "default".into(),
            },
        )
        .await;
    assert!(!pods_res.success);
    assert_eq!(pods_res.error_code.as_deref(), Some("clusterUnreachable"));
    assert!(pods_res.error.is_none());

    let ns_res = svc
        .kubectl_run(
            "s1",
            KubectlOp::Namespaces {
                context: "prod".into(),
            },
        )
        .await;
    assert!(!ns_res.success);
    assert!(ns_res.error_code.is_none());
    assert!(ns_res.error.unwrap().contains("Forbidden"));
}

// -----------------------------------------------------------------------
// 5. gpuOps.test.cjs
// -----------------------------------------------------------------------

#[test]
fn gpu_parsers_cover_nvidia_11col_and_ascend_cann24_and_multichip_and_processes() {
    let script = accelerator_collect_script_posix();
    assert!(script.starts_with("exec sh -c \""));
    assert!(script.contains("sed -n '"));
    assert!(script.contains("__NC_NPU_INFO__"));
    assert!(script.contains("npu-smi info -m"));

    let nv = parse_nvidia_devices(
        "0, GPU-aaa, NVIDIA GeForce RTX 4090, 42, 1024, 24576, 61, 120.5, 450.0, 35, 550.54.15\n\
         1, GPU-bbb, NVIDIA A100-SXM4-80GB, [N/A], 0, 81920, 38, 70.0, 400.0, [N/A], 550.54.15\n",
    );
    assert_eq!(nv.len(), 2);
    assert_eq!(nv[0].utilization_percent, Some(42.0));
    assert_eq!(nv[0].power_limit_w, Some(450.0));
    assert_eq!(nv[0].fan_percent, Some(35.0));
    assert_eq!(nv[0].driver_version.as_deref(), Some("550.54.15"));
    assert_eq!(nv[1].utilization_percent, None);
    assert_eq!(nv[1].fan_percent, None);

    let nv_procs = parse_nvidia_processes("GPU-aaa, 1234, python, 2048\n", &nv);
    assert_eq!(nv_procs.len(), 1);
    assert_eq!(nv_procs[0].gpu_index, 0);
    assert_eq!(nv_procs[0].pid, 1234);

    // HBM Usage Rate(%) derived to MB
    let asc_rate = parse_ascend_device_block(
        2,
        "Product Name : Ascend 910B\nAicore Usage Rate(%) : 3\nHBM Usage Rate(%) : 25\nHBM Capacity(MB) : 32768\nTemperature(C) : 40\n",
    );
    assert_eq!(asc_rate.memory_total_mb, Some(32768.0));
    assert_eq!(asc_rate.memory_used_mb, Some(8192.0));

    // Atlas A3 multi-chip aggregation
    let atlas = parse_ascend_info_table(
        "| npu-smi 25.2.0 Version: 25.2.0 |\n\
         | 0 Ascend910 | OK | 162.8 37 0 / 0 |\n\
         | 0 0 | 0000:9C:00.0 | 0 0 / 0 3133 / 65536 |\n\
         | 0 Ascend910 | OK | - 37 0 / 0 |\n\
         | 1 1 | 0000:9E:00.0 | 0 0 / 0 2876 / 65536 |\n\
         | 1 Ascend910 | OK | 167.1 38 0 / 0 |\n\
         | 0 2 | 0000:37:00.0 | 0 0 / 0 3116 / 65536 |\n\
         | 1 Ascend910 | OK | - 38 0 / 0 |\n\
         | 1 3 | 0000:39:00.0 | 0 0 / 0 10568/ 65536 |\n",
    );
    assert_eq!(atlas.len(), 2);
    assert_eq!(atlas[0].memory_used_mb, Some((3133 + 2876) as f64));
    assert_eq!(atlas[0].memory_total_mb, Some((65536 + 65536) as f64));
    assert_eq!(atlas[1].memory_used_mb, Some((3116 + 10568) as f64));
    assert_eq!(atlas[1].power_draw_w, Some(167.1));

    // Snapshot enriches stubs & reads 310P3 processes from info dump
    let snap = parse_accelerator_snapshot(
        "__NC_ACCEL_BEGIN__\n__NC_NPU_BEGIN__\n__NC_NPU_DEVICE__=6\n__NC_NPU_INFO__\n\
         | npu-smi 24.1.rc2 Version: 24.1.rc2 |\n\
         | 6 910B1 | OK | 100.8 33 0 / 0 |\n\
         | 0 | 0000:01:00.0 | 0 0 / 0 3384 / 65536 |\n\
         | 6 0 | 3277562 | mindie_llm_back | 14513 |\n\
         __NC_NPU_PROCS__\n__NC_NPU_END__\n__NC_ACCEL_END__\n",
    );
    assert_eq!(snap.devices.len(), 1);
    assert_eq!(snap.devices[0].name, "910B1");
    assert_eq!(snap.devices[0].memory_used_mb, Some(3384.0));
    assert_eq!(snap.devices[0].driver_version.as_deref(), Some("24.1.rc2"));
    assert_eq!(snap.processes.len(), 1);
    assert_eq!(snap.processes[0].pid, 3277562);
}

// -----------------------------------------------------------------------
// 6. portOps.test.cjs
// -----------------------------------------------------------------------

#[test]
fn port_parsers_cover_ss_multipid_netstat_macos_lsof_merge_and_windows_json() {
    let ss = parse_ss_output(
        "Netid State Recv-Q Send-Q Local Address:Port Peer Address:Port Process\n\
         tcp LISTEN 0 128 0.0.0.0:8080 0.0.0.0:* users:((\"app\",pid=11,fd=3),(\"app\",pid=12,fd=4))\n\
         udp UNCONN 0 0 10.0.0.5:68 10.0.0.1:67 users:((\"dhclient\",pid=7,fd=1))\n\
         udp UNCONN 0 0 0.0.0.0:5353 0.0.0.0:* users:((\"avahi\",pid=8,fd=1))\n",
    );
    assert_eq!(ss.len(), 3);
    assert_eq!(ss.iter().filter(|p| p.port == 8080).count(), 2);
    assert!(ss.iter().all(|p| p.port != 68));

    let ns_macos = parse_netstat_output(
        "tcp46 0 0 *.80 *.* LISTEN\n\
         tcp6 0 0 fe80::1%lo0.22 *.* LISTEN\n\
         udp 0 0 0.0.0.0:5353 0.0.0.0:* 882/avahi-daemon: r\n\
         tcp 0 0 10.0.0.1:22 10.0.0.2:40000 ESTABLISHED 1234/sshd\n",
    );
    assert_eq!(ns_macos.len(), 3);
    assert_eq!(
        ns_macos.iter().find(|p| p.port == 80).unwrap().protocol,
        "tcp6"
    );
    assert_eq!(
        ns_macos.iter().find(|p| p.port == 22).unwrap().address,
        "fe80::1"
    );
    assert_eq!(
        ns_macos.iter().find(|p| p.port == 5353).unwrap().process_name,
        "avahi-daemon: r"
    );

    let merged = parse_listening_ports_rich(
        "__NC_PORTS_BEGIN__\n__NC_NETSTAT__\n\
         tcp46 0 0 *.80 *.* LISTEN\n\
         __NC_LSOF__\n\
         nginx 99 root 7u IPv6 0xabc 0t0 TCP *:80 (LISTEN)\n\
         __NC_PORTS_END__\n",
    );
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].protocol, "tcp6");
    assert_eq!(merged[0].pid, Some(99));

    let win = parse_listening_ports_rich(
        "__NC_PORTS_BEGIN__\n__NC_WIN__\n\
         [{\"LocalAddress\":\"0.0.0.0\",\"LocalPort\":53,\"OwningProcess\":500,\"Protocol\":\"udp\"},{\"LocalAddress\":\"::\",\"LocalPort\":22,\"OwningProcess\":1234,\"Protocol\":\"tcp\"}]\n\
         __NC_PORTS_END__\n",
    );
    assert_eq!(win.len(), 2);
    assert_eq!(win[0].port, 22);
    assert_eq!(win[0].protocol, "tcp6");
    assert_eq!(win[1].port, 53);
    assert_eq!(win[1].protocol, "udp");
}

// -----------------------------------------------------------------------
// 7. serviceOps.test.cjs
// -----------------------------------------------------------------------

#[tokio::test]
async fn service_ops_sanitize_parse_merge_and_sudo_scope_isolation() {
    assert_eq!(
        sanitize_unit_name("nginx.service").as_deref(),
        Some("nginx.service")
    );
    assert_eq!(
        sanitize_unit_name("user@1000.service").as_deref(),
        Some("user@1000.service")
    );
    assert!(sanitize_unit_name("evil;rm -rf /").is_none());
    assert!(sanitize_unit_name("").is_none());

    let units = parse_service_list(
        "__NC_SERVICES_BEGIN__\n__NC_SYSTEM__\n\
         ● broken.service loaded failed failed\n\
         nginx.service loaded active running Nginx\n\
         __NC_USER__\n\
         podman.service loaded active running Podman\n\
         nginx.service loaded active running User nginx\n\
         __NC_SERVICES_END__\n",
    );
    assert_eq!(units.len(), 3);
    assert_eq!(units[0].name, "broken.service");
    assert_eq!(units[0].active_state, "failed");
    assert_eq!(units[0].description, "");
    assert_eq!(
        units.iter().find(|u| u.name == "nginx.service").unwrap().scope,
        ServiceScope::System
    );
    assert_eq!(
        units.iter().find(|u| u.name == "podman.service").unwrap().scope,
        ServiceScope::User
    );

    // User scope NEVER escalates via sudo
    let cmds = Arc::new(RwLock::new(Vec::<String>::new()));
    let cmds_c = cmds.clone();
    let svc = DefaultSystemManagerService::with_custom_exec(Arc::new(move |_, cmd, _, _| {
        cmds_c.write().push(cmd);
        Box::pin(async { BridgeExecResult::ok("", "permission denied", 1) })
    }));
    let user_res = svc
        .service_action_with_scope("s1", "podman.service", SystemdAction::Restart, ServiceScope::User)
        .await;
    assert!(!user_res.success);
    assert_eq!(cmds.read().len(), 1);
}

// -----------------------------------------------------------------------
// 8. tmuxEnv.test.cjs + tmuxShell.ts
// -----------------------------------------------------------------------

#[tokio::test]
async fn tmux_env_parsers_socket_fallback_and_mutating_exec_once() {
    let ver = parse_tmux_version_string("tmux 3.0a");
    assert_eq!(ver.major, 3);
    assert_eq!(ver.minor, 0);
    assert_eq!(ver.patch, "a");

    let fmt = get_list_sessions_format(&ver).unwrap();
    assert!(fmt.contains("session_name"));
    assert!(!fmt.contains("session_group"));

    let wrapped = wrap_login_shell("echo one\necho two");
    assert!(!wrapped.contains("\\n"));
    assert!(wrapped.contains("; echo two"));

    let parsed = parse_detect_script_output(
        "__TMUX_VERSION__=tmux 3.0a\n__TMUX_BIN__=/usr/bin/tmux\n__SOCKET__=/tmp/tmux-0/default\n",
    );
    assert_eq!(parsed.version.major, 3);
    assert_eq!(parsed.binary, "/usr/bin/tmux");
    assert_eq!(parsed.sockets, vec!["/tmp/tmux-0/default"]);

    // Ignore diagnostic lines
    let list = parse_list_output(
        "error connecting to /tmp/tmux-0/default (No such file or directory)\n\
         no server running on /private/tmp/tmux-501/default\n\
         can't find session: missing\n\
         test-session: 1 windows (created Thu Jun 11 00:38:14 2026)\n",
    );
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "test-session");

    assert!(is_no_tmux_server_message(
        "error connecting to /tmp/tmux-0/default (No such file or directory)",
        Some(1)
    ));
    assert!(!is_no_tmux_server_message(
        "error connecting to /tmp/tmux-0/default (No such file or directory)",
        Some(0)
    ));

    // Literal \t panes fallback
    let panes = parse_tmux_panes("0\\tRainYun-0tWTeTRw\\tbash\\t\\t\\t2232702\\t80\\t24");
    assert_eq!(panes.len(), 1);
    assert_eq!(panes[0].title, "RainYun-0tWTeTRw");
    assert_eq!(panes[0].pid, 2232702);
    assert_eq!(panes[0].width, 80);
    assert_eq!(panes[0].height, 24);

    // Attach command parity (`tmuxShell.ts`)
    assert_eq!(
        build_tmux_attach_command("dev", None),
        "printf '\\033[H\\033[2J\\033[3J'; exec tmux attach -t 'dev'"
    );
    assert_eq!(
        build_tmux_attach_command("dev", Some(2)),
        "printf '\\033[H\\033[2J\\033[3J'; exec tmux attach -t 'dev':2"
    );

    // Mutating tmux command executes ONCE on silent success
    let kill_count = Arc::new(AtomicUsize::new(0));
    let kc = kill_count.clone();
    let svc = DefaultSystemManagerService::with_custom_exec(Arc::new(move |_, cmd, _, _| {
        if cmd.contains("kill-session") {
            kc.fetch_add(1, Ordering::SeqCst);
        }
        Box::pin(async { BridgeExecResult::ok("", "", 0) })
    }));
    let res = svc
        .tmux_action_rich(
            "s1",
            RichTmuxAction::KillSession {
                session_name: "demo".into(),
            },
        )
        .await;
    assert!(res.success);
    assert_eq!(kill_count.load(Ordering::SeqCst), 1);

    // list-windows tries alternate socket and falls back to list-windows -a
    let alt_svc = DefaultSystemManagerService::with_custom_exec(Arc::new(|_, cmd, _, _| {
        Box::pin(async move {
            if cmd.contains("__SOCKET__") {
                BridgeExecResult::ok(
                    "__TMUX_VERSION__=tmux 3.0a\n__SOCKET__=/tmp/tmux-0/custom\n",
                    "",
                    0,
                )
            } else if cmd.contains("-S '/tmp/tmux-0/custom'") && cmd.contains("list-windows") {
                BridgeExecResult::ok("0: main* (2 panes) [80x24]", "", 0)
            } else if cmd.contains("list-windows") {
                BridgeExecResult::ok("", "", 0)
            } else {
                BridgeExecResult::ok("tmux 3.0a", "", 0)
            }
        })
    }));
    let win_res = alt_svc.list_tmux_windows("s1", "test-session").await;
    assert!(win_res.success);
    assert_eq!(win_res.windows.len(), 1);
    assert_eq!(win_res.windows[0].panes, 2);
}

#[test]
fn parses_legacy_tmux_docker_ports_systemd_gpu_kubectl() {
    let tmux = parse_tmux_sessions("demo-session\t1\t0\tThu Dec  5 10:00:00 2026\n");
    assert_eq!(tmux.len(), 1);
    assert_eq!(tmux[0].name, "demo-session");
    assert!(!tmux[0].attached);

    let containers = parse_docker_containers(
        "abc123\tweb\tnginx:alpine\trunning\tUp 2 hours\t0.0.0.0:80->80/tcp\t2026-12-05\n",
    );
    assert_eq!(containers[0].name, "web");
    assert_eq!(containers[0].state, "running");

    let ports = parse_listening_ports(
        "tcp LISTEN 0 128 127.0.0.1:8080 0.0.0.0:* users:((\"python3\",pid=42,fd=3))\n",
    );
    assert_eq!(ports.len(), 1);
    assert_eq!(ports[0].port, 8080);
    assert_eq!(ports[0].pid, Some(42));
    assert_eq!(ports[0].process.as_deref(), Some("python3"));

    let units = parse_systemd_units("sshd.service loaded active running OpenSSH Daemon\n");
    assert_eq!(units[0].unit, "sshd.service");
    assert_eq!(units[0].active_state, "active");

    let gpus = parse_gpu_output("0, NVIDIA H100, 42, 12000, 81920, 58, 210.5\n");
    assert_eq!(gpus[0].name, "NVIDIA H100");
    assert_eq!(gpus[0].memory_total_mb, Some(81920));

    let pods = parse_kubectl_pods("default api-7f8d Running 2 node-1 2026-12-05T01:00:00Z\n");
    assert_eq!(pods[0].name, "api-7f8d");
    assert_eq!(pods[0].restarts, 2);
}

#[tokio::test]
async fn transport_ping_is_none_without_a_registered_session() {
    let svc = DefaultSystemManagerService::new();
    assert!(svc.transport_ping("missing", 1000).await.is_none());
}

#[tokio::test]
async fn live_transport_receives_stdin_for_docker_and_systemd_sudo_fallback() {
    use async_trait::async_trait;
    use bytes::Bytes;
    use crate::traits::TerminalTransport;
    use crate::types::{ExecOneShotOptions, ExecOutput, TransportError, TransportEvent};

    struct RecordingTransport {
        id: String,
        rx: async_channel::Receiver<TransportEvent>,
        calls: Arc<parking_lot::Mutex<Vec<(String, Option<Vec<u8>>)>>>,
    }

    #[async_trait]
    impl TerminalTransport for RecordingTransport {
        fn session_id(&self) -> &str {
            &self.id
        }
        fn events(&self) -> async_channel::Receiver<TransportEvent> {
            self.rx.clone()
        }
        async fn write(&self, _data: Bytes) -> Result<(), TransportError> {
            Ok(())
        }
        async fn resize(&self, _cols: u16, _rows: u16) -> Result<(), TransportError> {
            Ok(())
        }
        async fn interrupt(&self) -> Result<(), TransportError> {
            Ok(())
        }
        async fn exec_one_shot(&self, _command: &str) -> Result<ExecOutput, TransportError> {
            panic!("System Manager must call exec_one_shot_with_options, never drop options.stdin");
        }
        async fn exec_one_shot_with_options(
            &self,
            command: &str,
            options: ExecOneShotOptions,
        ) -> Result<ExecOutput, TransportError> {
            assert!(!options.invalidate_on_open_timeout);
            self.calls
                .lock()
                .push((command.to_string(), options.stdin.clone()));
            if command.contains("sudo -S -p ''") {
                assert_eq!(options.stdin.as_deref(), Some(b"s3cr3t!\n".as_slice()));
                if command.contains("docker ps") {
                    return Ok(ExecOutput {
                        stdout: r#"{"ID":"c1","Names":"web","Image":"nginx","State":"running","Status":"Up","Ports":"","CreatedAt":""}"#.into(),
                        stderr: String::new(),
                        exit_code: 0,
                    });
                }
                return Ok(ExecOutput {
                    stdout: String::new(),
                    stderr: String::new(),
                    exit_code: 0,
                });
            }
            if command.contains("docker ps") {
                return Ok(ExecOutput {
                    stdout: String::new(),
                    stderr: if command.contains("sudo -n") {
                        "sudo: a password is required".into()
                    } else {
                        "permission denied while trying to connect to /var/run/docker.sock".into()
                    },
                    exit_code: 1,
                });
            }
            Ok(ExecOutput {
                stdout: String::new(),
                stderr: "Interactive authentication required.".into(),
                exit_code: 1,
            })
        }
        async fn close(&self) -> Result<(), TransportError> {
            Ok(())
        }
    }

    let (_tx, rx) = async_channel::bounded(1);
    let calls = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let transport = Arc::new(RecordingTransport {
        id: "live-sudo".into(),
        rx,
        calls: calls.clone(),
    });
    let svc = DefaultSystemManagerService::new();
    let mut meta = SessionExecMeta::default();
    meta.system_manager_sudo_password = Some("s3cr3t!".into());
    svc.register_session_with_meta(transport, meta);

    let containers = svc
        .list_containers_for_runtime("live-sudo", ContainerRuntime::Docker)
        .await;
    assert!(containers.success, "docker sudo -S should succeed: {:?}", containers.error);
    assert_eq!(containers.data.as_ref().map(Vec::len), Some(1));

    let unit_res = svc
        .service_action_with_scope(
            "live-sudo",
            "nginx.service",
            SystemdAction::Restart,
            ServiceScope::System,
        )
        .await;
    assert!(unit_res.success, "systemctl sudo -S should succeed: {:?}", unit_res.error);

    let recorded = calls.lock();
    assert!(recorded.iter().any(|(cmd, stdin)| {
        cmd.contains("sudo -S -p ''") && cmd.contains("docker") && stdin.as_deref() == Some(b"s3cr3t!\n".as_slice())
    }));
    assert!(recorded.iter().any(|(cmd, stdin)| {
        cmd.contains("sudo -S -p '' systemctl restart") && stdin.as_deref() == Some(b"s3cr3t!\n".as_slice())
    }));
}
