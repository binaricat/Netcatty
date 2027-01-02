use super::*;
use netcatty_transport::telnet::{encode_telnet_tx, TelnetProtocol};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use zmodem2::Receiver;

async fn read_telnet(socket: &mut TcpStream, protocol: &mut TelnetProtocol, wire: &mut Vec<u8>) {
    let mut chunk = [0; 4096];
    let n = socket.read(&mut chunk).await.unwrap();
    assert_ne!(
        n, 0,
        "Telnet transport closed during its file or login session"
    );
    let (data, reply) = protocol.process_rx(&chunk[..n]);
    wire.extend(data);
    socket.write_all(&reply).await.unwrap();
}

async fn receive_file_and_login(listener: TcpListener, released: oneshot::Receiver<()>) -> Vec<u8> {
    let (mut socket, _) = listener.accept().await.unwrap();
    socket.set_nodelay(true).unwrap();
    let mut telnet = TelnetProtocol::new("xterm".into(), 80, 24);
    let mut wire = Vec::new();
    let command = b" rz -y\r";
    while wire.len() < command.len() {
        read_telnet(&mut socket, &mut telnet, &mut wire).await;
    }
    assert_eq!(wire, command);
    wire.clear();

    let mut receiver = Receiver::with_flow_control(0, true).unwrap();
    let mut file = Vec::new();
    let mut sent_prompt_with_finish = false;
    let mut session_finished = false;
    loop {
        match receiver.poll() {
            Action::WriteWire(packet) => {
                let written = packet.len();
                let mut bytes = encode_telnet_tx(packet);
                if packet.starts_with(b"**\x18B08") {
                    assert!(!sent_prompt_with_finish);
                    sent_prompt_with_finish = true;
                    bytes.extend_from_slice(b"\r\nUsername: ");
                }
                socket.write_all(&bytes).await.unwrap();
                receiver.wire_written(written);
            }
            Action::WriteFile(data) => {
                file.extend_from_slice(data);
                let written = data.len();
                receiver.file_written(written).unwrap();
            }
            Action::Event(Event::FileStarted(info)) => assert_eq!(info.name, b"binary.bin"),
            Action::Event(Event::FileCompleted) => {}
            Action::Event(Event::SessionCompleted) => session_finished = true,
            Action::Idle if session_finished => break,
            Action::Idle => {
                if wire.is_empty() {
                    read_telnet(&mut socket, &mut telnet, &mut wire).await;
                } else {
                    let consumed = receiver.submit_wire(&wire).unwrap();
                    assert_ne!(consumed, 0);
                    wire.drain(..consumed);
                }
            }
            action => panic!("unexpected receiver state: {action:?}"),
        }
    }
    assert!(sent_prompt_with_finish);
    // The receiver reports completion before draining its ZFIN and the sender's trailing OO.
    let answer = b"OOwire-user\r\n";
    while wire.len() < answer.len()
        || (wire.first() == Some(&b'\r') && wire.len() < answer.len() + 2)
    {
        read_telnet(&mut socket, &mut telnet, &mut wire).await;
    }
    let wire_after_zfin = wire
        .strip_prefix(b"\r\x8a")
        .or_else(|| wire.strip_prefix(b"\r\n"))
        .unwrap_or(&wire);
    assert_eq!(wire_after_zfin, answer);
    released.await.unwrap();
    socket.write_all(b"\r\nPassword: ").await.unwrap();
    wire.clear();
    while wire.len() < b"wire-password\r\n".len() {
        read_telnet(&mut socket, &mut telnet, &mut wire).await;
    }
    assert_eq!(wire, b"wire-password\r\n");
    socket
        .write_all(b"\r\nUsername: \r\nPassword: ")
        .await
        .unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(75), socket.read_u8())
            .await
            .is_err()
    );
    file
}

#[tokio::test]
async fn telnet_zmodem_upload_delivers_file_then_answers_login_without_reconnecting() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (released, after_release) = oneshot::channel();
    let peer = tokio::spawn(async move {
        tokio::time::timeout(
            Duration::from_secs(12),
            receive_file_and_login(listener, after_release),
        )
        .await
        .unwrap()
    });
    let source: Arc<dyn TerminalTransport> = Arc::new(
        TelnetTransport::connect(TelnetConfig {
            hostname: "127.0.0.1".into(),
            port,
            username: Some("wire-user".into()),
            password: Some("wire-password".into()),
            ..TelnetConfig::default()
        })
        .await
        .unwrap(),
    );
    let adapter = LiveTerminalAdapter::new(TokioHandle::current());
    adapter.attach_transport(Arc::clone(&source));
    let (id, incoming) = reserve(&adapter, &source, CancellationToken::new()).unwrap();
    let events = source.events();
    let capture = Arc::clone(&adapter);
    let reader = Arc::clone(&source);
    let pump = tokio::spawn(async move {
        while let Ok(event) = events.recv().await {
            match event {
                TransportEvent::FileTransferOutput(bytes) => {
                    capture
                        .filter_upload_output(bytes, Some(reader.as_ref()))
                        .await;
                }
                TransportEvent::Output(bytes) => {
                    capture.filter_upload_output(bytes, None).await;
                }
                TransportEvent::Exited(_) => break,
                _ => {}
            }
        }
    });
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("binary.bin");
    let mut content: Vec<u8> = (0..4096).map(|i| (i % 256) as u8).collect();
    content.extend_from_slice(b"\r\0\r\nPassword: \0\xff\r\n");
    std::fs::write(&file, &content).unwrap();
    let (progress, _) = watch::channel(Progress::default());
    let outcome = tokio::time::timeout(
        Duration::from_secs(10),
        send(source.as_ref(), incoming, vec![file], false, progress),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(matches!(outcome, Outcome::Complete));
    release(&adapter, id);
    released.send(()).unwrap();
    assert_eq!(peer.await.unwrap(), content);
    source.close().await.unwrap();
    pump.abort();
}
