use super::*;

struct Wire {
    bytes: async_channel::Sender<Bytes>,
    sizes: Option<ResizeCapture>,
}

impl Wire {
    fn new(bytes: async_channel::Sender<Bytes>) -> Self {
        Self { bytes, sizes: None }
    }
}

struct ResizeCapture {
    first: Mutex<Option<InitialResize>>,
    applied: async_channel::Sender<(u16, u16)>,
}

struct InitialResize {
    started: tokio::sync::oneshot::Sender<()>,
    resume: tokio::sync::oneshot::Receiver<()>,
}

#[async_trait::async_trait]
impl TerminalTransport for Wire {
    fn session_id(&self) -> &str {
        "fixture"
    }
    fn events(&self) -> async_channel::Receiver<TransportEvent> {
        async_channel::bounded(1).1
    }
    async fn write(&self, data: Bytes) -> Result<(), TransportError> {
        self.bytes.send(data).await.unwrap();
        Ok(())
    }
    async fn resize(&self, cols: u16, rows: u16) -> Result<(), TransportError> {
        if let Some(sizes) = &self.sizes {
            let first = sizes.first.lock().take();
            if let Some(InitialResize { started, resume }) = first {
                started.send(()).unwrap();
                resume.await.unwrap();
            }
            sizes.applied.send((cols, rows)).await.unwrap();
        }
        Ok(())
    }
    async fn interrupt(&self) -> Result<(), TransportError> {
        Ok(())
    }
    async fn exec_one_shot(
        &self,
        _: &str,
    ) -> Result<netcatty_transport::ExecOutput, TransportError> {
        Err(TransportError::Unsupported("fixture".into()))
    }
    async fn close(&self) -> Result<(), TransportError> {
        Ok(())
    }
}

#[tokio::test]
async fn latest_pty_size_survives_attachment_and_a_full_input_queue() {
    for fill_input_queue in [false, true] {
        let (bytes, _received) = async_channel::unbounded();
        let (applied, sizes) = async_channel::unbounded();
        let (started, initial_resize) = tokio::sync::oneshot::channel();
        let (finish_initial, resume) = tokio::sync::oneshot::channel();
        let adapter = LiveTerminalAdapter::new(tokio::runtime::Handle::current());
        let initial = (100, 30);
        adapter.resize(initial.0, initial.1);
        adapter.attach_transport(Arc::new(Wire {
            bytes,
            sizes: Some(ResizeCapture {
                first: Mutex::new(Some(InitialResize { started, resume })),
                applied,
            }),
        }));
        let timeout = std::time::Duration::from_secs(2);
        tokio::time::timeout(timeout, initial_resize).await.unwrap().unwrap();

        if fill_input_queue {
            for _ in 0..adapter.write_tx.capacity().unwrap() {
                adapter
                    .write_tx
                    .try_send(AdapterCommand::BinaryMouse(Bytes::from_static(b"input")))
                    .unwrap();
            }
            assert!(adapter.write_tx.is_full());
        }
        adapter.resize(121, 31);
        let latest = (149, 41);
        adapter.resize(latest.0, latest.1);
        finish_initial.send(()).unwrap();

        for expected in [initial, latest] {
            assert_eq!(
                tokio::time::timeout(timeout, sizes.recv()).await.unwrap().unwrap(),
                expected,
            );
        }
        assert!(sizes.try_recv().is_err());
    }
}

#[test]
fn binary_mouse_report_preserves_wire_bytes_and_skips_text_tracking() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let (tx, rx) = async_channel::bounded(8);
        let adapter = LiveTerminalAdapter::new_with_hooks(
            rt.handle().clone(),
            "fixture".into(),
            Some(Arc::new(|_, _, _, _| {
                panic!("mouse report reached the command recorder")
            })),
        );
        adapter.recording.set_encoding("windows-1252");
        adapter.attach_transport(Arc::new(Wire::new(tx)));
        // X=163 and Y=137 happen to form the UTF-8 encoding of é.
        let mouse = Bytes::from_static(b"\x1b[M \xc3\xa9");
        adapter.send_bytes(Bytes::from_static("é".as_bytes()));
        adapter.send_binary_mouse(mouse.clone());
        adapter.send_bytes(Bytes::from_static(b"after"));
        for expected in [
            Bytes::from_static(b"\xe9"),
            mouse,
            Bytes::from_static(b"after"),
        ] {
            let received = tokio::time::timeout(std::time::Duration::from_secs(2), rx.recv())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(received, expected);
        }
        assert_eq!(adapter.input_version(), 0);
    });
}

#[test]
fn superseded_paced_lines_never_reach_the_writer_or_replace_normal_input() {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    for action in ["typing", "interrupt", "reconnect", "broadcast"] {
        let (tx, rx) = async_channel::bounded(12);
        let adapter = LiveTerminalAdapter::new_with_hooks(rt.handle().clone(), "fixture".into(), None);
        adapter.attach_transport(Arc::new(Wire::new(tx.clone())));
        // Queue everything before the single-threaded runtime can drain it.
        let normal = adapter.write_compose(Bytes::from_static(b"ordinary"), false);
        let first = adapter.write_paced_line(Bytes::from_static(b"paste\r"), false);
        adapter.send_paced_broadcast_line(Bytes::from_static(b"peer\r"), false);
        let automated = adapter.write_paced_automated_line(Bytes::from_static(b"snippet\r"), false);
        match action {
            "typing" => adapter.send_user_input(Bytes::from_static(b"typed"), false),
            "interrupt" => adapter.send_interrupt(),
            "reconnect" => adapter.attach_transport(Arc::new(Wire::new(tx))),
            _ => adapter.send_broadcast_input(Bytes::from_static(b"typed"), false),
        }
        let fresh = adapter.write_paced_line(Bytes::from_static(b"fresh\r"), false);
        rt.block_on(async {
            assert!(normal.recv().await.unwrap());
            assert!(!first.recv().await.unwrap(), "{action}");
            assert!(!automated.recv().await.unwrap(), "{action}");
            assert!(fresh.recv().await.unwrap());
        });
        let mut expected = vec![Bytes::from_static(b"ordinary")];
        if matches!(action, "typing" | "broadcast") {
            expected.push(Bytes::from_static(b"typed"));
        }
        expected.push(Bytes::from_static(b"fresh\r"));
        let actual: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        assert_eq!(actual, expected, "{action}");
    }
}
