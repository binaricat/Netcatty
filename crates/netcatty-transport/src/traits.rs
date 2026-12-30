//! Unified object-safe async service traits for all Netcatty GPUI transport backends.

use std::path::Path;

use async_trait::async_trait;
use bytes::Bytes;
use tokio_util::sync::CancellationToken;

use crate::types::{
    AiModelInfo, AiStreamChunk, AiTurnRequest, CloudProviderKind, CloudSyncObjectInfo,
    DockerAction, DockerContainerInfo, DockerContainerStats, DockerImageInfo, ExecOneShotOptions,
    ExecOutput,
    GpuAcceleratorInfo, KubectlPodInfo, ListeningPortInfo, McpToolSpec, PluginManifestSummary,
    PortForwardRule, PortForwardRuntimeState, ProcessInfo,
    ProviderAccountInfo, RemoteDesktopEvent, SftpEntry, SshConnectConfig, SyncedFile,
    SystemCapabilities, SystemdAction, SystemdUnitInfo, TmuxAction, TmuxSessionInfo,
    TransportError, TransportEvent,
};

/// Login progress for one physical Telnet connection or serial port opening.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginStartup {
    Waiting,
    Ready,
    Cancelled,
}

/// Unified interactive terminal transport covering SSH, Local PTY, Serial, Telnet, Mosh, and ET.
#[async_trait]
pub trait TerminalTransport: Send + Sync {
    fn session_id(&self) -> &str;

    /// Subscribe to output and lifecycle events (bounded channel for backpressure).
    fn events(&self) -> async_channel::Receiver<TransportEvent>;

    /// Suspend terminal text behavior while an explicitly initiated binary transfer owns this channel.
    fn set_file_transfer_active(&self, _active: bool) {}

    /// Process ordinary terminal bytes retained by the file protocol after demultiplexing.
    fn file_transfer_display_output(&self, bytes: Bytes) -> Bytes {
        bytes
    }

    /// Write a transfer command or frame without treating it as manual terminal input.
    async fn write_file_transfer(&self, data: Bytes) -> Result<(), TransportError> {
        self.write_classified(data).await
    }

    /// Update the charset of any text the transport interprets for the current connection.
    fn set_text_encoding(&self, _charset: &str) {}

    /// Write user input to the remote shell/device.
    async fn write(&self, data: Bytes) -> Result<(), TransportError>;
    /// Login and takeover notifications from this credential-bearing connection.
    fn login_startup(&self) -> Option<tokio::sync::watch::Receiver<LoginStartup>> {
        None
    }

    /// Called at input ingress, before an asynchronous write can race a remote prompt.
    fn notify_user_input(&self, _data: &[u8]) {}

    /// Already classified input, terminal-generated replies, and startup automation.
    async fn write_classified(&self, data: Bytes) -> Result<(), TransportError> {
        self.write(data).await
    }

    /// Notify the backend of terminal dimension changes.
    async fn resize(&self, cols: u16, rows: u16) -> Result<(), TransportError>;

    /// Urgent out-of-band Ctrl+C / SIGINT / serial break bypassing queued writes.
    async fn interrupt(&self) -> Result<(), TransportError>;

    /// Run a non-interactive one-shot command on an isolated auxiliary channel.
    async fn exec_one_shot(&self, command: &str) -> Result<ExecOutput, TransportError>;

    /// Run a non-interactive one-shot command with optional stdin, open/run timeouts,
    /// output byte cap, cancellation, and single-channel SSH guard.
    async fn exec_one_shot_with_options(
        &self,
        command: &str,
        options: ExecOneShotOptions,
    ) -> Result<ExecOutput, TransportError> {
        let _ = options;
        self.exec_one_shot(command).await
    }

    /// Round-trip time in milliseconds of an SSH transport ping on the connection that
    /// already serves this session. `None` for transports without an SSH connection, when
    /// the user disabled keepalives, or when the ping times out.
    async fn transport_ping(&self, _timeout: std::time::Duration) -> Option<f64> {
        None
    }

    /// Close the transport cleanly and release all owned resources.
    async fn close(&self) -> Result<(), TransportError>;
}

/// Unified file-system/SFTP interface implemented by both `RusshSftpSession` and `LocalFsSession`.
#[async_trait]
pub trait SftpSession: Send + Sync {
    /// Share the channel and its lifetime, but never the old listing's detector.
    fn with_filename_encoding(&self, _mode: crate::types::SftpFilenameEncoding) -> Option<std::sync::Arc<dyn SftpSession>> { None }
    fn filename_detector(&self) -> Option<&crate::sftp::FilenameEncodingDetector> { None }
    fn pipelined_writer(&self) -> Option<&crate::sftp::RusshSftpSession> { None }
    fn local_writer(&self) -> Option<&crate::sftp::LocalFsSession> { None }
    /// The already authenticated connection used for this filesystem, if any.
    fn ssh_connection(&self) -> Option<std::sync::Arc<crate::ssh::SshClientConnection>> { None }
    async fn home_dir(&self) -> Result<String, TransportError>;
    async fn realpath(&self, path: &str) -> Result<String, TransportError>;
    async fn list(&self, path: &str) -> Result<Vec<SftpEntry>, TransportError>;
    async fn stat(&self, path: &str) -> Result<SftpEntry, TransportError>;
    async fn lstat(&self, path: &str) -> Result<SftpEntry, TransportError>;

    /// Recheck the source at stream admission. Some SCP servers return a
    /// valid file type but no size, which differs from an empty file.
    async fn download_stat(&self, path: &str) -> Result<(SftpEntry, Option<u64>), TransportError> {
        let entry = self.stat(path).await?;
        let size = entry.size;
        Ok((entry, Some(size)))
    }

    /// Preserve the link node and unknown file lengths for folder merge decisions.
    async fn lstat_with_size(&self, path: &str) -> Result<(SftpEntry, Option<u64>), TransportError> {
        let entry = self.lstat(path).await?;
        let size = entry.size;
        Ok((entry, Some(size)))
    }

    async fn read_stream(
        &self,
        path: &str,
        offset: u64,
        chunk_tx: async_channel::Sender<Bytes>,
        cancel: CancellationToken,
    ) -> Result<u64, TransportError>;

    async fn write_stream(
        &self,
        path: &str,
        offset: u64,
        chunk_rx: async_channel::Receiver<Bytes>,
        cancel: CancellationToken,
    ) -> Result<u64, TransportError>;

    /// Stream-write with an optional known total payload size (`expected_size`).
    /// Backends like SCP use `expected_size` to stream chunks directly over `scp -t`
    /// without buffering the entire file in RAM (`SFTP-02`).
    async fn write_stream_sized(
        &self,
        path: &str,
        offset: u64,
        expected_size: Option<u64>,
        chunk_rx: async_channel::Receiver<Bytes>,
        cancel: CancellationToken,
    ) -> Result<u64, TransportError> {
        let _ = expected_size;
        self.write_stream(path, offset, chunk_rx, cancel).await
    }

    async fn create_empty_file(&self, path: &str, overwrite: bool) -> Result<(), TransportError>;
    async fn mkdir(&self, path: &str) -> Result<(), TransportError>;
    async fn delete(&self, path: &str, recursive: bool) -> Result<(), TransportError>;
    async fn rename(&self, from: &str, to: &str) -> Result<(), TransportError>;
    /// Returns false when the server cannot atomically replace a regular file.
    async fn try_atomic_file_replace(&self,_from:&str,_to:&str)->Result<bool,TransportError>{Ok(false)}
    /// Rename without intentionally replacing an existing destination. Backends provide
    /// their exclusive primitive when available; this fallback checks the destination first.
    async fn rename_no_replace(&self, from:&str,to:&str)->Result<(),TransportError> {
        match self.lstat(to).await {
            Err(TransportError::NotFound(_))=>self.rename(from,to).await,
            Err(e)=>Err(e),
            Ok(_)=>Err(TransportError::Io(format!("Another entry already exists at {to}."))),
        }
    }
    /// Publish a private, complete regular file without replacing a competing destination.
    async fn publish_new_file(&self, staged: &str, target: &str) -> Result<Option<String>, TransportError> {
        self.rename_no_replace(staged, target).await?;
        Ok(None)
    }
    /// SFTP v3 only. Local and SCP backends keep their native ownership policy.
    async fn restore_owner(&self, _path: &str, _original: &SftpEntry) -> Result<(), TransportError> {
        Ok(())
    }

    async fn chmod(&self, path: &str, mode: u32) -> Result<(), TransportError>;
    async fn create_archive(
        &self,
        paths: &[String],
        dest_archive: &str,
    ) -> Result<(), TransportError> {
        use crate::scp_protocol::{ArchiveCreateFormat, ArchiveCreateOptions, ArchiveCreateResult};
        let dest = std::path::Path::new(dest_archive);
        let dir = dest.parent().ok_or_else(|| {
            TransportError::Protocol("Archive must have a destination directory".into())
        })?;
        let names = paths
            .iter()
            .map(|p| {
                let path = std::path::Path::new(p);
                let rel = if path.is_absolute() {
                    path.strip_prefix(dir).map_err(|_| {
                        TransportError::Protocol("Source is outside archive directory".into())
                    })?
                } else {
                    path
                };
                Ok(rel.to_string_lossy().into_owned())
            })
            .collect::<Result<Vec<_>, TransportError>>()?;
        let opts = ArchiveCreateOptions {
            directory: dir.to_string_lossy().into_owned(),
            paths: names,
            archive_name: dest
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            format: if dest_archive.to_ascii_lowercase().ends_with(".zip") {
                ArchiveCreateFormat::Zip
            } else {
                ArchiveCreateFormat::TarGz
            },
            overwrite: false,
        };
        match self.create_archive_checked(&opts).await? {
            ArchiveCreateResult::Created => Ok(()),
            ArchiveCreateResult::AlreadyExists => {
                Err(TransportError::Io("Archive already exists".into()))
            }
        }
    }
    async fn create_archive_checked(
        &self,
        options: &crate::scp_protocol::ArchiveCreateOptions,
    ) -> Result<crate::scp_protocol::ArchiveCreateResult, TransportError>;

    async fn extract_archive(
        &self,
        archive_path: &str,
        dest_dir: &str,
    ) -> Result<(), TransportError>;
    async fn close(&self) -> Result<(), TransportError>;
}

/// Manages Local (`-L`), Remote (`-R`), and Dynamic SOCKS5 (`-D`) port-forwarding tunnels.
#[async_trait]
pub trait PortForwardService: Send + Sync {
    async fn start(
        &self,
        rule: &PortForwardRule,
        ssh_config: &SshConnectConfig,
    ) -> Result<PortForwardRuntimeState, TransportError>;
    async fn stop(&self, rule_id: &str) -> Result<(), TransportError>;
    async fn stop_all(&self) -> Result<(), TransportError>;
    async fn snapshot(&self) -> Vec<PortForwardRuntimeState>;
    fn subscribe(&self) -> async_channel::Receiver<PortForwardRuntimeState>;
}

/// Remote / local OS inspection and management probes powering the System Manager side panel.
#[async_trait]
pub trait SystemManagerService: Send + Sync {
    async fn probe_capabilities(&self, session_id: &str) -> Result<SystemCapabilities, TransportError>;
    async fn list_processes(&self, session_id: &str) -> Result<Vec<ProcessInfo>, TransportError>;
    async fn signal_process(
        &self,
        session_id: &str,
        pid: u32,
        signal: i32,
    ) -> Result<(), TransportError>;
    async fn list_tmux(&self, session_id: &str) -> Result<Vec<TmuxSessionInfo>, TransportError>;
    async fn tmux_action(
        &self,
        session_id: &str,
        action: TmuxAction,
    ) -> Result<String, TransportError>;
    async fn list_docker(
        &self,
        session_id: &str,
    ) -> Result<Vec<DockerContainerInfo>, TransportError>;
    async fn list_docker_images(
        &self,
        session_id: &str,
    ) -> Result<Vec<DockerImageInfo>, TransportError>;
    async fn docker_stats(
        &self,
        session_id: &str,
    ) -> Result<Vec<DockerContainerStats>, TransportError>;
    async fn docker_inspect(
        &self,
        session_id: &str,
        container_id: &str,
    ) -> Result<String, TransportError>;
    async fn docker_action(
        &self,
        session_id: &str,
        container_id: &str,
        action: DockerAction,
    ) -> Result<(), TransportError>;
    async fn list_listening_ports(
        &self,
        session_id: &str,
    ) -> Result<Vec<ListeningPortInfo>, TransportError>;
    async fn list_systemd_units(
        &self,
        session_id: &str,
    ) -> Result<Vec<SystemdUnitInfo>, TransportError>;
    async fn systemd_action(
        &self,
        session_id: &str,
        unit: &str,
        action: SystemdAction,
    ) -> Result<(), TransportError>;
    async fn list_gpus(
        &self,
        session_id: &str,
    ) -> Result<Vec<GpuAcceleratorInfo>, TransportError>;
    async fn list_kubectl_pods(
        &self,
        session_id: &str,
        namespace: Option<&str>,
    ) -> Result<Vec<KubectlPodInfo>, TransportError>;
}

/// Interactive graphical remote desktop session (VNC RFB or RDP).
#[async_trait]
pub trait RemoteDesktopSession: Send + Sync {
    /// True only when this connection can issue a client-initiated resize.
    fn supports_dynamic_resize(&self) -> bool { false }
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    fn drive_control(&self) -> Option<crate::remote_desktop::DriveControl> { None }
    /// Security mode established by the handshake.
    fn security_label(&self)->Option<&'static str>{None}
    fn events(&self) -> async_channel::Receiver<RemoteDesktopEvent>;
    async fn send_pointer(
        &self,
        x: u16,
        y: u16,
        buttons: u8,
        wheel_delta: i16,
    ) -> Result<(), TransportError>;
    async fn send_key(
        &self,
        scancode: u32,
        pressed: bool,
        unicode: Option<char>,
    ) -> Result<(), TransportError>;
    /// Synchronize lock state in the same FIFO as physical key events (RDP only).
    async fn synchronize_lock_keys(&self, _caps: bool, _num: bool, _scroll: bool) -> Result<(), TransportError> {
        Ok(())
    }
    /// Type literal text. A character value is never a physical scancode.
    /// The default key path follows the VNC viewer's printable character set.
    async fn send_text(
        &self,
        text: &str,
        check: &(dyn Fn() -> Result<(), TransportError> + Sync),
    ) -> Result<(), TransportError> {
        for ch in text.replace("\r\n", "\n").chars() {
            if ch.is_control() && !matches!(ch, '\r' | '\n' | '\t') {
                continue;
            }
            check()?;
            self.send_key(0, true, Some(ch)).await?;
            self.send_key(0, false, Some(ch)).await?;
        }
        Ok(())
    }
    async fn send_clipboard(&self, text: String) -> Result<(), TransportError>;
    /// Read a bounded range of a current remote offer. A zero length requests its size.
    async fn clipboard_file_range(
        &self, _generation: u64, _index: usize, _offset: u64, _length: u32,
    ) -> Result<Vec<u8>, TransportError> {
        Err(TransportError::Unsupported("Clipboard file download".into()))
    }
    async fn stage_clipboard_files(&self, _paths: Vec<String>) -> Result<(), TransportError> {
        Err(TransportError::Unsupported("Clipboard file staging".into()))
    }
    async fn set_paused(&self, _paused: bool) -> Result<(), TransportError> {
        Ok(())
    }
    async fn send_xvp_action(&self, _action: u8) -> Result<(), TransportError> {
        Err(TransportError::Unsupported("VNC XVP power command".into()))
    }
    async fn set_vnc_read_only(&self, _value:bool)->Result<(),TransportError>{
        Err(TransportError::Unsupported("VNC read-only mode".into()))
    }
    async fn set_vnc_encoding(&self, _encoding: crate::types::VncEncoding) -> Result<(), TransportError> {
        Err(TransportError::Unsupported("VNC encoding selection".into()))
    }
    async fn request_refresh(&self) -> Result<(),TransportError> {Err(TransportError::Unsupported("Full framebuffer refresh".into()))}
    async fn request_monitor_layout(&self, _layout: Vec<crate::types::DesktopMonitor>) -> Result<(), TransportError> {
        Err(TransportError::Io("Monitor layout unavailable".into()))
    }
    async fn request_resize(&self, width: u32, height: u32) -> Result<(), TransportError>;
    async fn close(&self) -> Result<(), TransportError>;
}

/// Cloud storage provider backend for encrypted vault sync payloads.
#[async_trait]
pub trait CloudSyncService: Send + Sync {
    fn provider(&self) -> CloudProviderKind;
    /// Namespaced contribution ID, used instead of the built-in provider short IDs.
    fn plugin_provider_id(&self) -> Option<&str> { None }
    fn webdav_review_id(&self) -> Option<String> { None }
    async fn test_connection(&self) -> Result<ProviderAccountInfo, TransportError>;
    async fn pull(&self) -> Result<Option<SyncedFile>, TransportError>;
    /// Read the bytes held by the provider after a write. Cached adapters must bypass their local copy.
    async fn pull_verified(&self)->Result<Option<SyncedFile>,TransportError>{self.pull().await}

    /// Carry the validator from this exact read, never from a mutable provider cache.
    async fn pull_for_write(&self) -> Result<(Option<SyncedFile>, Option<crate::sync::WebDavCondition>), TransportError> {
        Ok((self.pull_verified().await?, None))
    }

    async fn push_checked(&self, file: &SyncedFile, condition: Option<&crate::sync::WebDavCondition>) -> Result<String, TransportError> {
        if condition.is_some() {
            return Err(TransportError::Protocol("Cloud provider changed. Review again.".into()));
        }
        self.push(file).await
    }

    async fn push(&self, file: &SyncedFile) -> Result<String, TransportError>;
    async fn list(&self) -> Result<Vec<CloudSyncObjectInfo>, TransportError>;
    async fn delete(&self, resource_id: &str) -> Result<(), TransportError>;

    /// Whether this provider supports auxiliary sibling objects alongside the primary vault
    /// file (used for independent Config and content-addressed sharded AI Sessions sync).
    fn supports_multi_object(&self) -> bool {
        false
    }

    /// Fetch raw bytes of an auxiliary sibling object by safe relative key.
    /// Returns `Ok(None)` when the object does not exist (`404`).
    async fn get_object(&self, _relative_key: &str) -> Result<Option<Vec<u8>>, TransportError> {
        Err(TransportError::Unsupported(
            "Multi-object storage is not supported by this provider".into(),
        ))
    }

    /// Write raw bytes of an auxiliary sibling object by safe relative key.
    async fn put_object(&self, _relative_key: &str, _bytes: &[u8]) -> Result<(), TransportError> {
        Err(TransportError::Unsupported(
            "Multi-object storage is not supported by this provider".into(),
        ))
    }

    /// Delete an auxiliary sibling object by safe relative key (`404` is treated as `Ok(())`).
    async fn delete_object(&self, _relative_key: &str) -> Result<(), TransportError> {
        Err(TransportError::Unsupported(
            "Multi-object storage is not supported by this provider".into(),
        ))
    }

    /// List relative keys of auxiliary sibling objects matching `prefix`.
    async fn list_objects(&self, _prefix: &str) -> Result<Vec<String>, TransportError> {
        Err(TransportError::Unsupported(
            "Multi-object storage is not supported by this provider".into(),
        ))
    }
}

/// Streaming LLM + tool-calling + MCP integration service for Catty AI.
#[async_trait]
pub trait AiService: Send + Sync {
    async fn stream_turn(
        &self,
        request: AiTurnRequest,
        cancel: CancellationToken,
    ) -> Result<async_channel::Receiver<AiStreamChunk>, TransportError>;
    async fn list_models(
        &self,
        provider_id: &str,
    ) -> Result<Vec<AiModelInfo>, TransportError>;
    async fn list_mcp_tools(&self) -> Result<Vec<McpToolSpec>, TransportError>;
    async fn invoke_mcp_tool(
        &self,
        server: &str,
        tool: &str,
        args: serde_json::Value,
    ) -> Result<serde_json::Value, TransportError>;
}

/// Host-isolated `.ncpkg` plugin manager and RPC router. Views have their own HostViewSession.
#[async_trait]
pub trait PluginHostService: Send + Sync {
    async fn list_installed(&self) -> Result<Vec<PluginManifestSummary>, TransportError>;
    async fn install_ncpkg(&self, path: &Path) -> Result<PluginManifestSummary, TransportError>;
    async fn set_enabled(&self, plugin_id: &str, enabled: bool) -> Result<(), TransportError>;
    async fn uninstall(&self, plugin_id: &str) -> Result<(), TransportError>;
    async fn invoke_rpc(
        &self,
        plugin_id: &str,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, TransportError>;
}
