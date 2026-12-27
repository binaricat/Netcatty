use bytes::Bytes;
use netcatty_transport::telnet::{TelnetTransport, encode_telnet_tx};
use netcatty_transport::traits::TerminalTransport;
use netcatty_transport::types::{TelnetConfig, TransportEvent};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const TIMEOUT: Duration = Duration::from_secs(4);
const QUIET: Duration = Duration::from_millis(75);
const FRAME: &[u8] = b"\r\0\n\xff\r\nPassword: ";
const LOGIN: &str = "test-user";
const PASSWORD: &str = "fixture-password";

async fn receive_frame(events: &async_channel::Receiver<TransportEvent>) {
    let received = tokio::time::timeout(TIMEOUT, async {
        let mut result = Vec::new();
        while result.len() < FRAME.len() {
            match events.recv().await.unwrap() {
                TransportEvent::FileTransferOutput(data) => result.extend_from_slice(&data),
                TransportEvent::Status(_) => {}
                other => panic!(
                    "file bytes must reach the transfer before terminal processing: {other:?}"
                ),
            }
        }
        result
    })
    .await
    .unwrap();
    assert_eq!(received, FRAME);
}

#[tokio::test]
async fn telnet_file_bytes_bypass_text_input_and_login_still_replies_after_transfer() {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let transport = TelnetTransport::connect(TelnetConfig {
        hostname: "127.0.0.1".into(),
        port: listener.local_addr().unwrap().port(),
        username: Some(LOGIN.into()),
        password: Some(PASSWORD.into()),
        line_delay_ms: 500,
        ..TelnetConfig::default()
    })
    .await
    .unwrap();
    let (mut peer, _) = listener.accept().await.unwrap();
    assert!(tokio::time::timeout(QUIET, peer.read_u8()).await.is_err());
    peer.write_all(&[255, 241]).await.unwrap(); // IAC NOP activates Telnet protocol
    let mut negotiation = [0; 9];
    tokio::time::timeout(TIMEOUT, peer.read_exact(&mut negotiation))
        .await
        .unwrap()
        .unwrap();
    let events = transport.events();

    transport.set_file_transfer_active(true);
    transport
        .write_file_transfer(Bytes::from_static(FRAME))
        .await
        .unwrap();
    let escaped = encode_telnet_tx(FRAME);
    let mut sent = vec![0; escaped.len()];
    tokio::time::timeout(TIMEOUT, peer.read_exact(&mut sent))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(sent, escaped);

    peer.write_all(&escaped).await.unwrap();
    receive_frame(&events).await;
    assert!(tokio::time::timeout(QUIET, peer.read_u8()).await.is_err());

    // The upload parser may retain visible text in the same chunk as the final frame.
    transport.file_transfer_display_output(Bytes::from_static(b"\r\nUsername: "));
    transport.set_file_transfer_active(false);
    let expected = format!("{LOGIN}\r\n{PASSWORD}\r\n");
    peer.write_all(b"\r\nPassword: ").await.unwrap();
    let mut reply = vec![0; expected.len()];
    tokio::time::timeout(TIMEOUT, peer.read_exact(&mut reply))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(reply, expected.as_bytes());
    peer.write_all(b"\r\nUsername: \r\nPassword: ")
        .await
        .unwrap();
    assert!(tokio::time::timeout(QUIET, peer.read_u8()).await.is_err());
    transport.close().await.unwrap();
}

#[tokio::test]
async fn telnet_raw_tcp_passes_0xff_unescaped_until_iac_activates() {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let transport = TelnetTransport::connect(TelnetConfig {
        hostname: "127.0.0.1".into(),
        port: listener.local_addr().unwrap().port(),
        ..TelnetConfig::default()
    })
    .await
    .unwrap();
    let (mut peer, _) = listener.accept().await.unwrap();
    assert!(tokio::time::timeout(QUIET, peer.read_u8()).await.is_err());

    transport
        .write(Bytes::from_static(&[0x01, 0xff, 0x02]))
        .await
        .unwrap();
    let mut raw = [0u8; 3];
    tokio::time::timeout(TIMEOUT, peer.read_exact(&mut raw))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(raw, [0x01, 0xff, 0x02]);

    // File transfer writes follow telnetSession.cjs:303-321 (escape 0xFF as IAC IAC for ZMODEM).
    transport
        .write_file_transfer(Bytes::from_static(&[0x03, 0xff, 0x04]))
        .await
        .unwrap();
    let mut ft_escaped = [0u8; 4];
    tokio::time::timeout(TIMEOUT, peer.read_exact(&mut ft_escaped))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ft_escaped, [0x03, 255, 255, 0x04]);

    peer.write_all(&[255, 241]).await.unwrap(); // IAC NOP activates Telnet
    let mut negotiation = [0u8; 9];
    tokio::time::timeout(TIMEOUT, peer.read_exact(&mut negotiation))
        .await
        .unwrap()
        .unwrap();

    transport
        .write(Bytes::from_static(&[0x01, 0xff, 0x02]))
        .await
        .unwrap();
    let mut escaped = [0u8; 4];
    tokio::time::timeout(TIMEOUT, peer.read_exact(&mut escaped))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(escaped, [0x01, 255, 255, 0x02]);
    transport.close().await.unwrap();
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test]
async fn serial_file_bytes_bypass_text_input_and_login_still_replies_after_transfer() {
    use netcatty_transport::{serial::SerialTransport, types::SerialConfig};
    use std::io::{Read, Write};

    let pair = portable_pty::native_pty_system()
        .openpty(portable_pty::PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })
        .unwrap();
    let transport = SerialTransport::open(SerialConfig {
        port_name: pair.master.tty_name().unwrap().to_str().unwrap().into(),
        // Darwin PTYs do not implement the serial baud-rate ioctl.
        #[cfg(target_os = "macos")]
        baud_rate: 0,
        auto_login_username: Some(LOGIN.into()),
        auto_login_password: Some(PASSWORD.into()),
        line_delay_ms: 500,
        local_echo: true,
        ..SerialConfig::default()
    })
    .unwrap();
    let events = transport.events();
    let mut writer = pair.master.take_writer().unwrap();
    let mut reader = pair.master.try_clone_reader().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut data = [0; 128];
        while let Ok(n) = reader.read(&mut data) {
            if n == 0 || tx.send(data[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    let read_exact = |expected: &[u8]| {
        let deadline = std::time::Instant::now() + TIMEOUT;
        let mut received = Vec::new();
        while received.len() < expected.len() {
            received.extend(
                rx.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
                    .unwrap(),
            );
        }
        assert_eq!(received, expected);
    };

    transport.set_file_transfer_active(true);
    transport
        .write_file_transfer(Bytes::from_static(FRAME))
        .await
        .unwrap();
    read_exact(FRAME);
    writer.write_all(FRAME).unwrap();
    receive_frame(&events).await;
    assert_eq!(
        rx.recv_timeout(QUIET),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout)
    );

    transport.file_transfer_display_output(Bytes::from_static(b"\r\nUsername: "));
    transport.set_file_transfer_active(false);
    writer.write_all(b"\r\nPassword: ").unwrap();
    read_exact(format!("{LOGIN}\r{PASSWORD}\r").as_bytes());
    writer.write_all(b"\r\nUsername: \r\nPassword: ").unwrap();
    assert_eq!(
        rx.recv_timeout(QUIET),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout)
    );
    transport.close().await.unwrap();
    drop(transport);
    drop(writer);
    drop(pair);
    reader.join().unwrap();
}
