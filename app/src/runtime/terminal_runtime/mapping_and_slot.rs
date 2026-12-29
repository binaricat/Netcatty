use super::*;

/// Map `netcatty-transport` status to `netcatty-terminal` status.
pub fn map_session_status(status: TransportSessionStatus) -> TermSessionStatus {
    match status {
        TransportSessionStatus::Connecting => TermSessionStatus::Connecting,
        TransportSessionStatus::Connected => TermSessionStatus::Connected,
        TransportSessionStatus::Reconnecting => TermSessionStatus::Reconnecting,
        TransportSessionStatus::Disconnected => TermSessionStatus::Disconnected,
        TransportSessionStatus::Error => TermSessionStatus::Error,
    }
}

/// Map `netcatty-transport` connection stage into `netcatty-terminal::TerminalConnectionStage`.
pub fn map_connection_stage(stage: ConnectionStage) -> TerminalConnectionStage {
    match stage {
        ConnectionStage::Connecting => TerminalConnectionStage::Connecting,
        ConnectionStage::TcpConnected => TerminalConnectionStage::TcpConnected,
        ConnectionStage::Authenticating => TerminalConnectionStage::Authenticating,
        ConnectionStage::AuthAttempt => TerminalConnectionStage::AuthAttempt,
        ConnectionStage::Authenticated => TerminalConnectionStage::Authenticated,
        ConnectionStage::Connected => TerminalConnectionStage::Connected,
        ConnectionStage::Forwarding => TerminalConnectionStage::Forwarding,
        ConnectionStage::Shell => TerminalConnectionStage::Shell,
        ConnectionStage::Error => TerminalConnectionStage::Error,
    }
}

/// Map `netcatty-transport::ConnectionProgressEvent` into `netcatty-terminal::TerminalConnectionProgress`.
pub fn map_connection_progress(ev: &ConnectionProgressEvent) -> TerminalConnectionProgress {
    TerminalConnectionProgress {
        hop: ev.hop,
        total_hops: ev.total_hops,
        label: ev.label.clone(),
        address: ev.address.clone(),
        stage: map_connection_stage(ev.stage),
        detail: ev.detail.clone(),
        log_line: ev.log_line.clone(),
        progress_percent: ev.progress_percent,
    }
}

pub(super) fn build_direct_progress_event(
    label: &str,
    address: &str,
    stage: ConnectionStage,
    detail: Option<String>,
) -> ConnectionProgressEvent {
    let progress_percent = match stage {
        ConnectionStage::Connected => 100,
        ConnectionStage::Error => 0,
        _ => resolve_hop_connection_progress(1, 1),
    };
    let log_line =
        format_connection_progress_log(1, 1, label, stage, detail.as_deref());
    ConnectionProgressEvent {
        hop: 1,
        total_hops: 1,
        label: label.to_string(),
        address: address.to_string(),
        stage,
        detail,
        log_line,
        progress_percent,
    }
}

pub(super) async fn emit_progress_event(
    ev: ConnectionProgressEvent,
    session_id: &str,
    ui_tx: &async_channel::Sender<TerminalByteEvent>,
    callbacks: &TerminalRuntimeCallbacks,
) {
    let mapped = map_connection_progress(&ev);
    let _ = ui_tx
        .send(TerminalByteEvent::ConnectionProgress(mapped))
        .await;
    if let Some(cb) = &callbacks.on_connection_progress {
        cb(session_id.to_string(), ev);
    }
}

/// Map `netcatty-transport` server telemetry into `netcatty-terminal::ServerStats`.
pub fn map_server_stats(stats: TransportServerStats) -> TermServerStats {
    let readings: Vec<_> = stats.gpus.iter().filter_map(|gpu| gpu.utilization).collect();
    let gpu_percent = (!readings.is_empty()).then(|| {
        let sum: f64 = readings.iter().map(|&n| f64::from(n)).sum();
        (sum / readings.len() as f64).round_ties_even().min(100.) as f32
    });
    let cards = if gpu_percent.is_some() { stats.gpus } else { Vec::new() };
    let sum_mb = |value: fn(&netcatty_transport::types::ServerGpuSample) -> Option<u64>| {
        if cards.is_empty() { return None; }
        cards.iter().try_fold(0u64, |sum, gpu| sum.checked_add(value(gpu)?)).map(|n| n as f32)
    };
    TermServerStats {
        fd_used: stats.fd_used,
        fd_max: stats.fd_max,
        cpu_percent: stats.cpu_percent,
        mem_used_bytes: stats.mem_used_bytes,
        mem_total_bytes: stats.mem_total_bytes,
        cpu_cores: stats.cpu_cores,
        cpu_per_core: stats.cpu_per_core,
        mem_buffers_bytes: stats.mem_buffers_bytes,
        mem_cached_bytes: stats.mem_cached_bytes,
        mem_free_bytes: stats.mem_free_bytes,
        swap_used_bytes: stats.swap_used_bytes,
        swap_total_bytes: stats.swap_total_bytes,
        top_processes: stats.top_processes.into_iter().map(|(mem_percent, command)| {
            netcatty_terminal::backend::ServerTopProcess { mem_percent, command }
        }).collect(),
        disks: stats.disks,
        disk_used_bytes: stats.disk_used_bytes,
        disk_total_bytes: stats.disk_total_bytes,
        latency_ms: stats.latency_ms,
        net_interfaces: stats.net_interfaces.into_iter().map(|(name, rx_bytes_per_sec, tx_bytes_per_sec)| {
            netcatty_terminal::backend::ServerNetInterface { name, rx_bytes_per_sec, tx_bytes_per_sec }
        }).collect(),
        net_rx_bytes_per_sec: stats.net_rx_bytes_per_sec,
        net_tx_bytes_per_sec: stats.net_tx_bytes_per_sec,
        uptime_secs: stats.uptime_secs,
        load_avg: stats.load_avg,
        gpu_percent,
        gpu_mem_used_mb: sum_mb(|g| g.memory_used_mb),
        gpu_mem_total_mb: sum_mb(|g| g.memory_total_mb),
        gpu_name: cards.iter().find(|g| !g.name.is_empty()).map(|g| g.name.clone()),
        gpus: cards.into_iter().map(|g| netcatty_terminal::backend::ServerGpuDeviceStats {
            index: g.index,
            name: (!g.name.is_empty()).then_some(g.name),
            utilization: g.utilization.map(|n| n.min(100) as f32),
            memory_used_mb: g.memory_used_mb.map(|n| n as f32),
            memory_total_mb: g.memory_total_mb.map(|n| n as f32),
        }).collect(),
        ..Default::default()
    }
}

/// Bridge an interactive `netcatty-transport::AuthPrompt` to `netcatty-terminal::TerminalPrompt`,
/// wiring reply channels on `tokio` so modal decisions flow straight back into `russh`.
pub fn bridge_auth_prompt(prompt: AuthPrompt, tokio: &TokioHandle) -> TerminalPrompt {
    bridge_auth_prompt_with_context(prompt, tokio, None, None)
}

pub fn bridge_auth_prompt_with_context(
    prompt: AuthPrompt,
    tokio: &TokioHandle,
    saved_password: Option<String>,
    save_password: Option<async_channel::Sender<String>>,
) -> TerminalPrompt {
    match prompt {
        AuthPrompt::HostKeyVerify {
            hostname,
            port,
            key_type,
            fingerprint_sha256,
            disputed,
            previous_fingerprint,
            respond,
        } => {
            let (ui_tx, ui_rx) = async_channel::bounded::<TermHostKeyDecision>(1);
            tokio.spawn(async move {
                if let Ok(decision) = ui_rx.recv().await {
                    let mapped = match decision {
                        TermHostKeyDecision::AcceptOnce => TransportHostKeyDecision::AcceptOnce,
                        TermHostKeyDecision::AcceptAndSave => {
                            TransportHostKeyDecision::AcceptAndSave
                        }
                        TermHostKeyDecision::Reject => TransportHostKeyDecision::Reject,
                    };
                    let _ = respond.send(mapped).await;
                }
            });
            TerminalPrompt::HostKeyVerify {
                hostname,
                port,
                key_type,
                fingerprint_sha256,
                disputed,
                previous_fingerprint,
                respond: ui_tx,
            }
        }
        AuthPrompt::Password{prompt,respond,hostname,port,username,reason}=>TerminalPrompt::Password{
            title:"SSH Password Required".into(),allow_remember:true,prompt,respond,hostname,port,username,reason,
        },
        AuthPrompt::Passphrase { key_label, respond } => {
            let (ui_tx, ui_rx) = async_channel::bounded::<Option<(String, bool)>>(1);
            tokio.spawn(async move {
                if let Ok(answer) = ui_rx.recv().await {
                    let mapped = answer.map(|(pass, remember)| (pass.into(), remember));
                    let _ = respond.send(mapped).await;
                }
            });
            TerminalPrompt::Passphrase {
                key_label,
                allow_remember: true,
                respond: ui_tx,
            }
        }
        AuthPrompt::KeyboardInteractive {
            name,
            instructions,
            prompts,
            allow_login_password,
            totp_suggestion,
            respond,
        } => TerminalPrompt::KeyboardInteractive {
            name,
            instructions,
            prompts,
            totp_suggestion,
            saved_password: saved_password.filter(|_| allow_login_password),
            save_password: save_password.filter(|_| allow_login_password),
            respond,
        },
        AuthPrompt::FidoTouch { message, cancel, .. } => {
            TerminalPrompt::FidoTouch { message, cancel }
        }
        AuthPrompt::FidoPrompt {
            request_id,
            kind,
            title,
            message,
            key_name,
            notification_only,
            reason,
            allow_password_fallback,
            respond,
            ..
        } => {
            use netcatty_terminal::{
                FidoPromptKind as TermFidoPromptKind, FidoRecoveryReason as TermFidoRecoveryReason,
            };
            use netcatty_transport::types::{
                FidoPromptKind as TransportFidoPromptKind,
                FidoRecoveryReason as TransportFidoRecoveryReason,
            };
            TerminalPrompt::FidoPrompt {
                request_id,
                kind: match kind {
                    TransportFidoPromptKind::Pin => TermFidoPromptKind::Pin,
                    TransportFidoPromptKind::Touch => TermFidoPromptKind::Touch,
                    TransportFidoPromptKind::Confirm => TermFidoPromptKind::Confirm,
                    TransportFidoPromptKind::Recovery => TermFidoPromptKind::Recovery,
                },
                title,
                message,
                key_name,
                notification_only,
                reason: match reason {
                    TransportFidoRecoveryReason::DeviceUnavailable => {
                        TermFidoRecoveryReason::DeviceUnavailable
                    }
                    TransportFidoRecoveryReason::Timeout => TermFidoRecoveryReason::Timeout,
                    TransportFidoRecoveryReason::PinFailed => TermFidoRecoveryReason::PinFailed,
                    TransportFidoRecoveryReason::Failed => TermFidoRecoveryReason::Failed,
                },
                allow_password_fallback,
                respond,
            }
        }
    }
}

pub(super) struct RuntimeSlotHandle {
    #[cfg(target_os = "macos")]
    pub(super) task_done: CancellationToken,
    pub(super) boot_epoch: Mutex<Option<u64>>,
    pub(super) superseded_by: Mutex<Option<u64>>,
    pub(super) disposed: DisplacedGuard,
    pub(super) cancel: CancellationToken,
    pub(super) adapter: Arc<LiveTerminalAdapter>,
    pub(super) ui_events: async_channel::Sender<TerminalByteEvent>,
    pub(super) script_output: Arc<ScriptOutputBuffer>,
}

impl RuntimeSlotHandle {
    pub(super) fn new(
        boot_epoch: u64,
        cancel: CancellationToken,
        adapter: Arc<LiveTerminalAdapter>,
        ui_events: async_channel::Sender<TerminalByteEvent>,
        script_output: Arc<ScriptOutputBuffer>,
    ) -> Arc<Self> {
        Arc::new(Self {
            #[cfg(target_os = "macos")]
            task_done: CancellationToken::new(),
            boot_epoch: Mutex::new(Some(boot_epoch)),
            superseded_by: Mutex::new(None),
            disposed: DisplacedGuard::default(),
            cancel,
            adapter,
            ui_events,
            script_output,
        })
    }

    pub(super) fn dispose(&self) {
        if self.disposed.mark_once() {
            self.ui_events.close();
            self.cancel.cancel();
            self.script_output.mark_closed();
            self.adapter.close();
        }
    }
}

impl BootEpochSession for RuntimeSlotHandle {
    fn boot_epoch(&self) -> Option<u64> {
        *self.boot_epoch.lock()
    }

    fn set_boot_epoch(&self, epoch: u64) {
        *self.boot_epoch.lock() = Some(epoch);
    }

    fn mark_superseded(&self, by_epoch: u64) {
        *self.superseded_by.lock() = Some(by_epoch);
    }

    fn dispose_displaced(&self, _session_id: &str) {
        self.dispose();
    }
}


#[cfg(test)]
#[test]
fn terminal_gpu_stats_map_nvidia_samples_without_fabricating_partial_totals() {
    let map = |raw| map_server_stats(netcatty_transport::ssh::parse_server_stats(raw, None));
    let stats = map("GPU 0, A100, PCIe, 80, 2048, 8192\nGPU 2, B, N/A, N/A, 4096\nGPU 3, C, 20, 1024, 4096");
    assert_eq!(stats.gpu_percent, Some(50.));
    assert_eq!(stats.gpu_mem_total_mb, Some(16384.));
    assert_eq!(stats.gpu_mem_used_mb, None);
    assert_eq!(stats.gpu_name.as_deref(), Some("A100, PCIe"));
    assert_eq!(stats.gpus[1].index, 2);
    assert_eq!(stats.gpus[1].utilization, None);
    let stats = map("GPU 0, A, 0, 0, 2048\nGPU 1, B, 100, 8192, 8192");
    assert_eq!(stats.gpu_mem_used_mb, Some(8192.));
    assert_eq!(stats.gpu_mem_total_mb, Some(10240.));
    for raw in ["", "GPU invalid", "GPU 0, A, N/A, 20, 1024"] {
        assert!(map(raw).gpu_percent.is_none());
        assert!(map(raw).gpus.is_empty());
    }
}
