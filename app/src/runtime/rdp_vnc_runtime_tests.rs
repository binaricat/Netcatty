use super::*;
use bytes::Bytes;
use std::future::Future;
use std::pin::Pin;
use std::path::PathBuf;
use std::time::Instant;

#[tokio::test]
async fn standard_approval_is_bound_to_one_handshake_and_close_rejects_handover() {
    let ctrl = LiveRemoteDesktopController::new();
    let (tx, rx) = async_channel::unbounded();
    let mock = Arc::new(MockRemoteDesktop { tx: tx.clone(), rx, pointers: Default::default(), keys: Default::default() });
    let (notify, updates) = async_channel::unbounded();
    ctrl.attach_session("rdp".into(), mock, 800, 600, Some(Arc::new(move |_| {
        let _ = notify.try_send(());
    }))).unwrap();
    let prompt = async |port| {
        let (respond, answer) = async_channel::bounded(1);
        tx.try_send(RemoteDesktopEvent::StandardSecurityPrompt {
            hostname: "broker.test".into(), port, respond,
        }).unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(2), updates.recv()).await.unwrap().unwrap();
        let snapshot = ctrl.snapshot("rdp").unwrap();
        assert!(snapshot.pending_cert.is_none());
        (snapshot.pending_standard.unwrap(), answer)
    };
    let (first, answer) = prompt(3389).await;
    first.decide(true);
    assert_eq!(answer.try_recv(), Ok(true));
    let (next, answer) = prompt(3391).await;
    assert_eq!(next.port, 3391);
    first.decide(true);
    assert!(answer.is_empty());
    let closing = ctrl.close_session("rdp");
    next.decide(true);
    assert_eq!(answer.try_recv(), Ok(false));
    assert!(answer.is_closed());
    closing.await.unwrap();
}

#[tokio::test]
async fn queued_tiles_flush_at_batch_canvas_and_control_boundaries() {
    use RemoteDesktopEvent::*;
    let tile = |width, x, v| Frame(RgbaFrame {
        width, height: 1, dirty_rect: Some((x, 0, 1, 1)),
        pixels: Bytes::from(vec![v, 7, 8, 255]), jpeg_passthrough: None,
    });
    for n in [63u32, 64, 65, 128, 129, 193] {
        let ctrl = LiveRemoteDesktopController::new();
        let (tx, rx) = async_channel::unbounded();
        let mock = Arc::new(MockRemoteDesktop { tx: tx.clone(), rx, pointers: Default::default(), keys: Default::default() });
        let (out, seen) = async_channel::unbounded();
        let observer = ctrl.clone();
        let update = Arc::new(move |id: &str| {
            out.try_send(observer.snapshot(id).unwrap()).unwrap();
        });
        ctrl.attach_session("q".into(), mock, n, 1, Some(update)).unwrap();
        for x in 0..n {
            tx.try_send(tile(n, x, x as u8)).unwrap();
        }
        if n == 193 {
            tx.try_send(tile(3, 2, 44)).unwrap();
            tx.try_send(ClipboardText("boundary".into())).unwrap();
            tx.try_send(tile(3, 2, 45)).unwrap();
            tx.try_send(Resized { width: 2, height: 1 }).unwrap();
            tx.try_send(tile(2, 0, 46)).unwrap();
            tx.try_send(Status(TransportSessionStatus::Disconnected)).unwrap();
        }
        tx.close();
        let next = || async {
            tokio::time::timeout(std::time::Duration::from_secs(2), seen.recv())
                .await.unwrap().unwrap()
        };
        // A cooperative yield is not a frame boundary.
        let snap = next().await;
        let expected: Vec<u8> = (0..n).flat_map(|i| [8, 7, i as u8, 255]).collect();
        assert_eq!(snap.render_image.unwrap().capture().as_bytes(0).unwrap(), expected);
        if n == 193 {
            let resized = next().await;
            assert_eq!(resized.width, 3);
            assert!(resized.last_clipboard.is_none());
            assert_eq!(resized.render_image.unwrap().capture().as_bytes(0).unwrap()[10], 44);
            let clipboard = next().await;
            assert_eq!(clipboard.last_clipboard.as_deref(), Some("boundary"));
            assert_eq!(clipboard.render_image.unwrap().capture().as_bytes(0).unwrap()[10], 44);
            assert_eq!(next().await.render_image.unwrap().capture().as_bytes(0).unwrap()[10], 45);
            assert_eq!(next().await.width, 2);
            let final_pixels = [8, 7, 46, 255, 0, 0, 0, 255];
            assert_eq!(next().await.render_image.unwrap().capture().as_bytes(0).unwrap(), final_pixels);
            let end = next().await;
            assert_eq!(end.status, SessionStatus::Disconnected);
            assert_eq!(end.render_image.unwrap().capture().as_bytes(0).unwrap(), final_pixels);
        }
        assert!(seen.recv().await.is_err());
        assert!(tx.is_empty());
    }
}

struct TempDirGuard(PathBuf);
impl TempDirGuard {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!("netcatty-rdp-rt-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct MockRemoteDesktop {
    tx: async_channel::Sender<RemoteDesktopEvent>,
    rx: async_channel::Receiver<RemoteDesktopEvent>,
    pointers: std::sync::Mutex<Vec<(u16, u16, u8, i16)>>,
    keys: std::sync::Mutex<Vec<(u32, bool, Option<char>)>>,
}

impl RemoteDesktopSession for MockRemoteDesktop {
    fn events(&self) -> async_channel::Receiver<RemoteDesktopEvent> {
        self.rx.clone()
    }
    fn send_pointer<'life0, 'async_trait>(
        &'life0 self,
        x: u16,
        y: u16,
        buttons: u8,
        wheel: i16,
    ) -> Pin<Box<dyn Future<Output = Result<(), TransportError>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        self.pointers.lock().unwrap().push((x, y, buttons, wheel));
        Box::pin(async { Ok(()) })
    }
    fn send_key<'life0, 'async_trait>(
        &'life0 self,
        code: u32,
        pressed: bool,
        text: Option<char>,
    ) -> Pin<Box<dyn Future<Output = Result<(), TransportError>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        self.keys.lock().unwrap().push((code, pressed, text));
        Box::pin(async { Ok(()) })
    }
    fn send_clipboard<'life0, 'async_trait>(
        &'life0 self,
        text: String,
    ) -> Pin<Box<dyn Future<Output = Result<(), TransportError>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let _ = self.tx.send(RemoteDesktopEvent::ClipboardText(text)).await;
            Ok(())
        })
    }
    fn request_resize<'life0, 'async_trait>(
        &'life0 self,
        width: u32,
        height: u32,
    ) -> Pin<Box<dyn Future<Output = Result<(), TransportError>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let _ = self
                .tx
                .send(RemoteDesktopEvent::Resized { width, height })
                .await;
            Ok(())
        })
    }
    fn close<'life0, 'async_trait>(
        &'life0 self,
    ) -> Pin<Box<dyn Future<Output = Result<(), TransportError>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let _ = self
                .tx
                .send(RemoteDesktopEvent::Status(
                    TransportSessionStatus::Disconnected,
                ))
                .await;
            Ok(())
        })
    }
}

#[test]
fn rgba_to_gpui_render_image_swaps_to_bgra() {
    // 1x1 red pixel RGBA = [255, 0, 10, 255] -> BGRA = [10, 0, 255, 255]
    let img = rgba_to_gpui_render_image(1, 1, &[255, 0, 10, 255]).unwrap();
    assert_eq!(img.as_bytes(0), Some(&[10, 0, 255, 255][..]));
}

#[tokio::test]
async fn live_remote_desktop_controller_composites_frames_and_records() {
    let (tx, rx) = async_channel::bounded(16);
    let mock = Arc::new(MockRemoteDesktop { tx: tx.clone(), rx, pointers: Default::default(), keys: Default::default() });

    let ctrl = LiveRemoteDesktopController::new();
    ctrl.attach_session("rdp-1".into(), mock, 4, 4, None)
        .unwrap();

    let tmp = TempDirGuard::new();
    let rec_path = tmp.path().join("capture.webm");
    ctrl.start_recording("rdp-1", &rec_path).unwrap();

    tx.send(RemoteDesktopEvent::Status(
        TransportSessionStatus::Connected,
    ))
    .await
    .unwrap();
    tx.send(RemoteDesktopEvent::Frame(RgbaFrame {
        width: 4,
        height: 4,
        dirty_rect: Some((0, 0, 2, 2)),
        pixels: Bytes::from(vec![200u8, 100, 50, 255].repeat(4)),
        jpeg_passthrough: None,
    }))
    .await
    .unwrap();

    tokio::time::sleep(std::time::Duration::from_millis(40)).await;

    let snap = ctrl.snapshot("rdp-1").unwrap();
    assert_eq!(snap.status, SessionStatus::Connected);
    assert!(snap.render_image.is_some());
    assert!(snap.recording);

    let summary = ctrl.stop_recording("rdp-1").unwrap().unwrap();
    assert!(summary.frames_written >= 1);
    let media=std::fs::read(&rec_path).unwrap();
    assert_eq!(&media[..4], &[0x1a,0x45,0xdf,0xa3]);
    let probe=recording::media_command("ffprobe").args(["-v","error","-show_entries","stream=codec_name,width,height","-of","json"]).arg(&rec_path).output().unwrap();
    let metadata:serde_json::Value=serde_json::from_slice(&probe.stdout).unwrap();
    assert_eq!(metadata["streams"][0]["codec_name"],"vp9");
    assert_eq!(metadata["streams"][0]["width"],4);
    assert_eq!(metadata["streams"][0]["height"],4);

    ctrl.send_ctrl_alt_del("rdp-1").await.unwrap();
    let frame = Arc::downgrade(snap.render_image.as_ref().unwrap());
    drop(snap);
    let close = ctrl.close_session("rdp-1");
    // The frame pump also owns the compositor. It must exit without needing
    // a network close acknowledgement, even before the caller polls close.
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while frame.upgrade().is_some() {
            tokio::task::yield_now().await;
        }
    }).await.expect("the closed session retained its last desktop");
    close.await.unwrap();
}

#[tokio::test]
async fn ai_actions_map_permille_onto_the_live_framebuffer() {
    let (tx, rx) = async_channel::bounded(16);
    let mock = Arc::new(MockRemoteDesktop { tx, rx, pointers: Default::default(), keys: Default::default() });
    let ctrl = LiveRemoteDesktopController::new();
    ctrl.attach_session("desk-map".into(), mock.clone(), 1280, 800, None)
        .unwrap();

    let actions = serde_json::json!([
        { "type": "move", "x": 250, "y": 750 },
        { "type": "click", "x": 1000, "y": 1000 },
        { "type": "click", "x": 0, "y": 0 }
    ]);
    ctrl.execute_ai_actions("desk-map", &actions, false, false, &CancellationToken::new())
        .await
        .unwrap();

    // Same basis as Electron's permilleToFramebufferCoord: round(permille / 1000 * (size - 1)).
    let log = mock.pointers.lock().unwrap().clone();
    assert_eq!(
        log,
        vec![
            (320, 599, 0, 0),
            (1279, 799, 1, 0),
            (1279, 799, 0, 0),
            (0, 0, 1, 0),
            (0, 0, 0, 0),
        ]
    );

    crate::chrome::remote_desktop_pane::set_ai_read_blocked("desk-map", true);
    let denied = ctrl.execute_ai_actions("desk-map", &actions, true, true, &CancellationToken::new()).await;
    crate::chrome::remote_desktop_pane::set_ai_read_blocked("desk-map", false);
    assert!(matches!(denied, Err(TransportError::PermissionDenied(reason)) if reason == AI_PRIVACY_LOCK));
    assert_eq!(*mock.pointers.lock().unwrap(), log);
    ctrl.close_session("desk-map").await.unwrap();
}

#[tokio::test]
async fn ai_computer_use_actions_gate_high_risk_redact_secrets_and_dispatch() {
    let (tx, rx) = async_channel::bounded(16);
    let mock = Arc::new(MockRemoteDesktop { tx, rx, pointers: Default::default(), keys: Default::default() });
    let ctrl = LiveRemoteDesktopController::new();
    ctrl.attach_session("rdp-ai".into(), mock, 1000, 500, None)
        .unwrap();

    // Use the identical valid chord for both decisions so invalid input cannot mask a bypass.
    let dangerous = serde_json::json!([
        { "type": "key", "key": "Ctrl+Alt+Delete" }
    ]);
    let denied = ctrl
        .execute_ai_actions("rdp-ai", &dangerous, true, false, &CancellationToken::new())
        .await;
    assert!(denied.is_err());
    let mixed = serde_json::json!([dangerous[0], {"type":"click", "x":9999, "y":10}]);
    assert!(ctrl.execute_ai_actions("rdp-ai", &mixed, true, false, &CancellationToken::new()).await.is_err());
    ctrl.execute_ai_actions("rdp-ai", &dangerous, true, true, &CancellationToken::new()).await.unwrap();
    assert!(ctrl.execute_ai_actions("rdp-ai", &dangerous, true, false, &CancellationToken::new()).await.is_err());

    // Safe batch with secret text redacts the secret in summary & connection log
    let safe = serde_json::json!([
        { "type": "click", "x": 500, "y": 500 },
        { "type": "type", "text": "sk-live-secret-token-1234567890" },
        { "type": "key", "key": "Ctrl+c" }
    ]);
    let summary = ctrl
        .execute_ai_actions("rdp-ai", &safe, true, false, &CancellationToken::new())
        .await
        .unwrap();
    assert!(summary.contains("[REDACTED]"));
    assert!(!summary.contains("sk-live-secret-token"));
    let snap = ctrl.snapshot("rdp-ai").unwrap();
    assert!(snap
        .connection_log
        .iter()
        .any(|line| line.contains("[REDACTED]") && !line.contains("sk-live-secret-token")));

    // VNC keysym dispatch also succeeds
    let vnc_key = serde_json::json!([{ "type": "key", "key": "Alt+Tab" }]);
    ctrl.execute_ai_actions("rdp-ai", &vnc_key, false, false, &CancellationToken::new())
        .await
        .unwrap();

    ctrl.close_session("rdp-ai").await.unwrap();
}

#[tokio::test]
async fn remote_clipboard_image_and_stage_clipboard_files_roundtrip() {
    struct ClipMock {
        tx: async_channel::Sender<RemoteDesktopEvent>,
        rx: async_channel::Receiver<RemoteDesktopEvent>,
        staged: Arc<parking_lot::Mutex<Vec<Vec<String>>>>,
    }
    #[async_trait::async_trait]
    impl RemoteDesktopSession for ClipMock {
        fn events(&self) -> async_channel::Receiver<RemoteDesktopEvent> {
            self.rx.clone()
        }
        async fn send_pointer(&self, _: u16, _: u16, _: u8, _: i16) -> Result<(), TransportError> { Ok(()) }
        async fn send_key(&self, _: u32, _: bool, _: Option<char>) -> Result<(), TransportError> { Ok(()) }
        async fn send_clipboard(&self, _: String) -> Result<(), TransportError> { Ok(()) }
        async fn stage_clipboard_files(&self, paths: Vec<String>) -> Result<(), TransportError> {
            self.staged.lock().push(paths);
            Ok(())
        }
        async fn request_resize(&self, _: u32, _: u32) -> Result<(), TransportError> { Ok(()) }
        async fn close(&self) -> Result<(), TransportError> { Ok(()) }
    }

    let (tx, rx) = async_channel::bounded(16);
    let staged = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let mock = Arc::new(ClipMock { tx: tx.clone(), rx, staged: Arc::clone(&staged) });
    let ctrl = LiveRemoteDesktopController::new();
    ctrl.attach_session("rdp-clip".into(), mock, 320, 240, None).unwrap();

    let png = bytes::Bytes::from_static(b"\x89PNG\r\n\x1a\nclip");
    tx.send(RemoteDesktopEvent::ClipboardImage(png.clone())).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    assert_eq!(ctrl.take_remote_clipboard_image("rdp-clip"), Some(png));
    assert_eq!(ctrl.take_remote_clipboard_image("rdp-clip"), None);

    ctrl.stage_clipboard_files("rdp-clip", vec!["/tmp/a.txt".into()]).await.unwrap();
    assert_eq!(*staged.lock(), vec![vec!["/tmp/a.txt".to_string()]]);

    ctrl.close_session("rdp-clip").await.unwrap();
}

#[test]
fn partial_updates_reuse_tiles_keep_old_snapshots_and_match_recording() {
    let mut c=surface::Compositor::default();
    let (w,h)=(705u32,515u32);
    let mut expected=[40,50,60,255].repeat((w*h) as usize);
    let mut f=RgbaFrame{width:w,height:h,dirty_rect:None,pixels:Bytes::copy_from_slice(&expected),jpeg_passthrough:None};
    assert!(c.apply(&f));
    let old=c.publish();
    let old_weak=Arc::downgrade(&old.tiles[0].image);
    for (x,y,rw,rh) in [(254,253,8,9),(512,514,193,1),(703,511,2,4)] {
        f.dirty_rect=Some((x,y,rw,rh));
        f.pixels=Bytes::from([1,2,3,255].repeat((rw*rh) as usize));
        assert!(c.apply(&f));
        for row in y..y+rh {
            let offset=((row*w+x)*4) as usize;
            expected[offset..offset+rw as usize*4].copy_from_slice(&f.pixels[..rw as usize*4]);
        }
    }
    let latest=c.publish();
    assert_eq!(latest.recording_frame().as_raw(), &expected);
    assert!(Arc::ptr_eq(&old.tiles[2].image,&latest.tiles[2].image));
    assert_eq!(old.capture().as_bytes(0).unwrap(), [60,50,40,255].repeat((w*h) as usize));
    drop(old);
    assert!(old_weak.upgrade().is_none());
    for pixel in expected.chunks_exact_mut(4) {pixel.swap(0,2);}
    assert_eq!(latest.capture().as_bytes(0).unwrap(),expected);
    f.dirty_rect=Some((u32::MAX,1,2,4));
    assert!(!c.apply(&f));
    f.dirty_rect=Some((1,1,2,5));
    assert!(!c.apply(&f));
}

#[test]
fn move_backlog_is_bounded_and_never_swallows_button_or_key_edges() {
    use DesktopInput::*;
    let (q,mut rx)=input::InputQueue::new();
    for x in 0..10000 { q.send(Pointer(x,1,0)); }
    assert_eq!(rx.len(),1);
    q.send(Key(8,true,None));
    q.send(Pointer(1,2,1));
    for x in 2..=200 { q.send(Pointer(x,3,1)); }
    q.send(Pointer(3,4,0));
    q.send(Pointer(4,5,0));
    q.send(Pointer(5,6,0));
    q.send(Pointer(6,7,8));
    q.send(Pointer(6,7,0));
    let mut next=||rx.try_recv().unwrap().take();
    assert!(matches!(next(),Pointer(9999,1,0)));
    assert!(matches!(next(),Key(8,true,None)));
    for expected in [(1,2,1),(200,3,1),(3,4,0),(5,6,0),(6,7,8),(6,7,0)] {
        let Pointer(x,y,b)=next() else {panic!()};
        assert_eq!((x,y,b),expected);
    }
    assert!(rx.is_empty());
}

#[test]
fn four_k_cursor_updates_replace_one_tile_and_release_prior_pixels() {
    let mut c=surface::Compositor::default();
    let f=RgbaFrame{ width:3840,height:2160,dirty_rect:Some((5,6,32,32)),pixels:Bytes::from([7,11,13,255].repeat(1024)),jpeg_passthrough:None};
    assert!(c.apply(&f));
    let mut current=c.publish();
    let started=Instant::now();
    let mut bytes=0;
    for _ in 0..1000 {
        let old=Arc::downgrade(&current.tiles[0].image);
        assert!(c.apply(&f));
        let next=c.publish();
        for (a,b) in current.tiles.iter().zip(&next.tiles) {
            if !Arc::ptr_eq(&a.image,&b.image) {bytes+=b.image.as_bytes(0).unwrap().len();}
        }
        current=next;
        assert!(old.upgrade().is_none());
    }
    assert_eq!(bytes,258*258*4*1000); // 256 pixels plus filtering borders
    eprintln!("4K x 1000 small updates: {:?}, {} changed bytes/update",started.elapsed(),bytes/1000);
}

#[tokio::test]
async fn pending_motion_flushes_immediately_before_click() {
    use DesktopInput::*;
    let (q,mut rx)=input::InputQueue::new();
    let mut pending=None;
    let mut at=tokio::time::Instant::now()+std::time::Duration::from_secs(10);
    q.send(Pointer(3,4,0));
    q.send(Pointer(7,8,0));
    q.send(Pointer(7,8,1));
    let next=tokio::time::timeout(std::time::Duration::from_millis(250),
        input::next(&mut rx,&mut pending,&mut at)).await.unwrap();
    assert!(matches!(next,Some(Pointer(7,8,0))));
    assert!(matches!(input::next(&mut rx,&mut pending,&mut at).await,Some(Pointer(7,8,1))));
}

#[tokio::test]
async fn ai_text_and_shortcuts_use_distinct_inputs() {
    use serde_json::json;
    let (tx, rx) = async_channel::unbounded();
    let mock = Arc::new(MockRemoteDesktop {
        tx,
        rx,
        pointers: Default::default(),
        keys: Default::default(),
    });
    let ctrl = LiveRemoteDesktopController::new();
    let id = "desktop-keyboard";
    ctrl.attach_session(id.into(), mock.clone(), 800, 600, None)
        .unwrap();
    let text = "https://www.baidu.com/?q=今天的天气🙂";
    let batch = json!([{"type":"key", "key":"Ctrl+l"}, {"type":"type", "text":text}]);
    ctrl.execute_ai_actions(id, &batch, true, false, &CancellationToken::new())
        .await
        .unwrap();
    let mut expected = vec![
        (0x1d, true, None),
        (0x26, true, None),
        (0x26, false, None),
        (0x1d, false, None),
    ];
    let pairs = |ch| [(0, true, Some(ch)), (0, false, Some(ch))];
    expected.extend(text.chars().flat_map(pairs));
    assert_eq!(std::mem::take(&mut *mock.keys.lock().unwrap()), expected);

    let vnc = json!([{"type":"type", "text":"A\r\n\t中\r\u{1b}\u{0080}é🙂"}]);
    ctrl.execute_ai_actions(id, &vnc, false, false, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(
        std::mem::take(&mut *mock.keys.lock().unwrap()),
        "A\n\t中\ré🙂".chars().flat_map(pairs).collect::<Vec<_>>()
    );

    let many = json!(vec![json!({"type":"type","text":"a"}); 17]);
    assert!(ctrl
        .execute_ai_actions(id, &many, true, false, &CancellationToken::new())
        .await
        .unwrap_err()
        .to_string()
        .contains("12"));
    let long = json!([{"type":"type", "text":"🙂".repeat(1001)}]);
    assert!(ctrl
        .execute_ai_actions(id, &long, true, false, &CancellationToken::new())
        .await
        .is_err());
    assert!(mock.keys.lock().unwrap().is_empty());
    let limit = json!([{"type":"type", "text":"🙂".repeat(1000)}]);
    ctrl.execute_ai_actions(id, &limit, true, false, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(mock.keys.lock().unwrap().len(), 2000);
    ctrl.close_session(id).await.unwrap();
}

#[tokio::test]
async fn desktop_telemetry_network_events_preserve_actual_rates_and_count_painted_frames() {
    use netcatty_transport::types::DesktopNetworkStats;
    let ctrl = LiveRemoteDesktopController::new();
    let (tx,rx) = async_channel::unbounded();
    let mock=Arc::new(MockRemoteDesktop {tx:tx.clone(),rx,pointers:Default::default(),keys:Default::default()});
    let (stats,seen)=async_channel::unbounded();
    let observer=ctrl.clone();
    let update=Arc::new(move |id:&str| {
        if let Some(sample)=observer.take_network_stats(id){stats.try_send(sample).unwrap();}
    });
    ctrl.attach_session("telemetry".into(),mock,1,1,Some(update)).unwrap();
    let sample=DesktopNetworkStats{tls:true,ssh_tunnel:true,rtt_ms:Some(41.),rx_bps:512.,tx_bps:48.,total_rx_bytes:2048,total_tx_bytes:123};
    tx.send(RemoteDesktopEvent::Frame(RgbaFrame {
        width:1,height:1,dirty_rect:None,pixels:Bytes::from_static(&[0,1,2,255]),jpeg_passthrough:None
    })).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    tx.send(RemoteDesktopEvent::NetworkStats(sample.clone())).await.unwrap();
    let (actual,fps)=tokio::time::timeout(std::time::Duration::from_secs(2),seen.recv()).await.unwrap().unwrap();
    assert_eq!(actual.rtt_ms,Some(41.));
    assert_eq!((actual.total_rx_bytes,actual.total_tx_bytes),(2048,123));
    assert_eq!((actual.rx_bps,actual.tx_bps),(512.,48.));
    assert!(fps>0. && actual.ssh_tunnel && actual.tls);
    assert!(ctrl.take_network_stats("telemetry").is_none());
    tx.send(RemoteDesktopEvent::NetworkStats(sample)).await.unwrap();
    let (_,fps)=tokio::time::timeout(std::time::Duration::from_secs(2),seen.recv()).await.unwrap().unwrap();
    assert_eq!(fps,0.);
    ctrl.close_session("telemetry").await.unwrap();
}

#[tokio::test]
async fn desktop_rejections_prompt_once_on_initial_and_redirected_logon_only() {
    let ctrl = LiveRemoteDesktopController::new();
    let id = "rdp-credential-retry";
    for (error, prompt) in [
        (TransportError::Auth("VNC auth failed: jump host".into()), false),
        (TransportError::Protocol("RDP access denied".into()), false),
        (TransportError::DesktopAuth("RDP logon failed".into()), true),
    ] {
        let (_stages, rx) = async_channel::unbounded();
        let result = ctrl.start_connection(id.into(), None, rx, async move { Err(error) }).await;
        assert!(result.is_err());
        assert_eq!(ctrl.snapshot(id).unwrap().status, SessionStatus::Disconnected);
        assert_eq!(ctrl.take_auth_rejection(id).is_some(), prompt);
        assert!(ctrl.take_auth_rejection(id).is_none());
        ctrl.close_session(id).await.unwrap();
    }

    let (tx, rx) = async_channel::bounded(4);
    let mock = Arc::new(MockRemoteDesktop {
        tx: tx.clone(), rx, pointers: Default::default(), keys: Default::default(),
    });
    let (notify, changes) = async_channel::unbounded();
    ctrl.attach_session(id.into(), mock, 4, 4, Some(Arc::new(move |_| {
        let _ = notify.try_send(());
    }))).unwrap();
    for event in [
        RemoteDesktopEvent::Status(TransportSessionStatus::Connected),
        RemoteDesktopEvent::Stage("Following RDP server redirection".into()),
        RemoteDesktopEvent::AuthRejected("RDP access denied".into()),
        RemoteDesktopEvent::Status(TransportSessionStatus::Disconnected),
    ] {
        tx.send(event).await.unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(2), changes.recv()).await.unwrap().unwrap();
    }
    assert_eq!(ctrl.take_auth_rejection(id).as_deref(), Some("RDP access denied"));
    assert!(ctrl.take_auth_rejection(id).is_none());
    ctrl.close_session(id).await.unwrap();
}

#[tokio::test]
async fn queued_rdp_wheels_preserve_drag_order_and_signed_rotation() {
    use DesktopInput::{Pointer, Wheel};
    let (tx, rx) = async_channel::bounded(16);
    let mock = Arc::new(MockRemoteDesktop {
        tx, rx, pointers: Default::default(), keys: Default::default(),
    });
    let ctrl = LiveRemoteDesktopController::new();
    ctrl.attach_session("wheel".into(), mock.clone(), 800, 600, None).unwrap();
    for event in [
        Pointer(10, 20, 1),
        Wheel { x: 11, y: 21, buttons: 1, vertical: true, units: -14 },
        Wheel { x: 12, y: 22, buttons: 1, vertical: false, units: 15 },
        Wheel { x: 13, y: 23, buttons: 1, vertical: false, units: -50 },
        Pointer(14, 24, 0),
    ] {
        ctrl.queue_input("wheel", event);
    }
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while mock.pointers.lock().unwrap().len() < 5 {
            tokio::task::yield_now().await;
        }
    }).await.unwrap();
    assert_eq!(*mock.pointers.lock().unwrap(), [
        (10, 20, 1, 0), (11, 21, 1, -14), (12, 22, 33, 15),
        (13, 23, 65, -50), (14, 24, 0, 0),
    ]);
    ctrl.close_session("wheel").await.unwrap();
}
