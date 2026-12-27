use super::*;

struct Wire(async_channel::Sender<Bytes>);

#[async_trait::async_trait]
impl TerminalTransport for Wire {
    fn session_id(&self) -> &str {
        "fixture"
    }
    fn events(&self) -> async_channel::Receiver<TransportEvent> {
        async_channel::bounded(1).1
    }
    async fn write(&self, data: Bytes) -> Result<(), TransportError> {
        self.0.send(data).await.unwrap();
        Ok(())
    }
    async fn resize(&self, _: u16, _: u16) -> Result<(), TransportError> {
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
        adapter.attach_transport(Arc::new(Wire(tx)));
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
        adapter.attach_transport(Arc::new(Wire(tx.clone())));
        // Queue everything before the single-threaded runtime can drain it.
        let normal = adapter.write_compose(Bytes::from_static(b"ordinary"), false);
        let first = adapter.write_paced_line(Bytes::from_static(b"paste\r"), false);
        adapter.send_paced_broadcast_line(Bytes::from_static(b"peer\r"), false);
        let automated = adapter.write_paced_automated_line(Bytes::from_static(b"snippet\r"), false);
        match action {
            "typing" => adapter.send_user_input(Bytes::from_static(b"typed"), false),
            "interrupt" => adapter.send_interrupt(),
            "reconnect" => adapter.attach_transport(Arc::new(Wire(tx))),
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
