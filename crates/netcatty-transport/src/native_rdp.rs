use super::*;
use ironrdp_cliprdr::{backend::CliprdrBackend, pdu::*, CliprdrClient};
use ironrdp_connector::{
    ClientConnector, ClientConnectorState, Config, ConnectionOutcome, ConnectionResult,
    Credentials, DesktopSize,
};
use ironrdp_graphics::image_processing::PixelFormat;
use ironrdp_pdu::input::{
    fast_path::{FastPathInputEvent, KeyboardFlags},
    mouse::PointerFlags,
    MousePdu,
};
use ironrdp_pdu::{
    gcc,
    rdp::capability_sets::{MajorPlatformType, RailSupportLevel},
};
use ironrdp_session::{image::DecodedImage, ActiveStageBuilder, ActiveStageOutput};
use ironrdp_tokio::{reqwest::ReqwestNetworkClient, FramedWrite, TokioFramed};
use tokio::io::{AsyncRead, AsyncWrite};
use x509_cert::{der::Decode, Certificate};

#[path = "native_rdp/clipboard.rs"]
mod clipboard;
#[path="native_rdp_audio.rs"]
mod audio;
#[path = "native_rdp/layout.rs"]
mod layout;
#[path = "native_rdp/graphics.rs"]
mod graphics;
#[path = "native_rdp/keyboard.rs"]
mod keyboard;
#[path = "native_rdp/redirection.rs"]
mod redirection;
#[path = "native_rdp/activation.rs"]
mod activation;
#[path = "native_rdp/connection.rs"]
mod connection;
pub(super) use keyboard::send_text;
trait Io: AsyncRead + AsyncWrite + Send + Sync + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Sync + Unpin> Io for T {}
type Framed = TokioFramed<Box<dyn Io>>;
fn session_error(err: impl std::fmt::Display) -> TransportError {
    TransportError::Protocol(err.to_string())
}

fn settings(cfg: &RdpConfig, protocol: u32) -> Config {
    use ironrdp_pdu::rdp::client_info::PerformanceFlags;
    Config {
        desktop_size: DesktopSize {
            width: cfg.width,
            height: cfg.height,
        },
        monitor_layout: None,
        desktop_scale_factor: cfg.desktop_scale_factor.clamp(100, 500),
        desktop_physical_size: None,
        desktop_orientation: None,
        device_scale_factor: None,
        monitor_extended_layout: None,
        relative_mouse_input: false,
        enable_tls: protocol & RDP_PROTO_TLS != 0,
        enable_credssp: protocol & RDP_PROTO_HYBRID_NLA != 0,
        enable_standard_rdp_security: protocol == 0,
        credentials: Credentials::UsernamePassword {
            username: cfg.username.clone(),
            password: cfg.password.clone().unwrap_or_default(),
        },
        domain: cfg.domain.clone(),
        client_build: 2600,
        client_name: "Netcatty".into(),
        keyboard_type: gcc::KeyboardType::IBM_ENHANCED,
        keyboard_subtype: 0,
        keyboard_functional_keys_count: 12,
        keyboard_layout: 0,
        connection_type: gcc::ConnectionType::Lan,
        ime_file_name: String::new(),
        bitmap: cfg.color_depth.map(|depth| ironrdp_connector::BitmapConfig {
            color_depth: depth.into(),
            lossy_compression: false,
            codecs: ironrdp_pdu::rdp::capability_sets::BitmapCodecs(Vec::new()),
        }),
        dig_product_id: String::new(),
        client_dir: "Netcatty".into(),
        alternate_shell: cfg.alternate_shell.clone().unwrap_or_default(),
        work_dir: cfg.shell_working_dir.clone().unwrap_or_default(),
        remote_application_mode: false,
        rail_support_level: RailSupportLevel::empty(),
        platform: MajorPlatformType::UNSPECIFIED,
        hardware_id: None,
        request_data: None,
        autologon: true,
        enable_audio_playback: cfg.audio_enabled,
        enable_audio_capture: false,
        // Match the Electron client: show the window contents while dragging.
        performance_flags: PerformanceFlags::DISABLE_MENUANIMATIONS
            | PerformanceFlags::ENABLE_FONT_SMOOTHING,
        license_cache: None,
        timezone_info: Default::default(),
        compression_type: None,
        enable_server_pointer: true,
        pointer_software_rendering: true,
        multitransport_flags: None,
        support_dyn_vc_gfx_protocol: true,
    }
}

#[cfg(test)]
const FILE_GROUP_DESCRIPTOR_W_ID: u32 = 0xC001;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RemoteClipboardKind {
    Text,
    Png,
    Dib,
}

#[derive(Debug)]
enum ClipCommand {
    Offer,
    Request(ClipboardFormatId),
    Reply(ClipboardFormatId),
    File(FileContentsRequest),
    Remote(Vec<crate::types::RemoteClipboardFile>),
    Response(u32, Option<Vec<u8>>),
}
#[derive(Debug)]
struct TextClipboard {
    actions: mpsc::UnboundedSender<ClipCommand>,
    events: async_channel::Sender<RemoteDesktopEvent>,
    pending_format: Option<RemoteClipboardKind>,
}
impl TextClipboard {
    fn new(
        actions: mpsc::UnboundedSender<ClipCommand>,
        events: async_channel::Sender<RemoteDesktopEvent>,
    ) -> Self {
        Self {
            actions,
            events,
            pending_format: None,
        }
    }
}
ironrdp_core::impl_as_any!(TextClipboard);
impl CliprdrBackend for TextClipboard {
    fn temporary_directory(&self) -> &str {
        ""
    }
    fn client_capabilities(&self) -> ClipboardGeneralCapabilityFlags {
        ClipboardGeneralCapabilityFlags::USE_LONG_FORMAT_NAMES
            | ClipboardGeneralCapabilityFlags::STREAM_FILECLIP_ENABLED
    }
    fn on_ready(&mut self) {}
    fn on_request_format_list(&mut self) {
        let _ = self.actions.send(ClipCommand::Offer);
    }
    fn on_process_negotiated_capabilities(&mut self, _: ClipboardGeneralCapabilityFlags) {}
    fn on_remote_copy(&mut self, formats: &[ClipboardFormat]) {
        if let Some(f) = formats.iter().find(|f| f.name().is_some_and(|n| n.value().eq_ignore_ascii_case("FileGroupDescriptorW"))) {
            self.pending_format = None;
            let _ = self.actions.send(ClipCommand::Request(f.id));
            return;
        }
        if formats
            .iter()
            .any(|f| f.id == ClipboardFormatId::CF_UNICODETEXT)
        {
            self.pending_format = Some(RemoteClipboardKind::Text);
            let _ = self
                .actions
                .send(ClipCommand::Request(ClipboardFormatId::CF_UNICODETEXT));
            return;
        }
        if let Some(png) = formats.iter().find(|f| {
            f.name().is_some_and(|n| {
                let name = n.value().trim();
                name.eq_ignore_ascii_case("PNG") || name.eq_ignore_ascii_case("image/png")
            })
        }) {
            self.pending_format = Some(RemoteClipboardKind::Png);
            let _ = self.actions.send(ClipCommand::Request(png.id));
            return;
        }
        if formats.iter().any(|f| f.id == ClipboardFormatId::CF_DIB) {
            self.pending_format = Some(RemoteClipboardKind::Dib);
            let _ = self
                .actions
                .send(ClipCommand::Request(ClipboardFormatId::CF_DIB));
        } else {
            let _ = self.actions.send(ClipCommand::Remote(Vec::new()));
        }
    }
    fn on_format_data_request(&mut self, r: FormatDataRequest) {
        let _ = self.actions.send(ClipCommand::Reply(r.format));
    }
    fn on_format_data_response(&mut self, r: FormatDataResponse<'_>) {
        let kind = self.pending_format.take();
        if r.is_error() {
            return;
        }
        match kind {
            Some(RemoteClipboardKind::Png) => {
                if !r.data().is_empty() {
                    let _ = self
                        .events
                        .try_send(RemoteDesktopEvent::ClipboardImage(Bytes::copy_from_slice(
                            r.data(),
                        )));
                }
            }
            Some(RemoteClipboardKind::Dib) => {
                if let Some(bmp) = super::cliprdr_files::dib_to_bmp(r.data()) {
                    let _ = self
                        .events
                        .try_send(RemoteDesktopEvent::ClipboardImage(Bytes::from(bmp)));
                }
            }
            None => {}
            Some(RemoteClipboardKind::Text) => {
                if let Ok(text) = r.to_unicode_string() {
                    let _ = self
                        .events
                        .try_send(RemoteDesktopEvent::ClipboardText(text));
                }
            }
        }
    }
    fn on_file_contents_request(&mut self, request: FileContentsRequest) {
        let _ = self.actions.send(ClipCommand::File(request));
    }
    fn on_remote_file_list(&mut self, files: &[FileDescriptor], _: Option<u32>) {
        let _ = self.actions.send(ClipCommand::Remote(clipboard::offers(files)));
    }
    fn on_file_contents_response(&mut self, response: FileContentsResponse<'_>) {
        let bytes = (!response.is_error() && response.data().len() <= super::cliprdr_files::MAX_CLIPRDR_CHUNK_BYTES as usize)
            .then(|| response.data().to_vec());
        let _ = self.actions.send(ClipCommand::Response(response.stream_id(), bytes));
    }
    fn on_lock(&mut self, _: LockDataId) {}
    fn on_unlock(&mut self, _: LockDataId) {}
}

pub(super) async fn connect(
    cfg: RdpConfig,
    events: async_channel::Sender<RemoteDesktopEvent>,
    receiver: async_channel::Receiver<RemoteDesktopEvent>,
    handshake: async_channel::Sender<RemoteDesktopEvent>,
    interactive: bool,
    route: DesktopRoute,
) -> Result<RdpSession, TransportError> {
    // The codec owns non-Send activation sequences. Each RDP connection drives them on its
    // own Tokio event loop; the UI and other protocols communicate through bounded queues.
    let (ready, wait) = tokio::sync::oneshot::channel();
    let cancel = CancellationToken::new();
    let finished = CancellationToken::new();
    let lifetime = cancel.clone().drop_guard();
    let caller_runtime = tokio::runtime::Handle::try_current().ok();
    std::thread::Builder::new()
        .name("netcatty-rdp".into())
        .spawn(move || {
            // Signal only after the LocalSet and runtime have released the stream.
            let _finished = finished.clone().drop_guard();
            let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                Ok(runtime) => runtime,
                Err(error) => {
                    let _ = ready.send(Err(error.into()));
                    return;
                }
            };
            // Local tasks may still own the SSH stream when cancellation wins. Its
            // destructor queues a channel close, which must outlive this worker.
            let _cleanup_context = caller_runtime.as_ref().unwrap_or(runtime.handle()).enter();
            let tasks = tokio::task::LocalSet::new();
            runtime.block_on(tasks.run_until(async move {
                let result = tokio::select! {
                    _ = cancel.cancelled() => return,
                    result = start(cfg, events, receiver, handshake, interactive, cancel.clone(), finished, route) => result,
                };
                let closing = result.as_ref().ok().map(|s| s.closing.clone());
                if ready.send(result).is_ok() {
                    if let Some(closing) = closing {
                        // Bound even a blocked write, event delivery or reactivation.
                        tokio::select! {
                            _ = cancel.cancelled() => (),
                            _ = async {
                                closing.cancelled().await;
                                tokio::time::sleep(Duration::from_secs(1)).await;
                            } => (),
                        }
                    }
                }
            }));
        })?;
    let session = wait.await.map_err(|_| TransportError::Cancelled)??;
    lifetime.disarm();
    Ok(session)
}
async fn start(
    cfg: RdpConfig,
    events: async_channel::Sender<RemoteDesktopEvent>,
    receiver: async_channel::Receiver<RemoteDesktopEvent>,
    handshake: async_channel::Sender<RemoteDesktopEvent>,
    interactive: bool,
    cancellation: CancellationToken,
    finished: CancellationToken,
    route: DesktopRoute,
) -> Result<RdpSession, TransportError> {
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    let profile = cfg.drive_profile.clone();
    let mut connection = connection::Connection::new(cfg,route);
    let active = connection.activate(&events, &handshake, interactive).await?;
    let selected = active.selected;
    let negotiated = Arc::new(Mutex::new((selected, active.pending.label(selected))));
    let live_security = negotiated.clone();
    let (cmd_tx, mut cmds) = mpsc::channel(128);
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    let drives = connection.drives.clone().filter(|_| active.session.static_channels.get_channel_id_by_type::<rdpdr_jail::session::DriveChannel>().is_some());
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    if let (Some(state),Some(profile),Some(peer))=(&drives,profile,connection.drive_peer) {
        // The negotiated channel, certificate decision and logon have completed.
        let mut session=state.lock();
        for (id,name) in session.restore_folders(profile,peer){
            if cmd_tx.try_send(RdpCmd::Drive(id,Some(name))).is_err(){
                session.revoke(id);
            }
        }
    }
    let cliprdr = Arc::new(Mutex::new(CliprdrStateMachine::default()));
    let _ = events.try_send(RemoteDesktopEvent::Status(SessionStatus::Connected));
    let run_events = events.clone();
    let cancel = cancellation.clone();
    let clip = cliprdr.clone();
    let closing = CancellationToken::new();
    let close_request = closing.clone();
    tokio::task::spawn_local(async move {
        let result: Result<(), TransportError> = async {
            let mut active = active;
            loop {
                let redirect = run(
                    active.session,
                    active.framed,
                    active.pending,
                    &mut cmds,
                    active.clip_rx,
                    clip.clone(),
                    &run_events,
                    cancel.clone(),
                    close_request.clone(),
                ).await?;
                let Some(pdu) = redirect else { return Ok(()); };
                connection.redirect(*pdu, active.selected)?;
                let _ = run_events.try_send(RemoteDesktopEvent::Stage("Following RDP server redirection".into()));
                active = tokio::select! {
                    _ = close_request.cancelled() => return Ok(()),
                    next = connection.activate(&run_events, &run_events, interactive) => next?,
                };
                *live_security.lock() = (active.selected, active.pending.label(active.selected));
            }
        }.await;
        if let Err(e) = result {
            let failure = match e {
                TransportError::DesktopAuth(_) => RemoteDesktopEvent::AuthRejected(e.to_string()),
                _ => RemoteDesktopEvent::Error(e.to_string()),
            };
            let _ = run_events.send(failure).await;
        }
        let _ = run_events
            .send(RemoteDesktopEvent::Status(SessionStatus::Disconnected))
            .await;
        cancel.cancel();
    });
    Ok(RdpSession {
        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
        drive_control: drives.filter(|_| selected != 0).map(|state| DriveControl {
            session: Arc::downgrade(&state), commands: cmd_tx.clone(),
        }),
        events_rx: receiver,
        closing,
        cmd_tx,
        negotiated,
        cliprdr,
        cancel: cancellation,
        finished,
    })
}

fn pointer_events(
    x: u16,
    y: u16,
    buttons: u8,
    previous: &mut u8,
    wheel: i16,
) -> Vec<FastPathInputEvent> {
    let mouse = |flags, rotation| {
        FastPathInputEvent::MouseEvent(MousePdu {
            flags,
            number_of_wheel_rotation_units: rotation,
            x_position: x,
            y_position: y,
        })
    };
    let mut events = Vec::new();
    for (bit, flag) in [
        (1, PointerFlags::LEFT_BUTTON),
        (2, PointerFlags::MIDDLE_BUTTON_OR_WHEEL),
        (4, PointerFlags::RIGHT_BUTTON),
    ] {
        if (*previous ^ buttons) & bit != 0 {
            let down = if buttons & bit != 0 {
                PointerFlags::DOWN
            } else {
                PointerFlags::empty()
            };
            events.push(mouse(flag | down, 0));
        }
    }
    *previous = buttons & 7;
    // RDP carries the signed magnitude separately from the wheel axis.
    // Without an explicit magnitude, keep the legacy one-notch buttons.
    if wheel != 0 {
        let axis = if buttons & (32 | 64) != 0 {
            PointerFlags::HORIZONTAL_WHEEL
        } else {
            PointerFlags::VERTICAL_WHEEL
        };
        events.push(mouse(axis, wheel.clamp(-255, 255)));
    } else {
        if buttons & (8 | 16) != 0 {
            events.push(mouse(PointerFlags::VERTICAL_WHEEL, if buttons & 8 != 0 { 120 } else { -120 }));
        }
        if buttons & (32 | 64) != 0 {
            events.push(mouse(PointerFlags::HORIZONTAL_WHEEL, if buttons & 32 != 0 { 120 } else { -120 }));
        }
    }
    if events.is_empty() {
        events.push(mouse(PointerFlags::MOVE, 0));
    }
    events
}

async fn run(
    result: ConnectionResult,
    framed: Framed,
    mut deferred: activation::Pending,
    commands: &mut mpsc::Receiver<RdpCmd>,
    mut clip_commands: mpsc::UnboundedReceiver<ClipCommand>,
    clipboard: Arc<Mutex<CliprdrStateMachine>>,
    events: &async_channel::Sender<RemoteDesktopEvent>,
    cancel: CancellationToken,
    closing: CancellationToken,
) -> Result<Option<Box<ironrdp_pdu::rdp::server_redirection::ServerRedirectionPdu>>, TransportError> {
    let (mut reader, mut writer) = ironrdp_tokio::split_tokio_framed(framed);
    let size = result.desktop_size;
    let mut image = desktop_image(size)?;
    let _ = events
        .send(RemoteDesktopEvent::Resized {
            width: size.width.into(),
            height: size.height.into(),
        })
        .await;
    let activation = result.activation_factory;
    let mut stage = ActiveStageBuilder {
        static_channels: result.static_channels,
        user_channel_id: result.user_channel_id,
        io_channel_id: result.io_channel_id,
        message_channel_id: result.message_channel_id,
        share_id: result.share_id,
        compression_type: result.compression_type,
        enable_server_pointer: result.enable_server_pointer,
        pointer_software_rendering: result.pointer_software_rendering,
    }
    .build();
    let mut buttons = 0;
    let mut pointer_hidden = false;
    let mut clipboard_initialized = false;
    let mut uploads: Option<clipboard::LocalFiles> = None;
    let mut downloads = clipboard::Downloads::default();
    let mut pending_resize = None;
    let mut frame_count = 0;
    loop {
        let mut text_written = None;
        let outputs = tokio::select! {
            _=cancel.cancelled()=>return Ok(None),
            _=closing.cancelled()=>{
                // ShutdownDenied produces a final MCS disconnect before Terminate.
                let finish = async {
                    let mut outputs = stage.graceful_shutdown().map_err(session_error)?;
                    loop {
                        for output in outputs {
                            match output {
                                ActiveStageOutput::ResponseFrame(data) => deferred.write(&mut writer, &data).await?,
                                ActiveStageOutput::Terminate(_) => return Ok::<_, TransportError>(()),
                                _ => (),
                            }
                        }
                        let (action, bytes) = deferred.decode(reader.read_pdu().await?)?;
                        outputs = stage.process(&mut image, action, &bytes, None).map_err(session_error)?;
                    }
                };
                let _ = tokio::time::timeout(Duration::from_millis(500), finish).await;
                let _ = tokio::io::AsyncWriteExt::shutdown(&mut writer.into_inner().0).await;
                return Ok(None);
            }
            pdu=async {if let Some(pdu)=deferred.pop(){Ok(pdu)}else{deferred.decode(reader.read_pdu().await?)}}=>{
                let (action,bytes)=pdu?;
                // Some servers send a second Font Map after activation, when it has already been consumed.
                if matches!(action,ironrdp_pdu::Action::X224) && is_late_font_map(&bytes,result.io_channel_id) {continue;}
                stage.process(&mut image,action,&bytes,None).map_err(session_error)?
            }
            Some(msg)=clip_commands.recv()=>{
                let Some(channel)=stage.get_svc_processor_mut::<CliprdrClient>() else{continue;};
                let msg=match msg{
                    ClipCommand::Offer=>{
                        clipboard_initialized=true;
                        let guard = clipboard.lock();
                        let mut formats = Vec::new();
                        if guard.last_text.is_some() {
                            formats.push(ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT));
                        }
                        drop(guard);
                        channel.initiate_copy(&formats)
                    }
                    ClipCommand::Request(fmt)=>{
                        uploads = None;
                        clipboard.lock().on_remote_clipboard_owner(None);
                        if !downloads.offers.is_empty() {
                            downloads.replace(Vec::new());
                            let _ = events.send(RemoteDesktopEvent::ClipboardFiles(Vec::new())).await;
                        }
                        channel.initiate_paste(fmt)
                    }
                    ClipCommand::Remote(files)=>{
                        uploads = None;
                        clipboard.lock().on_remote_clipboard_owner(None);
                        downloads.replace(files.clone());
                        let _ = events.send(RemoteDesktopEvent::ClipboardFiles(files)).await;
                        continue;
                    }
                    ClipCommand::Response(id, bytes)=>{
                        downloads.finish(id, bytes);
                        continue;
                    }
                    ClipCommand::Reply(fmt)=>{
                        let response = if fmt == ClipboardFormatId::CF_UNICODETEXT {
                            let data = clipboard.lock().last_text.clone();
                            if let Some(text) = data {
                                FormatDataResponse::new_unicode_string(&text)
                            } else {
                                FormatDataResponse::new_error()
                            }
                        } else {
                            FormatDataResponse::new_error()
                        };
                        channel.submit_format_data(response)
                    }
                    ClipCommand::File(request)=>{
                        let response = uploads.as_mut().and_then(|files| files.reply(&request))
                            .unwrap_or_else(|| FileContentsResponse::new_error(request.stream_id));
                        if !response.is_error() {
                            if let Some(progress) = uploads.as_mut().and_then(|files| files.progress(&request, response.data().len())) {
                                let _ = events.send(RemoteDesktopEvent::ClipboardUpload(progress)).await;
                            }
                        }
                        channel.submit_file_contents(response)
                    }
                }.map_err(session_error)?;
                vec![ActiveStageOutput::ResponseFrame(stage.process_svc_processor_messages(msg).map_err(session_error)?)]
            }
            cmd=commands.recv()=>match cmd{
                None=>return Ok(None),
                #[cfg(any(target_os = "linux", target_os = "macos", windows))]
                Some(RdpCmd::Drive(id,name))=>{
                    use rdpdr_jail::session::DriveChannel;
                    let Some(DriveChannel(channel))=stage.get_svc_processor_mut::<DriveChannel>() else {continue;};
                    let result=match name {
                        Some(name)=>channel.add_dynamic_drive(id,name),
                        None=>channel.remove_drive(id),
                    };
                    let Ok(messages)=result else {
                        if let Some(backend)=channel.downcast_backend_mut::<rdpdr_jail::session::Backend>() {backend.0.lock().revoke(id);}
                        continue;
                    };
                    if messages.is_empty(){continue;}
                    let msg=ironrdp_svc::SvcProcessorMessages::<DriveChannel>::new(messages);
                    vec![ActiveStageOutput::ResponseFrame(stage.process_svc_processor_messages(msg).map_err(session_error)?)]
                }
                Some(RdpCmd::Pointer{x,y,buttons:next,wheel})=>stage.process_fastpath_input(&mut image,&pointer_events(x,y,next,&mut buttons,wheel)).map_err(session_error)?,
                Some(RdpCmd::Synchronize(flags))=>stage.process_fastpath_input(&mut image,&[FastPathInputEvent::SyncEvent(flags)]).map_err(session_error)?,
                Some(RdpCmd::Key{scancode,pressed,unicode})=>{
                    let mut flags=if pressed{KeyboardFlags::empty()}else{KeyboardFlags::RELEASE};
                    let keys=if scancode!=0 {
                        if scancode & 0xff00==0xe000{flags|=KeyboardFlags::EXTENDED;}
                        vec![FastPathInputEvent::KeyboardEvent(flags,scancode as u8)]
                    }else if let Some(c)=unicode{
                        c.encode_utf16(&mut [0;2]).iter().map(|unit|FastPathInputEvent::UnicodeKeyboardEvent(flags,*unit)).collect()
                    }else{vec![]};
                    stage.process_fastpath_input(&mut image,&keys).map_err(session_error)?
                }
                Some(RdpCmd::Text{events,written})=>{
                    if written.is_closed() {continue;}
                    text_written = Some(written);
                    stage.process_fastpath_input(&mut image, &events).map_err(session_error)?
                }
                Some(RdpCmd::Layout(monitors))=>{
                    pending_resize=layout::build(&monitors);
                    Vec::new()
                }
                Some(RdpCmd::Clipboard(text))=>{
                    uploads = None;
                    clipboard.lock().on_remote_clipboard_owner(Some(text));
                    if !downloads.offers.is_empty() {
                        downloads.replace(Vec::new());
                        let _ = events.send(RemoteDesktopEvent::ClipboardFiles(Vec::new())).await;
                    }
                    if !clipboard_initialized {continue;}
                    let Some(channel)=stage.get_svc_processor_mut::<CliprdrClient>() else{continue;};
                    let msg=channel.initiate_copy(&[ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT)]).map_err(session_error)?;
                    vec![ActiveStageOutput::ResponseFrame(stage.process_svc_processor_messages(msg).map_err(session_error)?)]
                }
                Some(RdpCmd::StageClipboardFiles(paths, respond))=>{
                    if !clipboard_initialized || respond.is_closed() {continue;}
                    let Some(files) = clipboard::LocalFiles::open(&paths) else {continue;};
                    let Some(channel)=stage.get_svc_processor_mut::<CliprdrClient>() else{continue;};
                    let Ok(msg)=channel.initiate_file_copy(files.descriptors()) else {continue;};
                    let Ok(frame)=stage.process_svc_processor_messages(msg) else {continue;};
                    {
                        let mut guard = clipboard.lock();
                        let next_id = guard.active_offer_id.unwrap_or(0).saturating_add(1);
                        guard.last_text=None;
                        guard.offer_local_files(next_id, paths);
                    }
                    uploads=Some(files);
                    if !downloads.offers.is_empty() {
                        downloads.replace(Vec::new());
                        let _ = events.send(RemoteDesktopEvent::ClipboardFiles(Vec::new())).await;
                    }
                    deferred.write(&mut writer, &frame).await?;
                    let _=respond.send(());
                    continue;
                }
                Some(RdpCmd::ClipboardRange{generation,index,offset,length,respond})=>{
                    let Some(channel)=stage.get_svc_processor_mut::<CliprdrClient>() else{continue;};
                    let Some(request)=downloads.request(generation,index,offset,length,respond) else {continue;};
                    let id=request.stream_id;
                    let Ok(msg)=channel.request_file_contents(request) else { downloads.finish(id,None); continue; };
                    vec![ActiveStageOutput::ResponseFrame(stage.process_svc_processor_messages(msg).map_err(session_error)?)]
                }
            }
        };
        if let Some(layout) = pending_resize.as_ref() {
            if let Some(caps) = stage.display_control_capabilities() {
                if let Ok(fitted) = layout.fit_to_capabilities(&caps) {
                    if let Some(Ok(request)) = stage.encode_monitor_layout(&fitted) {
                        deferred.write(&mut writer, &request).await?;
                        let _ = events.send(RemoteDesktopEvent::MonitorLayout(layout::effective(&fitted))).await;
                    }
                }
                pending_resize = None;
            }
        }
        use ironrdp_pdu::geometry::{InclusiveRectangle, Rectangle};
        let mut changed: Option<InclusiveRectangle> = None;
        for output in outputs {
            match output {
                ActiveStageOutput::ResponseFrame(data) => deferred.write(&mut writer, &data).await?,
                ActiveStageOutput::GraphicsUpdate(rect) => {
                    changed = Some(changed.map_or_else(|| rect.clone(), |old| old.union(&rect)))
                }
                ActiveStageOutput::PointerHidden | ActiveStageOutput::PointerDefault => {
                    let hidden = matches!(output, ActiveStageOutput::PointerHidden);
                    if pointer_hidden != hidden {
                        pointer_hidden = hidden;
                        let _ = events.send(RemoteDesktopEvent::RdpPointerHidden(hidden)).await;
                    }
                }
                ActiveStageOutput::Terminate(_) => return Ok(None),
                ActiveStageOutput::ServerRedirection(pdu) => return Ok(Some(pdu)),
                ActiveStageOutput::DeactivateAll => {
                    use ironrdp_connector::connection_activation::ConnectionActivationState;
                    let mut seq = activation.create();
                    let mut buf = ironrdp_core::WriteBuf::new();
                    loop {
                        use ironrdp_connector::Sequence;
                        buf.clear();
                        let step = if seq.next_pdu_hint().is_some() {
                            let frame = tokio::select! { _=cancel.cancelled()=>return Ok(None), r=reader.read_pdu()=>r? };
                            let frame = deferred.decode(frame)?;
                            let finalizing = matches!(seq.connection_activation_state(), ConnectionActivationState::ConnectionFinalization{..});
                            let Some(packet) = deferred.accept(frame, seq.io_channel_id(), finalizing)? else {continue};
                            seq.step(&packet,reader.last_read_at(),&mut buf)
                        } else {seq.step_no_input(&mut buf)}.map_err(session_error)?;
                        if step.size().is_some() {
                            deferred.write(&mut writer, buf.filled()).await?;
                        }
                        if let ConnectionActivationState::Finalized {
                            desktop_size,
                            share_id,
                            enable_server_pointer,
                            pointer_software_rendering,
                            ..
                        } = seq.connection_activation_state()
                        {
                            changed = None;
                            image = desktop_image(desktop_size)?;
                            pointer_hidden = false;
                            stage.set_fastpath_processor(
                                ironrdp_session::fast_path::ProcessorBuilder {
                                    io_channel_id: seq.io_channel_id(),
                                    user_channel_id: seq.user_channel_id(),
                                    share_id,
                                    enable_server_pointer,
                                    pointer_software_rendering,
                                }
                                .build(),
                            );
                            stage.set_share_id(share_id);
                            stage.set_enable_server_pointer(enable_server_pointer);
                            let _ = events
                                .send(RemoteDesktopEvent::Resized {
                                    width: desktop_size.width.into(),
                                    height: desktop_size.height.into(),
                                })
                                .await;
                            break;
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(written) = text_written {
            let _ = written.send(());
        }
        // Only EGFX EndFrame advances this count. Classic bitmap updates and
        // locally rendered pointer motion still use the adaptive presenter.
        let complete = graphics::frame_completed(&stage, &mut frame_count);
        if let Some(rect) = changed {
            let damage = stage.take_damage_regions();
            if !graphics::publish(&image, rect, damage, complete, events, &cancel).await {
                return Ok(None);
            }
        }
    }
}
fn is_late_font_map(bytes: &[u8], channel: u16) -> bool {
    ironrdp_pdu::mcs::decode_send_data_indication(bytes)
        .ok()
        .filter(|m| m.channel_id == channel)
        .and_then(|m| ironrdp_pdu::rdp::headers::decode_share_data(m).ok())
        .is_some_and(|m| matches!(m.pdu, ironrdp_pdu::rdp::headers::ShareDataPdu::FontMap(_)))
}

fn desktop_image(size: DesktopSize) -> Result<DecodedImage, TransportError> {
    if size.width == 0
        || size.height == 0
        || u64::from(size.width) * u64::from(size.height) > 64 * 1024 * 1024
    {
        return Err(session_error("Invalid RDP desktop size"));
    }
    Ok(DecodedImage::new(
        PixelFormat::RgbA32,
        size.width,
        size.height,
    ))
}

#[cfg(test)]
mod clipboard_tests {
    use super::*;

    #[test]
    fn remote_clipboard_png_and_cf_dib_emit_clipboard_image_events() {
        let (act_tx, mut act_rx) = mpsc::unbounded_channel();
        let (ev_tx, ev_rx) = async_channel::bounded(8);
        let mut clip = TextClipboard::new(act_tx, ev_tx);

        // 1. Remote PNG format
        let png_id = ClipboardFormatId::new(0xC123);
        clip.on_remote_copy(&[
            ClipboardFormat::new(png_id).with_name(ClipboardFormatName::new("PNG"))
        ]);
        match act_rx.try_recv().unwrap() {
            ClipCommand::Request(id) => assert_eq!(id, png_id),
            other => panic!("expected Request, got {other:?}"),
        }
        let png_bytes = b"\x89PNG\r\n\x1a\nfake-png";
        clip.on_format_data_response(FormatDataResponse::new_data(png_bytes.as_slice()));
        match ev_rx.try_recv().unwrap() {
            RemoteDesktopEvent::ClipboardImage(bytes) => assert_eq!(bytes.as_ref(), png_bytes),
            other => panic!("expected ClipboardImage, got {other:?}"),
        }

        // 2. Remote CF_DIB format -> wrapped as BMP
        clip.on_remote_copy(&[ClipboardFormat::new(ClipboardFormatId::CF_DIB)]);
        match act_rx.try_recv().unwrap() {
            ClipCommand::Request(id) => assert_eq!(id, ClipboardFormatId::CF_DIB),
            other => panic!("expected Request(CF_DIB), got {other:?}"),
        }
        let mut dib = vec![0u8; 44];
        dib[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&1i32.to_le_bytes());
        dib[8..12].copy_from_slice(&1i32.to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&24u16.to_le_bytes());
        clip.on_format_data_response(FormatDataResponse::new_data(dib));
        match ev_rx.try_recv().unwrap() {
            RemoteDesktopEvent::ClipboardImage(bytes) => assert_eq!(&bytes[0..2], b"BM"),
            other => panic!("expected ClipboardImage(BMP), got {other:?}"),
        }

        // 3. FileGroupDescriptorW format data request forwarded as ClipCommand::Reply
        clip.on_format_data_request(FormatDataRequest {
            format: ClipboardFormatId::new(FILE_GROUP_DESCRIPTOR_W_ID),
        });
        match act_rx.try_recv().unwrap() {
            ClipCommand::Reply(id) => {
                assert_eq!(id, ClipboardFormatId::new(FILE_GROUP_DESCRIPTOR_W_ID));
            }
            other => panic!("expected Reply(FILE_GROUP_DESCRIPTOR_W_ID), got {other:?}"),
        }
    }
}

#[test]
fn rdp_wheel_preserves_axis_magnitude_and_held_buttons() {
    let mut previous = 1;
    for (buttons, units, axis, expected) in [
        (1, -14, PointerFlags::VERTICAL_WHEEL, -14),
        (33, 15, PointerFlags::HORIZONTAL_WHEEL, 15),
        (65, -120, PointerFlags::HORIZONTAL_WHEEL, -120),
        (1, 50, PointerFlags::VERTICAL_WHEEL, 50),
        (9, 0, PointerFlags::VERTICAL_WHEEL, 120),
    ] {
        let events = pointer_events(3, 7, buttons, &mut previous, units);
        let [FastPathInputEvent::MouseEvent(mouse)] = events.as_slice() else { panic!() };
        assert_eq!(mouse.flags, axis);
        assert_eq!(mouse.number_of_wheel_rotation_units, expected);
        assert_eq!(previous, 1);
    }
}
