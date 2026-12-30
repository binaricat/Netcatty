//! Live Remote Desktop (VNC / RDP) runtime controller bridging `netcatty_transport::remote_desktop`
//! (`VncSession`, `RdpSession`) to GPUI's GPU `RenderImage` canvas, input events, clipboard sync,
//! interactive TLS certificate prompts, and frame recording.

use std::collections::HashMap;
use std::future::Future;
use std::path::Path;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

use gpui_kit::RenderImage;
use image::{Frame, RgbaImage};
use netcatty_transport::remote_desktop::{DesktopRoute, RdpSession, VncSession};
use netcatty_transport::traits::RemoteDesktopSession;
use netcatty_transport::types::{
    RdpConfig, RemoteDesktopEvent, RgbaFrame, SessionStatus as TransportSessionStatus,
    TransportError, VncConfig,
};
use parking_lot::RwLock;

use crate::model::SessionStatus;

pub(crate) const AI_PRIVACY_LOCK: &str = "AI Privacy Lock is enabled for this desktop.";

/// A decision is bound to a single handshake, never to a host or a tab ID.
#[derive(Debug, Clone)]
pub struct PendingStandardSecurity {
    pub hostname: String,
    pub port: u16,
    respond: async_channel::Sender<bool>,
}

impl PendingStandardSecurity {
    pub fn decide(&self, allow: bool) {
        let _ = self.respond.try_send(allow);
        self.respond.close();
    }
}

/// Pending interactive RDP server certificate approval request.
#[derive(Debug, Clone)]
pub struct PendingCertificatePrompt {
    pub session_id: String,
    pub subject: String,
    pub fingerprint_sha256: String,
    respond: async_channel::Sender<bool>,
}

impl PendingCertificatePrompt {
    pub fn respond(&self, accept: bool) {
        let _ = self.respond.try_send(accept);
    }
}

mod audio;
mod cursor;
pub(crate) use cursor::DesktopCursor;
pub(crate) mod surface;
pub(crate) use surface::DesktopSurface;
mod input;
pub(crate) mod playback;
pub(crate) mod recording_store;
pub(crate) mod recording;
pub use recording::{FrameRecorder,RecordingSummary};
/// Snapshot of a live VNC or RDP session ready for GPUI canvas rendering.
#[derive(Clone)]
pub struct RemoteDesktopSnapshot {
    pub supports_dynamic_resize: bool,
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    pub drives: Option<netcatty_transport::remote_desktop::DriveControl>,
    pub session_id: String,
    pub status: SessionStatus,
    pub width: u32,
    pub height: u32,
    /// Immutable BGRA tiles shared by the canvas, recorder and screenshot readers.
    pub render_image: Option<Arc<DesktopSurface>>,
    pub clipboard_files: Vec<netcatty_transport::types::RemoteClipboardFile>,
    pub(crate) cursor: Option<Arc<DesktopCursor>>,
    pub(crate) rdp_pointer_hidden: bool,
    pub monitors: Vec<netcatty_transport::types::DesktopMonitor>,
    pub last_clipboard: Option<String>,
    pub last_error: Option<String>,
    auth_rejected: bool,
    pub stage: String,
    pub connection_log: Vec<String>,
    pub pending_cert: Option<PendingCertificatePrompt>,
    pub pending_standard: Option<PendingStandardSecurity>,
    pub recording: bool,
    pub stopping_recording: bool,
    pub security_label:Option<&'static str>,
}

fn log_stage(log:&mut Vec<String>,line:&str){
    if log.last().is_some_and(|s|s==line){return;}
    if log.len()>=200{log.remove(0);}
    log.push(line.to_owned());
}

pub use input::DesktopInput;

struct ActiveRemoteDesktop {
    input: input::InputQueue,
    clipboard_files: Vec<netcatty_transport::types::RemoteClipboardFile>,
    cursor: Option<Arc<DesktopCursor>>,
    rdp_pointer_hidden: bool,
    monitors: Vec<netcatty_transport::types::DesktopMonitor>,
    network: Option<(netcatty_transport::types::DesktopNetworkStats, f32)>,
    last_network_sample: std::time::Instant,
    paints: u32,
    pending_upload: Option<netcatty_transport::types::ClipboardUploadProgress>,
    pending_clipboard: Option<String>,
    pending_clipboard_image: Option<bytes::Bytes>,
    connection_log:Vec<String>,
    session: Arc<dyn RemoteDesktopSession>,
    width: u32,
    height: u32,
    background: bool,
    _stop: tokio_util::sync::DropGuard,
    render_image: Option<Arc<DesktopSurface>>,
    status: SessionStatus,
    last_clipboard: Option<String>,
    last_error: Option<String>,
    auth_rejection: Option<String>,
    pending_cert: Option<PendingCertificatePrompt>,
    pending_standard: Option<PendingStandardSecurity>,
    recorder: Option<FrameRecorder>,
    recording_path: Option<std::path::PathBuf>,
    speaker:audio::Speaker,
}

impl ActiveRemoteDesktop {
    fn new(
        session: Arc<dyn RemoteDesktopSession>,
        width: u32,
        height: u32,
        input: input::InputQueue,
        stop: CancellationToken,
    ) -> Self {
        Self {
            input,
            clipboard_files: Vec::new(),
    cursor: None,
    rdp_pointer_hidden: false,
    monitors: Vec::new(),
            network: None,
            last_network_sample: std::time::Instant::now(),
            paints: 0,
            pending_upload: None,
            pending_clipboard: None,
            pending_clipboard_image: None,
            connection_log:Vec::new(),
            session,
            width,
            height,
            background: false,
            _stop: stop.drop_guard(),
            render_image: None,
            status: SessionStatus::Connecting,
            last_clipboard: None,
            last_error: None,
            auth_rejection: None,
            pending_cert: None,
            pending_standard: None,
            recorder: None,
            recording_path: None,
            speaker:Default::default(),
        }
    }

    fn snapshot(&self, session_id: &str) -> RemoteDesktopSnapshot {
        RemoteDesktopSnapshot {
            #[cfg(any(target_os = "linux", target_os = "macos", windows))]
            drives: self.session.drive_control(),
            supports_dynamic_resize: self.session.supports_dynamic_resize(),
            security_label:self.session.security_label(),
            session_id: session_id.to_string(),
            status: self.status,
            width: self.width,
            height: self.height,
            render_image: self.render_image.clone(),
            clipboard_files: self.clipboard_files.clone(),
    cursor: self.cursor.clone(),
    rdp_pointer_hidden: self.rdp_pointer_hidden,
    monitors: self.monitors.clone(),
            last_clipboard: self.last_clipboard.clone(),
            last_error: self.last_error.clone(),
            auth_rejected: false,
            stage: self.connection_log.last().cloned().unwrap_or_default(),
            connection_log:self.connection_log.clone(),
            pending_cert: self.pending_cert.clone(),
            pending_standard: self.pending_standard.clone(),
            recording: self.recorder.is_some() && self.recording_path.as_deref().is_some_and(recording_store::is_writing),
            stopping_recording: self.recorder.is_none() && self.recording_path.as_deref().is_some_and(recording_store::is_writing),
        }
    }
}

/// Manages active VNC & RDP graphical sessions, converting incoming `RgbaFrame`s into
/// GPU-ready tiles and forwarding pointer/keyboard/clipboard events.
#[derive(Clone, Default)]
pub struct LiveRemoteDesktopController {
    attempts: Arc<RwLock<HashMap<String, (CancellationToken, RemoteDesktopSnapshot)>>>,
    sessions: Arc<RwLock<HashMap<String, ActiveRemoteDesktop>>>,
}

impl LiveRemoteDesktopController {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn connect_vnc(
        &self,
        id: String,
        config: VncConfig,
        route: impl Future<Output = Result<DesktopRoute, TransportError>> + Send + 'static,
        (stages,rx):(async_channel::Sender<RemoteDesktopEvent>,async_channel::Receiver<RemoteDesktopEvent>),
        notify: Option<Arc<dyn Fn(&str) + Send + Sync>>,
    ) -> impl Future<Output = Result<RemoteDesktopSnapshot, TransportError>> + Send + 'static {
        let vnc_id = id.clone();
        self.start_connection(id, notify, rx, async move {
            let session =
                Arc::new(VncSession::connect_over(config, Some(stages), route.await?).await?);
            // Reconnect retains the popup selection. Auto already used the saved
            // host settings in the handshake.
            if let Some(live) = crate::chrome::remote_desktop_pane::get_live_settings(&vnc_id) {
                session.set_vnc_read_only(live.view_only).await?;
                let encoding = live.quality.vnc_encoding_params();
                if encoding != netcatty_transport::types::VncEncoding::Host {
                    session.set_vnc_encoding(encoding).await?;
                }
            }
            let (w, h) = session.dimensions();
            Ok((session as Arc<dyn RemoteDesktopSession>, w.max(1), h.max(1)))
        })
    }

    pub fn connect_rdp(
        &self,
        id: String,
        mut config: RdpConfig,
        display: Option<async_channel::Receiver<(u16, u16, u32)>>,
        route: impl Future<Output = Result<DesktopRoute, TransportError>> + Send + 'static,
        (stages,rx):(async_channel::Sender<RemoteDesktopEvent>,async_channel::Receiver<RemoteDesktopEvent>),
        notify: Option<Arc<dyn Fn(&str) + Send + Sync>>,
    ) -> impl Future<Output = Result<RemoteDesktopSnapshot, TransportError>> + Send + 'static {
        self.start_connection(id, notify, rx, async move {
            // Hidden tabs may not lay out until selected. Never block their connection.
            let route = route.await?;
            if let Some(display) = display {
                if let Ok(Ok((width, height, scale))) = tokio::time::timeout(
                    std::time::Duration::from_millis(150), display.recv()
                ).await {
                    config.width = width;
                    config.height = height;
                    config.desktop_scale_factor = scale;
                }
            }
            let (w, h) = (
                u32::from(config.width.max(1)),
                u32::from(config.height.max(1)),
            );
            Ok((
                Arc::new(RdpSession::connect_over(config, stages, route).await?)
                    as Arc<dyn RemoteDesktopSession>,
                w,
                h,
            ))
        })
    }

    fn start_connection(
        &self,
        id: String,
        notify: Option<Arc<dyn Fn(&str) + Send + Sync>>,
        stages: async_channel::Receiver<RemoteDesktopEvent>,
        connect: impl Future<Output = Result<(Arc<dyn RemoteDesktopSession>, u32, u32), TransportError>>
            + Send
            + 'static,
    ) -> impl Future<Output = Result<RemoteDesktopSnapshot, TransportError>> + Send + 'static {
        let ctrl = self.clone();
        let cancel = CancellationToken::new();
        let snapshot = RemoteDesktopSnapshot {
            #[cfg(any(target_os = "linux", target_os = "macos", windows))]
            drives: None,
            supports_dynamic_resize: false,
            security_label:None,
            session_id: id.clone(),
            status: SessionStatus::Connecting,
            width: 0,
            height: 0,
            render_image: None,
            last_clipboard: None,
            last_error: None,
            auth_rejected: false,
            pending_cert: None,
            pending_standard: None,
            recording: false,
            stopping_recording: false,
            clipboard_files: Vec::new(),
    cursor: None,
    rdp_pointer_hidden: false,
    monitors: Vec::new(),
            stage: "Opening connection".into(),
            connection_log:vec!["Opening connection".into()],
        };
        if let Some((old, previous)) = self
            .attempts
            .write()
            .insert(id.clone(), (cancel.clone(), snapshot))
        {
            if let Some(prompt) = previous.pending_standard { prompt.decide(false); }
            old.cancel();
        }
        async move {
            tokio::pin!(connect);
            let mut stage_open = true;
            let result = loop {
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => return Err(TransportError::Cancelled),
                    event=stages.recv(),if stage_open=>{
                        let Ok(event)=event else {stage_open=false;continue;};
                        {
                            let mut attempts=ctrl.attempts.write();
                            if cancel.is_cancelled(){return Err(TransportError::Cancelled);}
                            let Some((_,snapshot))=attempts.get_mut(&id) else{return Err(TransportError::Cancelled);};
                            match event{
                                RemoteDesktopEvent::Stage(stage)=>{log_stage(&mut snapshot.connection_log,&stage);snapshot.stage=stage;snapshot.pending_cert=None;snapshot.pending_standard=None;},
                                RemoteDesktopEvent::StandardSecurityPrompt { hostname, port, respond } => {
                                    snapshot.pending_standard = Some(PendingStandardSecurity { hostname, port, respond });
                                }
                                RemoteDesktopEvent::CertificatePrompt{subject,fingerprint_sha256,respond}=>{
                                    snapshot.stage="Verifying server certificate".into();
                                    log_stage(&mut snapshot.connection_log,&snapshot.stage);
                                    snapshot.pending_cert=Some(PendingCertificatePrompt{session_id:id.clone(),subject,fingerprint_sha256,respond});
                                }
                                _=>{}
                            }
                        }
                        if let Some(cb)=&notify{cb(&id);}
                    }
                    outcome=&mut connect=>break outcome,
                }
            };
            let outcome = {
                let mut attempts = ctrl.attempts.write();
                if cancel.is_cancelled() {
                    return Err(TransportError::Cancelled);
                }
                match result {
                    Ok((session, w, h)) => {
                        let mut log=attempts.remove(&id).map(|(_,s)|s.connection_log).unwrap_or_default();
                        log_stage(&mut log,"Desktop ready");
                        let outcome=ctrl.attach_session_with_log(id.clone(),session,w,h,log,notify.clone());
                        outcome
                    }
                    Err(error) => {
                        if let Some((_, pending)) = attempts.get_mut(&id) {
                            pending.status = SessionStatus::Disconnected;
                            let reason=error.to_string();
                            log_stage(&mut pending.connection_log,&reason);
                            pending.auth_rejected = matches!(&error, TransportError::DesktopAuth(_));
                            pending.last_error = Some(reason);
                            pending.pending_cert = None;
                            pending.pending_standard = None;
                        }
                        Err(error)
                    }
                }
            };
            if let Some(cb) = notify {
                cb(&id);
            }
            outcome
        }
    }

    /// Attach any `RemoteDesktopSession` (live or mock) and start its background frame pump.
    pub fn attach_session(
        &self,
        session_id: String,
        session: Arc<dyn RemoteDesktopSession>,
        initial_width: u32,
        initial_height: u32,
        on_update: Option<Arc<dyn Fn(&str) + Send + Sync>>,
    ) -> Result<RemoteDesktopSnapshot, TransportError> {
        self.attach_session_with_log(session_id,session,initial_width,initial_height,Vec::new(),on_update)
    }
    fn attach_session_with_log(&self,session_id:String,session:Arc<dyn RemoteDesktopSession>,initial_width:u32,initial_height:u32,log:Vec<String>,on_update:Option<Arc<dyn Fn(&str)+Send+Sync>>)->Result<RemoteDesktopSnapshot,TransportError> {
        let events_rx = session.events();
        let (input, mut input_rx) = input::InputQueue::new();
        let destination = session.clone();
        tokio::spawn(async move {
            let mut deferred = None;
            let mut next_motion = tokio::time::Instant::now();
            while let Some(command) = input::next(&mut input_rx, &mut deferred, &mut next_motion).await {
                match command {
                    DesktopInput::VncReadOnly(value) => {
                        let _ = destination.set_vnc_read_only(value).await;
                    }
                    DesktopInput::VncEncoding(encoding) => {
                        let _ = destination.set_vnc_encoding(encoding).await;
                    }
                    DesktopInput::Refresh=>{let _=destination.request_refresh().await;}
                    DesktopInput::Pointer(x, y, buttons) => {
                        let _ = destination.send_pointer(x, y, buttons, 0).await;
                    }
                    DesktopInput::Wheel { x, y, buttons, vertical, units } => {
                        let axis = if vertical { 0 } else if units > 0 { 32 } else { 64 };
                        let _ = destination.send_pointer(x, y, buttons | axis, units).await;
                    }
                    DesktopInput::Key(code, pressed, unicode) => {
                        let _ = destination.send_key(code, pressed, unicode).await;
                    }
                    DesktopInput::LockKeys { caps, num, scroll } => {
                        let _ = destination.synchronize_lock_keys(caps, num, scroll).await;
                    }
                    DesktopInput::Clipboard(text) => {
                        let _ = destination.send_clipboard(text).await;
                    }
                    DesktopInput::ClipboardFiles(paths) => {
                        let _ = destination.stage_clipboard_files(paths).await;
                    }
                    DesktopInput::Layout(layout) => {
                        let _ = destination.request_monitor_layout(layout).await;
                    }
                    DesktopInput::Resize(w, h) => {
                        let _ = destination.request_resize(w, h).await;
                    }
                }
            }
        });
        let stop = CancellationToken::new();
        let mut entry = ActiveRemoteDesktop::new(session.clone(), initial_width, initial_height, input, stop.clone());
        entry.connection_log=log;
        let snap = entry.snapshot(&session_id);
        self.sessions.write().insert(session_id.clone(), entry);

        let sessions_ref = Arc::downgrade(&self.sessions);
        let sid = session_id;
        tokio::spawn(async move {
            use surface::Update;
            let mut presenter = surface::Presenter::default();
            loop {
                let background = || sessions_ref.upgrade().is_some_and(|sessions| {
                    sessions.read().get(&sid).is_some_and(|s| s.background && s.recorder.is_none())
                });
                let update = tokio::select! {
                    biased;
                    _ = stop.cancelled() => break,
                    result = presenter.next(&events_rx, background) => match result {
                        Some(update) => update,
                        None => break,
                    },
                };
                let cursor = match &update {
                    Update::Event(RemoteDesktopEvent::Cursor(shape)) => Some(Arc::new(DesktopCursor::new(shape))),
                    _ => None,
                };
                let Some(sessions_ref) = sessions_ref.upgrade() else { break; };
                {
                    let mut map = sessions_ref.write();
                    let Some(state) = map.get_mut(&sid) else {
                        break;
                    };
                    if !Arc::ptr_eq(&session, &state.session) {
                        break;
                    }
                    match update {
                        Update::Paint(image) => {
                            state.paints = state.paints.saturating_add(1);
                            state.width = image.width;
                            state.height = image.height;
                            if let Some(recorder) = &state.recorder {
                                recorder.update_frame(image.clone());
                            }
                            state.render_image = Some(image);
                        }
                        Update::Event(RemoteDesktopEvent::Stage(stage)) => {
                            state.pending_standard = None;
                            log_stage(&mut state.connection_log,&stage);
                        }
                        Update::Event(RemoteDesktopEvent::StandardSecurityPrompt { hostname, port, respond }) => {
                            state.pending_standard = Some(PendingStandardSecurity { hostname, port, respond });
                        }
                        Update::Event(RemoteDesktopEvent::Audio(samples))=>{
                            if let Some(recorder)=&state.recorder {recorder.push_audio(&samples);}
                            let gain=crate::chrome::remote_desktop_pane::get_live_settings(&sid).map(|s|if s.audio_muted{0.}else{s.audio_volume}).unwrap_or(1.);
                            state.speaker.push(&samples,gain);
                            continue;
                        }
                        Update::Event(RemoteDesktopEvent::Status(st)) => {
                            state.status = map_transport_status(st);
                        }
                        Update::Event(RemoteDesktopEvent::Cursor(_)) => state.cursor = cursor,
                        Update::Event(RemoteDesktopEvent::RdpPointerHidden(hidden)) => state.rdp_pointer_hidden = hidden,
                        Update::Event(RemoteDesktopEvent::NetworkStats(stats)) => {
                            let elapsed = state.last_network_sample.elapsed().as_secs_f32();
                            let fps = if elapsed < 0.05 {0.} else {state.paints as f32 / elapsed};
                            state.network = Some((stats, fps));
                            state.paints = 0;
                            state.last_network_sample = std::time::Instant::now();
                        }
                        Update::Event(RemoteDesktopEvent::MonitorLayout(layout)) => state.monitors = layout,
                        Update::Event(RemoteDesktopEvent::ClipboardUpload(p)) => state.pending_upload = Some(p),
                        Update::Event(RemoteDesktopEvent::ClipboardFiles(files)) => state.clipboard_files = files,
                        Update::Event(RemoteDesktopEvent::ClipboardText(text)) => {
                            state.last_clipboard = Some(text.clone());
                            state.pending_clipboard = Some(text);
                        }
                        Update::Event(RemoteDesktopEvent::ClipboardImage(bytes)) => {
                            if !bytes.is_empty() {
                                state.pending_clipboard_image = Some(bytes);
                            }
                        }
                        Update::Event(RemoteDesktopEvent::CertificatePrompt {
                            subject,
                            fingerprint_sha256,
                            respond,
                        }) => {
                            state.pending_cert = Some(PendingCertificatePrompt {
                                session_id: sid.clone(),
                                subject,
                                fingerprint_sha256,
                                respond,
                            });
                        }
                        Update::Event(RemoteDesktopEvent::Resized { width, height }) => {
                            state.render_image = None;
                            state.rdp_pointer_hidden = false;
                            state.width = width;
                            state.height = height;
                        }
                        Update::Event(RemoteDesktopEvent::AuthRejected(err)) => {
                            log_stage(&mut state.connection_log, &err);
                            state.auth_rejection = Some(err.clone());
                            state.last_error = Some(err);
                            state.status = SessionStatus::Disconnected;
                        }
                        Update::Event(RemoteDesktopEvent::Error(err)) => {
                            log_stage(&mut state.connection_log,&err);
                            state.last_error = Some(err);
                            state.status = SessionStatus::Disconnected;
                        }
                        Update::Event(RemoteDesktopEvent::FrameBegin | RemoteDesktopEvent::Frame(_) | RemoteDesktopEvent::FrameEnd) => unreachable!("handled by desktop presenter"),
                    }
                    if state.status == SessionStatus::Disconnected {
                        if let Some(prompt) = state.pending_standard.take() { prompt.decide(false); }
                    }
                }
                if let Some(ref cb) = on_update {
                    cb(&sid);
                }
            }
        });

        Ok(snap)
    }

    pub(crate) fn take_auth_rejection(&self, session_id: &str) -> Option<String> {
        let mut attempts = self.attempts.write();
        if let Some((_, snapshot)) = attempts.get_mut(session_id) {
            return std::mem::take(&mut snapshot.auth_rejected)
                .then(|| snapshot.last_error.clone()).flatten();
        }
        self.sessions.write().get_mut(session_id)?.auth_rejection.take()
    }

    pub fn snapshot(&self, session_id: &str) -> Option<RemoteDesktopSnapshot> {
        let attempts = self.attempts.read();
        attempts
            .get(session_id)
            .map(|(_, snap)| snap.clone())
            .or_else(|| {
                self.sessions
                    .read()
                    .get(session_id)
                    .map(|s| s.snapshot(session_id))
            })
    }

    pub fn queue_input(&self, id: &str, input: DesktopInput) {
        if let Some(session) = self.sessions.read().get(id).filter(|s| s.pending_standard.is_none()) {
            session.input.send(input);
        }
    }

    pub fn take_network_stats(&self,id:&str) -> Option<(netcatty_transport::types::DesktopNetworkStats, f32)> {
        self.sessions.write().get_mut(id)?.network.take()
    }

    pub fn take_upload_progress(&self, id: &str) -> Option<netcatty_transport::types::ClipboardUploadProgress> {
        self.sessions.write().get_mut(id)?.pending_upload.take()
    }

    pub fn take_remote_clipboard(&self, id: &str) -> Option<String> {
        self.sessions.write().get_mut(id)?.pending_clipboard.take()
    }

    pub fn take_remote_clipboard_image(&self, id: &str) -> Option<bytes::Bytes> {
        self.sessions
            .write()
            .get_mut(id)?
            .pending_clipboard_image
            .take()
    }

    pub fn disconnect_session(
        &self,
        id: &str,
    ) -> impl Future<Output = Result<(), TransportError>> + Send + 'static {
        let mut previous = self.snapshot(id);
        let closing = self.close_session(id);
        if let Some(mut snapshot) = previous.take() {
            snapshot.status = SessionStatus::Disconnected;
            snapshot.pending_cert = None;
            snapshot.pending_standard = None;
            snapshot.recording = false;
            snapshot.stage.clear();
            log_stage(&mut snapshot.connection_log,"Disconnected");
            self.attempts
                .write()
                .insert(id.to_owned(), (CancellationToken::new(), snapshot));
        }
        closing
    }

    pub async fn send_pointer(
        &self,
        session_id: &str,
        x: u16,
        y: u16,
        buttons: u8,
        wheel_delta: i16,
    ) -> Result<(), TransportError> {
        let sess = self.get_session(session_id)?;
        sess.send_pointer(x, y, buttons, wheel_delta).await
    }

    pub async fn send_key(
        &self,
        session_id: &str,
        scancode: u32,
        pressed: bool,
        unicode: Option<char>,
    ) -> Result<(), TransportError> {
        let sess = self.get_session(session_id)?;
        sess.send_key(scancode, pressed, unicode).await
    }

    /// Send Ctrl+Alt+Del (RDP standard attention sequence).
    pub async fn send_ctrl_alt_del(&self, session_id: &str) -> Result<(), TransportError> {
        let sess = self.get_session(session_id)?;
        sess.send_key(0x1D, true, None).await?; // Left Ctrl
        sess.send_key(0x38, true, None).await?; // Left Alt
        sess.send_key(0xe053, true, None).await?; // Delete
        sess.send_key(0xe053, false, None).await?;
        sess.send_key(0x38, false, None).await?;
        sess.send_key(0x1D, false, None).await?;
        Ok(())
    }

    pub async fn send_clipboard(
        &self,
        session_id: &str,
        text: String,
    ) -> Result<(), TransportError> {
        let sess = self.get_session(session_id)?;
        sess.send_clipboard(text).await
    }

    pub async fn stage_clipboard_files(
        &self,
        session_id: &str,
        paths: Vec<String>,
    ) -> Result<(), TransportError> {
        let sess = self.get_session(session_id)?;
        sess.stage_clipboard_files(paths).await
    }

    pub async fn set_paused(&self, session_id: &str, paused: bool) -> Result<(), TransportError> {
        let sess = self.get_session(session_id)?;
        sess.set_paused(paused).await
    }

    pub async fn send_xvp_action(&self, session_id: &str, action: u8) -> Result<(), TransportError> {
        let sess = self.get_session(session_id)?;
        sess.send_xvp_action(action).await
    }

    pub fn sync_background_pause(&self, active_tab_id: &str, handle: &tokio::runtime::Handle) {
        self.sync_visible_desktops(|sid| Some(sid == active_tab_id),handle);
    }

    #[cfg(test)]
    pub(crate) fn desktop_background(&self,id:&str)->Option<bool> {
        self.sessions.read().get(id).map(|s|s.background)
    }

    pub(crate) fn sync_visible_desktops(&self, visible:impl Fn(&str)->Option<bool>, handle:&tokio::runtime::Handle) {
        let targets: Vec<(Arc<dyn RemoteDesktopSession>, bool)> = self
            .sessions
            .write()
            .iter_mut()
            .filter_map(|(sid, active)| {
                let paused = !visible(sid)?;
                if active.background == paused { return None; }
                active.background = paused;
                Some((Arc::clone(&active.session), paused))
            })
            .collect();
        if targets.is_empty() {
            return;
        }
        handle.spawn(async move {
            for (sess, paused) in targets {
                let _ = sess.set_paused(paused).await;
            }
        });
    }

    /// Execute AI Computer Use actions against a live RDP/VNC session (`domain/remoteDesktopActionCodec.ts`).
    ///
    /// - Inspects raw inputs pre-validation for high-risk OS chords (`Ctrl+Alt+Del`, `Win+R`, `Alt+F4`, etc.)
    ///   and rejects unless `allow_high_risk` was freshly approved.
    /// - Validates and normalizes `1..=12` actions, maps permille coordinates into framebuffer pixels,
    ///   resolves key chords to PS/2 Set 1 scancodes (RDP) or X11 keysyms (VNC), and appends a
    ///   secret-redacted audit summary to the session connection log.
    pub async fn execute_ai_actions(
        &self,
        session_id: &str,
        raw_input: &serde_json::Value,
        is_rdp: bool,
        allow_high_risk: bool,
        cancel: &CancellationToken,
    ) -> Result<String, TransportError> {
        self.execute_ai_actions_counted(session_id, raw_input, is_rdp, allow_high_risk, cancel, &mut 0).await
    }

    pub(crate) async fn execute_ai_actions_counted(
        &self,
        session_id: &str,
        raw_input: &serde_json::Value,
        is_rdp: bool,
        allow_high_risk: bool,
        cancel: &CancellationToken,
        completed: &mut usize,
    ) -> Result<String, TransportError> {
        *completed = 0;
        use netcatty_domain::remote_desktop::{
            RemoteDesktopAction, RemoteDesktopDragButton, RemoteDesktopMouseButton,
            find_high_risk_remote_desktop_actions_from_input, format_parsed_key_chord,
            parse_key_chord, permille_to_framebuffer_coord, resolve_chord_to_rdp_scancodes,
            resolve_chord_to_vnc_keysyms, sanitize_remote_desktop_actions_for_audit,
            summarize_remote_desktop_actions, validate_and_normalize_remote_desktop_actions,
        };

        let high_risk = find_high_risk_remote_desktop_actions_from_input(raw_input);
        if !high_risk.is_empty() && !allow_high_risk {
            return Err(TransportError::PermissionDenied(format!(
                "High-risk remote desktop action requires fresh approval: {}",
                high_risk
                    .iter()
                    .map(|m| m.chord.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )));
        }

        let actions = validate_and_normalize_remote_desktop_actions(raw_input)
            .map_err(TransportError::Protocol)?;
        let sanitized_for_audit = sanitize_remote_desktop_actions_for_audit(&actions);
        let summary = summarize_remote_desktop_actions(&sanitized_for_audit, true);

        let (sess, fb_w, fb_h) = {
            let mut guard = self.sessions.write();
            let state = guard.get_mut(session_id).ok_or_else(|| {
                TransportError::Io(format!("remote desktop session '{session_id}' not found"))
            })?;
            log_stage(&mut state.connection_log, &format!("AI actions: {summary}"));
            (Arc::clone(&state.session), state.width.max(1), state.height.max(1))
        };

        let check = || {
            if cancel.is_cancelled() {
                return Err(TransportError::Cancelled);
            }
            if crate::chrome::remote_desktop_pane::is_ai_read_blocked(session_id) {
                return Err(TransportError::PermissionDenied(AI_PRIVACY_LOCK.into()));
            }
            Ok(())
        };
        for action in &actions {
            check()?;
            match action {
                RemoteDesktopAction::Click {
                    x,
                    y,
                    button,
                    click_count,
                    ..
                } => {
                    let px = permille_to_framebuffer_coord(f64::from(*x), f64::from(fb_w)) as u16;
                    let py = permille_to_framebuffer_coord(f64::from(*y), f64::from(fb_h)) as u16;
                    let mask: u8 = match button {
                        RemoteDesktopMouseButton::Left => 1,
                        RemoteDesktopMouseButton::Middle => 2,
                        RemoteDesktopMouseButton::Right => 4,
                    };
                    for _ in 0..(*click_count).max(1) {
                        sess.send_pointer(px, py, mask, 0).await?;
                        sess.send_pointer(px, py, 0, 0).await?;
                    }
                }
                RemoteDesktopAction::Move { x, y } => {
                    let px = permille_to_framebuffer_coord(f64::from(*x), f64::from(fb_w)) as u16;
                    let py = permille_to_framebuffer_coord(f64::from(*y), f64::from(fb_h)) as u16;
                    sess.send_pointer(px, py, 0, 0).await?;
                }
                RemoteDesktopAction::Drag {
                    from_x,
                    from_y,
                    to_x,
                    to_y,
                    button,
                    steps,
                } => {
                    let sx = permille_to_framebuffer_coord(f64::from(*from_x), f64::from(fb_w)) as f32;
                    let sy = permille_to_framebuffer_coord(f64::from(*from_y), f64::from(fb_h)) as f32;
                    let ex = permille_to_framebuffer_coord(f64::from(*to_x), f64::from(fb_w)) as f32;
                    let ey = permille_to_framebuffer_coord(f64::from(*to_y), f64::from(fb_h)) as f32;
                    let mask: u8 = match button {
                        RemoteDesktopDragButton::Left => 1,
                        RemoteDesktopDragButton::Right => 4,
                    };
                    let n = (*steps).max(2);
                    sess.send_pointer(sx.round() as u16, sy.round() as u16, mask, 0).await?;
                    for step in 1..=n {
                        let t = (step as f32) / (n as f32);
                        let cx = (sx + (ex - sx) * t).round() as u16;
                        let cy = (sy + (ey - sy) * t).round() as u16;
                        sess.send_pointer(cx, cy, mask, 0).await?;
                    }
                    sess.send_pointer(ex.round() as u16, ey.round() as u16, 0, 0).await?;
                }
                RemoteDesktopAction::Scroll {
                    x, y, delta_y, ..
                } => {
                    let px = permille_to_framebuffer_coord(f64::from(*x), f64::from(fb_w)) as u16;
                    let py = permille_to_framebuffer_coord(f64::from(*y), f64::from(fb_h)) as u16;
                    let mask: u8 = if *delta_y < 0 { 8 } else { 16 };
                    let wheel = (*delta_y).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
                    sess.send_pointer(px, py, mask, wheel).await?;
                    sess.send_pointer(px, py, 0, 0).await?;
                }
                RemoteDesktopAction::Type { text } => {
                    sess.send_text(text, &check).await?;
                }
                RemoteDesktopAction::Key { key } => {
                    let parsed = parse_key_chord(key)
                        .ok_or_else(|| TransportError::Protocol(format!("Invalid key chord: {key}")))?;
                    let canonical = format_parsed_key_chord(&parsed);
                    let codes: Vec<u32> = if is_rdp {
                        resolve_chord_to_rdp_scancodes(&canonical)
                            .ok_or_else(|| TransportError::Protocol(format!("Unsupported RDP chord: {canonical}")))?
                            .into_iter()
                            .map(u32::from)
                            .collect()
                    } else {
                        resolve_chord_to_vnc_keysyms(&canonical)
                            .ok_or_else(|| TransportError::Protocol(format!("Unsupported VNC chord: {canonical}")))?
                    };
                    // Keep the release alive even if the caller cancels during the hold.
                    let keyboard = Arc::clone(&sess);
                    tokio::spawn(async move {
                        let mut result = Ok(());
                        let mut held = 0;
                        for &code in &codes {
                            result = keyboard.send_key(code, true, None).await;
                            if result.is_err() { break; }
                            held += 1;
                        }
                        if result.is_ok() {
                            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                        }
                        for &code in codes[..held].iter().rev() {
                            result = result.and(keyboard.send_key(code, false, None).await);
                        }
                        result
                    }).await.map_err(|e| TransportError::Io(e.to_string()))??;
                }
                RemoteDesktopAction::Wait { ms } => {
                    tokio::time::sleep(std::time::Duration::from_millis(u64::from(*ms))).await;
                }
            }
            *completed += 1;
        }
        Ok(summary)
    }

    pub async fn request_resize(
        &self,
        session_id: &str,
        width: u32,
        height: u32,
    ) -> Result<(), TransportError> {
        let sess = self.get_session(session_id)?;
        sess.request_resize(width, height).await
    }

    pub fn respond_certificate(&self, session_id: &str, accept: bool) {
        if let Some((_, attempt)) = self.attempts.write().get_mut(session_id) {
            if let Some(prompt) = attempt.pending_cert.take() {
                prompt.respond(accept);
                return;
            }
        }
        if let Some(state) = self.sessions.write().get_mut(session_id) {
            if let Some(prompt) = state.pending_cert.take() {
                prompt.respond(accept);
            }
        }
    }

    pub fn start_recording(
        &self,
        session_id: &str,
        output_path: &Path,
    ) -> Result<(), TransportError> {
        self.start_recording_with_listener(session_id,output_path,10,true,None)
    }

    pub fn start_recording_with_listener(
        &self,
        session_id: &str,
        output_path: &Path,
        fps: u32,
        audio: bool,
        listener: Option<recording::RecordingListener>,
    ) -> Result<(), TransportError> {
        let mut sessions = self.sessions.write();
        let state=sessions.get_mut(session_id)
            .ok_or_else(||TransportError::Io(format!("session '{session_id}' not found")))?;
        if state.recording_path.as_deref().is_some_and(recording_store::is_writing) {
            return Err(TransportError::Io("Already recording or saving this desktop.".into()));
        }
        state.recorder=Some(FrameRecorder::start(output_path,state.width,state.height,
            state.render_image.as_ref().map(|frame| frame.recording_frame().into_raw())
                .unwrap_or_else(|| [0,0,0,255].repeat(state.width as usize * state.height as usize)),fps,audio,listener)?);
        state.recording_path=Some(output_path.into());
        Ok(())
    }

    pub fn request_stop_recording(&self,session_id:&str)->bool {
        self.sessions.write().get_mut(session_id).is_some_and(|state| {
            let busy=state.recording_path.as_deref().is_some_and(recording_store::is_writing);
            // Dropping the capture handle signals the encoder. Its worker owns
            // the published-file guard through the last vault write.
            state.recorder.take();
            busy
        })
    }

    pub fn stop_recording(
        &self,
        session_id: &str,
    ) -> Result<Option<RecordingSummary>, TransportError> {
        let recorder = self.sessions.write().get_mut(session_id)
            .ok_or_else(|| TransportError::Io(format!("session '{session_id}' not found")))?
            .recorder.take();
        recorder.map(FrameRecorder::finish).transpose()
    }

    pub fn close_session(
        &self,
        session_id: &str,
    ) -> impl Future<Output = Result<(), TransportError>> + Send + 'static {
        let mut attempts = self.attempts.write();
        if let Some((cancel, attempt)) = attempts.remove(session_id) {
            if let Some(prompt) = attempt.pending_standard { prompt.decide(false); }
            cancel.cancel();
        }
        let removed = self.sessions.write().remove(session_id);
        if let Some(prompt) = removed.as_ref().and_then(|s| s.pending_standard.as_ref()) {
            prompt.decide(false);
        }
        drop(attempts);
        // Cancel the pump and drop tiles, recorder, clipboard and cursor before
        // waiting for a network peer (or even for the caller to poll the future).
        let closing = removed.map(|state| state.session);
        async move {
            if let Some(session) = closing {
                session.close().await?;
            }
            Ok(())
        }
    }

    pub(crate) fn get_session(
        &self,
        session_id: &str,
    ) -> Result<Arc<dyn RemoteDesktopSession>, TransportError> {
        self.sessions
            .read()
            .get(session_id)
            .map(|s| Arc::clone(&s.session))
            .ok_or_else(|| {
                TransportError::Io(format!("remote desktop session '{session_id}' not found"))
            })
    }
}

/// Convert an RGBA8888 pixel buffer into a GPUI `RenderImage` (swapping R/B into BGRA8888
/// as expected by GPUI's Metal/Vulkan texture upload path).
pub fn rgba_to_gpui_render_image(width: u32, height: u32, rgba: &[u8]) -> Option<RenderImage> {
    let expected = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    if rgba.len() != expected || width == 0 || height == 0 {
        return None;
    }
    let mut bgra = vec![0;expected];
    netcatty_rdp_core::swap_red_blue(rgba,&mut bgra);
    let img = RgbaImage::from_raw(width, height, bgra)?;
    Some(RenderImage::new(vec![Frame::new(img)]))
}

fn map_transport_status(status: TransportSessionStatus) -> SessionStatus {
    match status {
        TransportSessionStatus::Connected => SessionStatus::Connected,
        TransportSessionStatus::Connecting | TransportSessionStatus::Reconnecting => {
            SessionStatus::Connecting
        }
        TransportSessionStatus::Disconnected | TransportSessionStatus::Error => {
            SessionStatus::Disconnected
        }
    }
}

#[cfg(test)]
#[path = "rdp_vnc_runtime_tests.rs"]
mod tests;

#[cfg(all(test, any(target_os = "macos", target_os = "linux", windows)))]
mod drive_tests;
