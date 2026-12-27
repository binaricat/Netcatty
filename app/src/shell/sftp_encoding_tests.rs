use super::ui_test_support::{click, window};
use super::*;
use crate::chrome::sftp::{SftpConnectionStatus, SftpEncoding};
use crate::runtime::sftp_runtime::map_ui_encoding;
use gpui_kit::test::TestWindowExt;
use netcatty_transport::scp_protocol::{ArchiveCreateOptions, ArchiveCreateResult};
use netcatty_transport::sftp::FilenameEncodingDetector;
use netcatty_transport::traits::SftpSession;
use netcatty_transport::types::{SftpEntry, SftpEntryKind, SftpFilenameEncoding, TransportError};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use tokio_util::sync::CancellationToken;

#[derive(Default)]
struct Wire {
    lists: AtomicUsize,
    arrived: tokio::sync::Notify,
    resume: tokio::sync::Notify,
    renamed: parking_lot::Mutex<Vec<Vec<u8>>>,
}

struct Files {
    wire: Arc<Wire>,
    codec: FilenameEncodingDetector,
}

#[async_trait::async_trait]
impl SftpSession for Files {
    fn filename_detector(&self) -> Option<&FilenameEncodingDetector> { Some(&self.codec) }
    fn with_filename_encoding(&self, mode: SftpFilenameEncoding) -> Option<Arc<dyn SftpSession>> {
        Some(Arc::new(Self { wire: self.wire.clone(), codec: FilenameEncodingDetector::new(mode) }))
    }
    async fn list(&self, path: &str) -> Result<Vec<SftpEntry>, TransportError> {
        assert_eq!(self.codec.encode_path(path).as_bytes(), b"/\xc3\xa9");
        let n = self.wire.lists.fetch_add(1, SeqCst);
        if n == 1 {
            self.wire.arrived.notify_one();
            self.wire.resume.notified().await;
        }
        let raw: &[u8] = if n == 1 { b"stale" } else { b"\xc3\xa9" };
        let name = self.codec.checked_name(raw, self.codec.resolve_for_listing(&[raw]))?;
        Ok(vec![SftpEntry { name, kind: SftpEntryKind::File, size: 1, modified_ms: 0,
            mode: 0o644, permissions: "rw-r--r--".into(), owner: None, group: None,
            link_target: None, hidden: false }])
    }
    async fn rename(&self, from: &str, to: &str) -> Result<(), TransportError> {
        let mut ops = self.wire.renamed.lock();
        ops.push(self.codec.encode_path(from).into_bytes());
        ops.push(self.codec.encode_path(to).into_bytes());
        Ok(())
    }
    async fn close(&self) -> Result<(), TransportError> { Ok(()) }
    async fn home_dir(&self) -> Result<String, TransportError> { unreachable!() }
    async fn realpath(&self, _: &str) -> Result<String, TransportError> { unreachable!() }
    async fn stat(&self, path: &str) -> Result<SftpEntry, TransportError> {
        assert_eq!(path, "/é/é");
        Ok(SftpEntry { name: "é".into(), kind: SftpEntryKind::File, size: 6, modified_ms: 0,
            mode: 0o644, permissions: "rw-r--r--".into(), owner: None, group: None,
            link_target: None, hidden: false })
    }
    async fn lstat(&self, _: &str) -> Result<SftpEntry, TransportError> { unreachable!() }
    async fn read_stream(&self, path: &str, offset: u64, tx: async_channel::Sender<bytes::Bytes>, _: CancellationToken) -> Result<u64, TransportError> {
        assert_eq!((path, offset), ("/é/é", 0));
        tx.send(bytes::Bytes::from_static(b"caf\xe9\r\n")).await.unwrap();
        Ok(6)
    }
    async fn write_stream(&self, _: &str, _: u64, _: async_channel::Receiver<bytes::Bytes>, _: CancellationToken) -> Result<u64, TransportError> { unreachable!() }
    async fn create_empty_file(&self, _: &str, _: bool) -> Result<(), TransportError> { unreachable!() }
    async fn mkdir(&self, _: &str) -> Result<(), TransportError> { unreachable!() }
    async fn delete(&self, _: &str, _: bool) -> Result<(), TransportError> { unreachable!() }
    async fn chmod(&self, _: &str, _: u32) -> Result<(), TransportError> { unreachable!() }
    async fn create_archive_checked(&self, _: &ArchiveCreateOptions) -> Result<ArchiveCreateResult, TransportError> { unreachable!() }
    async fn extract_archive(&self, _: &str, _: &str) -> Result<(), TransportError> { unreachable!() }
}

#[::core::prelude::v1::test]
fn filename_encoding_old_host_and_forced_utf8_are_distinct() {
    use netcatty_domain::models::Host;
    for (saved, expected, expected_wire) in [
        (None, SftpFilenameEncoding::Auto, None),
        (Some("auto"), SftpFilenameEncoding::Auto, Some("auto")),
        (Some("utf-8"), SftpFilenameEncoding::Utf8, Some("utf-8")),
        (Some("UTF8"), SftpFilenameEncoding::Utf8, Some("utf-8")),
        (Some("gb18030"), SftpFilenameEncoding::Gb18030, Some("gb18030")),
        (Some("shift_jis"), SftpFilenameEncoding::Named(encoding_rs::SHIFT_JIS), Some("shift_jis")),
        (Some("big5"), SftpFilenameEncoding::Named(encoding_rs::BIG5), Some("big5")),
        (Some("euc-jp"), SftpFilenameEncoding::Named(encoding_rs::EUC_JP), Some("euc-jp")),
        (Some("euc-kr"), SftpFilenameEncoding::Named(encoding_rs::EUC_KR), Some("euc-kr")),
        (Some("windows-1252"), SftpFilenameEncoding::Named(encoding_rs::WINDOWS_1252), Some("windows-1252")),
    ] {
        let mut old = serde_json::to_value(Host::default()).unwrap();
        assert!(old.get("sftpEncoding").is_none());
        if let Some(value) = saved { old["sftpEncoding"] = value.into(); }
        let host: Host = serde_json::from_value(old).unwrap();
        let mode = SftpEncoding::from_host(host.sftp_encoding);
        assert_eq!(map_ui_encoding(mode), expected);
        let round_tripped = serde_json::to_value(&host).unwrap();
        assert_eq!(round_tripped.get("sftpEncoding").and_then(|v| v.as_str()), expected_wire);
    }
}

#[::core::prelude::v1::test]
fn filename_encoding_menu_relists_original_bytes_and_discards_late_results() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    let side = SftpPaneSide::Right;
    let key = "host:alpha";
    let wire = Arc::new(Wire::default());
    let (ctrl, rt) = ui.update(|w, cx| {
        let pair = shell.update(cx, |s, cx| {
            s.set_active_tab_id(SFTP_TAB_ID.into());
            s.sftp_state.apply(SftpAction::OpenLocalTab(side));
            let tab = s.sftp_state.right.active_tab_mut().unwrap();
            tab.is_local = false;
            tab.fs_key = key.into();
            tab.host_id = Some("alpha".into());
            tab.connection_status = SftpConnectionStatus::Connected;
            tab.current_path = "/é".into();
            tab.home_path = "/".into();
            tab.history = vec!["/".into(), "/é".into()];
            tab.history_index = 1;
            for (k, data) in [(key, wire.clone()), ("host:beta", Arc::new(Wire::default()))] {
                s.sftp_controller.register_session(k, k, Arc::new(Files {
                    wire: data, codec: FilenameEncodingDetector::new(SftpFilenameEncoding::Auto),
                }));
            }
            s.handle_sftp_action(SftpAction::RefreshPane(side), cx);
            (s.sftp_controller.clone(), TokioRuntime::handle(cx))
        });
        w.render_frame(cx);
        pair
    });
    let check = |ui: &mut VisualTestContext, name: &str, mode| {
        let dir = format!("/{name}");
        let start = std::time::Instant::now();
        loop {
            ui.run_until_parked();
            ui.update(|w,cx| w.render_frame(cx));
            if ui.read(|cx| !shell.read(cx).sftp_state.right.active_tab().unwrap().loading) { break; }
            assert!(start.elapsed().as_secs() < 5);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            let tab = state.right.active_tab().unwrap();
            assert_eq!(tab.encoding, mode, "{:?}", state.status_banner);
            assert_eq!(tab.current_path, dir);
            assert_eq!(tab.history, ["/", &dir]);
            assert_eq!(tab.history_index, 1);
            assert!(tab.selected_names.is_empty());
            assert_eq!(state.raw_entries(key, &dir)[0].name, name);
            assert_eq!(ctrl.cached_entries(key, &dir)[0].name, name);
        });
    };
    check(&mut ui, "é", SftpEncoding::Auto);
    ui.read(|cx| assert_eq!(shell.read(cx).sftp_state.right.active_tab().unwrap().text_encoding, "UTF-8"));
    click(&mut ui, "sftp-more-right");
    assert!(ui.debug_bounds("sftp-text-encoding-right").is_some());
    click(&mut ui, "sftp-more-right");
    assert!(ui.debug_bounds("sftp-text-encoding-right").is_none(), "sftp-more-right should close on second click");
    click(&mut ui, "sftp-more-right");
    click(&mut ui, "sftp-text-encoding-right");
    assert!(ui.debug_bounds("sftp-enc-opt-right-Auto").is_none());
    click(&mut ui, "sftp-text-enc-opt-right-ISO-8859-1");
    assert_eq!(wire.lists.load(SeqCst), 1);
    check(&mut ui, "é", SftpEncoding::Auto);
    let queued = ctrl.cached_entries(key, "/é");
    assert!(ctrl.listing_is_current(key, "/é", &queued));
    let old = ctrl.clone();
    let delayed = rt.spawn(async move { old.list_dir(key, "/é").await });
    rt.block_on(async { tokio::time::timeout(std::time::Duration::from_secs(3), wire.arrived.notified()).await.unwrap() });
    ui.update(|_,cx| shell.update(cx, |s,_| { s.sftp_state.right.active_tab_mut().unwrap().selected_names.insert("é".into()); }));
    for (selector, name, mode) in [("sftp-enc-opt-right-GB18030", "茅", SftpEncoding::Gb18030),
        ("sftp-enc-opt-right-Auto", "茅", SftpEncoding::Auto), ("sftp-enc-opt-right-UTF-8", "é", SftpEncoding::Utf8)] {
        click(&mut ui, "sftp-more-right");
        click(&mut ui, "sftp-encoding-right");
        click(&mut ui, selector);
        check(&mut ui, name, mode);
        if mode == SftpEncoding::Gb18030 {
            assert!(!ctrl.listing_is_current(key, "/é", &queued));
            rt.block_on(ctrl.rename(key, "/茅/茅", "/茅/new")).unwrap();
            assert_eq!(*wire.renamed.lock(), [b"/\xc3\xa9/\xc3\xa9".to_vec(), b"/\xc3\xa9/new".to_vec()]);
            assert_eq!(rt.block_on(ctrl.list_dir("host:beta", "/é")).unwrap()[0].name, "é");
        }
    }
    wire.resume.notify_one();
    assert!(matches!(rt.block_on(delayed).unwrap(), Err(TransportError::Cancelled)));
    assert_eq!(wire.lists.load(SeqCst), 5);
    check(&mut ui, "é", SftpEncoding::Utf8);

    ui.update(|_, cx| shell.update(cx, |s, cx| {
        let open = s.sftp_state.apply(SftpAction::ActivateEntry { side, name: "é".into() }).unwrap();
        assert_eq!(open.encoding, "ISO-8859-1");
        s.handle_sftp_action(SftpAction::OpenEntryInEditor { side, name: "é".into() }, cx);
    }));
    let start = std::time::Instant::now();
    while ui.read(|cx| shell.read(cx).editor_state.modal.as_ref().unwrap().loading) {
        assert!(start.elapsed().as_secs() < 5);
        ui.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            assert_eq!(s.editor_state.modal.as_ref().unwrap().content, "café\r\n");
            s.editor_state.promote_modal_to_tab().unwrap().unwrap();
            cx.notify();
        });
        w.render_frame(cx);
    });
    click(&mut ui, "sftp-more-right");
    click(&mut ui, "sftp-text-encoding-right");
    click(&mut ui, "sftp-text-enc-opt-right-Shift-JIS");
    ui.read(|cx| {
        let s = shell.read(cx);
        let tab = s.sftp_state.right.active_tab().unwrap();
        assert_eq!(tab.encoding, SftpEncoding::Utf8);
        assert_eq!(tab.text_encoding, "Shift-JIS");
        assert!(s.sftp_state.active_popover.is_none());
        let doc = s.editor_state.active_tab().unwrap();
        assert_eq!(doc.encoding, "ISO-8859-1");
        let bytes = crate::runtime::sftp_runtime::encode_editor_contents(&doc.content_for_save(), &doc.encoding).unwrap();
        assert_eq!(bytes, b"caf\xe9\r\n");
    });
    assert_eq!(wire.lists.load(SeqCst), 5);
}

#[::core::prelude::v1::test]
fn filename_encoding_switch_succeeds_with_second_tab_open_to_same_host() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    let shared_key = "host:shared";
    let wire = Arc::new(Wire::default());
    wire.lists.store(2, SeqCst);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.set_active_tab_id(SFTP_TAB_ID.into());
            s.sftp_state.apply(SftpAction::OpenLocalTab(SftpPaneSide::Left));
            s.sftp_state.apply(SftpAction::OpenLocalTab(SftpPaneSide::Right));
            for tab in [
                s.sftp_state.left.active_tab_mut().unwrap(),
                s.sftp_state.right.active_tab_mut().unwrap(),
            ] {
                tab.is_local = false;
                tab.fs_key = shared_key.into();
                tab.host_id = Some("shared".into());
                tab.connection_status = SftpConnectionStatus::Connected;
                tab.current_path = "/é".into();
                tab.home_path = "/".into();
                tab.history = vec!["/".into(), "/é".into()];
                tab.history_index = 1;
            }
            s.sftp_controller.register_session(
                shared_key,
                shared_key,
                Arc::new(Files {
                    wire: wire.clone(),
                    codec: FilenameEncodingDetector::new(SftpFilenameEncoding::Auto),
                }),
            );
            s.handle_sftp_action(
                SftpAction::SetEncoding {
                    side: SftpPaneSide::Right,
                    encoding: SftpEncoding::Gb18030,
                },
                cx,
            );
        });
        w.render_frame(cx);
    });
    let start = std::time::Instant::now();
    while ui.read(|cx| shell.read(cx).sftp_state.right.active_tab().unwrap().loading) {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert!(start.elapsed().as_secs() < 5);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        assert_eq!(state.status_banner, None, "multi-tab encoding switch must not be blocked");
        let left = state.left.active_tab().unwrap();
        let right = state.right.active_tab().unwrap();
        assert_eq!(left.fs_key, shared_key);
        assert_eq!(left.encoding, SftpEncoding::Auto);
        assert_ne!(right.fs_key, shared_key);
        assert_eq!(right.encoding, SftpEncoding::Gb18030);
        assert_eq!(right.current_path, "/茅");
        assert_eq!(state.raw_entries(&right.fs_key, "/茅")[0].name, "茅");
    });
}

#[::core::prelude::v1::test]
fn paste_native_clipboard_image_writes_only_after_confirmation() {
    use crate::chrome::sftp::SftpModalState;
    use std::fs;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    let png_bytes = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3, 4];
    let img = gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Png, png_bytes.clone());
    ui.update(|_, cx| {
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_image(&img));
        shell.update(cx, |s, cx| {
            s.set_active_tab_id(SFTP_TAB_ID.into());
            s.sftp_state.apply(SftpAction::OpenLocalTab(SftpPaneSide::Right));
            let tab = s.sftp_state.right.active_tab_mut().unwrap();
            tab.current_path = root.path().display().to_string();
            tab.connection_status = SftpConnectionStatus::Connected;
            let paste = SftpAction::PasteNativeClipboard(SftpPaneSide::Right);
            s.handle_sftp_action(paste.clone(), cx);
            let Some(SftpModalState::ClipboardUpload { paths, request, .. }) = &s.sftp_state.active_modal else {
                panic!("expected clipboard upload");
            };
            let cancelled = std::path::PathBuf::from(&paths[0]);
            let stale = *request;
            assert!(!cancelled.exists());
            s.handle_sftp_action(SftpAction::CloseModal, cx);
            s.handle_sftp_action(paste, cx);
            s.handle_sftp_action(SftpAction::ConfirmClipboardUpload(stale), cx);
            assert!(!cancelled.exists());
        });
    });
    let (path, request) = ui.read(|cx| {
        let Some(SftpModalState::ClipboardUpload { paths, request, .. }) = &shell.read(cx).sftp_state.active_modal else {
            panic!("expected second upload");
        };
        (std::path::PathBuf::from(&paths[0]), *request)
    });
    assert!(!path.exists());
    assert_eq!(path.extension().and_then(|e| e.to_str()), Some("png"));
    let destination = root.path().join(path.file_name().unwrap());
    ui.update(|_, cx| {
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("changed".into()));
        shell.update(cx, |s, cx| {
            s.handle_sftp_action(SftpAction::ConfirmClipboardUpload(request), cx);
        });
    });
    let start = std::time::Instant::now();
    while fs::read(&destination).ok().as_ref() != Some(&png_bytes) || path.exists() {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert!(start.elapsed().as_secs() < 5, "clipboard upload did not finish");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!path.exists());
}

#[::core::prelude::v1::test]
fn read_editor_contents_scp_tolerates_stat_error_and_enforces_size_cap() {
    use netcatty_transport::sftp::ActiveFileProtocol;

    struct StatFailingSession {
        payload: Vec<u8>,
    }

    #[async_trait::async_trait]
    impl SftpSession for StatFailingSession {
        async fn close(&self) -> Result<(), TransportError> { Ok(()) }
        async fn home_dir(&self) -> Result<String, TransportError> { Ok("/".into()) }
        async fn realpath(&self, p: &str) -> Result<String, TransportError> { Ok(p.into()) }
        async fn list(&self, _: &str) -> Result<Vec<SftpEntry>, TransportError> { Ok(vec![]) }
        async fn stat(&self, _: &str) -> Result<SftpEntry, TransportError> {
            Err(TransportError::Protocol("stat unsupported on restricted SCP shell".into()))
        }
        async fn lstat(&self, _: &str) -> Result<SftpEntry, TransportError> {
            Err(TransportError::Protocol("lstat unsupported".into()))
        }
        async fn read_stream(
            &self,
            _: &str,
            _: u64,
            tx: async_channel::Sender<bytes::Bytes>,
            _: CancellationToken,
        ) -> Result<u64, TransportError> {
            let total = self.payload.len() as u64;
            for chunk in self.payload.chunks(65536) {
                if tx.send(bytes::Bytes::copy_from_slice(chunk)).await.is_err() {
                    break;
                }
            }
            Ok(total)
        }
        async fn write_stream(&self, _: &str, _: u64, _: async_channel::Receiver<bytes::Bytes>, _: CancellationToken) -> Result<u64, TransportError> { unreachable!() }
        async fn create_empty_file(&self, _: &str, _: bool) -> Result<(), TransportError> { unreachable!() }
        async fn mkdir(&self, _: &str) -> Result<(), TransportError> { unreachable!() }
        async fn delete(&self, _: &str, _: bool) -> Result<(), TransportError> { unreachable!() }
        async fn rename(&self, _: &str, _: &str) -> Result<(), TransportError> { unreachable!() }
        async fn chmod(&self, _: &str, _: u32) -> Result<(), TransportError> { unreachable!() }
        async fn create_archive_checked(&self, _: &ArchiveCreateOptions) -> Result<ArchiveCreateResult, TransportError> { unreachable!() }
        async fn extract_archive(&self, _: &str, _: &str) -> Result<(), TransportError> { unreachable!() }
    }

    let rt = tokio::runtime::Runtime::new().unwrap();
    let ctrl = crate::runtime::sftp_runtime::LiveSftpController::new(
        Arc::new(netcatty_transport::ssh::InMemoryHostKeyStore::new()),
    );
    ctrl.register_session(
        "scp:ok",
        "scp:ok",
        Arc::new(StatFailingSession { payload: b"hello restricted scp\n".to_vec() }),
    );
    ctrl.set_active_protocol("scp:ok", ActiveFileProtocol::Scp);
    let text = rt.block_on(ctrl.read_editor_contents("scp:ok", "/etc/motd", "UTF-8")).unwrap();
    assert_eq!(text, "hello restricted scp\n");

    // Oversized SCP stream still hits the 10 MB editor cap
    let oversized = vec![b'a'; (10 * 1024 * 1024) + 1024];
    ctrl.register_session(
        "scp:big",
        "scp:big",
        Arc::new(StatFailingSession { payload: oversized }),
    );
    ctrl.set_active_protocol("scp:big", ActiveFileProtocol::Scp);
    let err = rt.block_on(ctrl.read_editor_contents("scp:big", "/big.log", "UTF-8")).unwrap_err();
    assert!(err.to_string().contains("SFTP_READ_TOO_LARGE"), "unexpected err: {err}");

    // Non-SCP (SFTP) still propagates stat errors
    ctrl.register_session(
        "sftp:err",
        "sftp:err",
        Arc::new(StatFailingSession { payload: b"nope".to_vec() }),
    );
    ctrl.set_active_protocol("sftp:err", ActiveFileProtocol::Sftp);
    assert!(rt.block_on(ctrl.read_editor_contents("sftp:err", "/x", "UTF-8")).is_err());
}
