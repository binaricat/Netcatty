use std::time::Duration;

use netcatty_transport::telnet::{DO, IAC, OPT_NAWS, OPT_SGA, OPT_TTYPE, TelnetTransport, WILL};
use netcatty_transport::traits::TerminalTransport;
use netcatty_transport::types::{TelnetConfig, TransportEvent};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const USERNAME: &str = "测试户";
const PASSWORD: &str = "口令甲";
const DEADLINE: Duration = Duration::from_secs(4);
const QUIET: Duration = Duration::from_millis(50);
const CHARSETS: [(&str, &str); 3] = [("utf-8", "utf-8"), ("gb18030", "gb18030"), ("gb18030", "utf-8")];

fn bytes(text: &str, charset: &str) -> Vec<u8> {
    if charset == "gb18030" {
        encoding_rs::GB18030.encode(text).0.into_owned()
    } else {
        text.as_bytes().to_vec()
    }
}

fn split_prompt(prompt: &str, prefix: &str, charset: &str) -> (Vec<u8>, Vec<u8>) {
    let mut whole = bytes(prompt, charset);
    // Split inside the last Han character. The prompt already matches without punctuation.
    let rest = whole.split_off(bytes(prefix, charset).len() + 1);
    (whole, rest)
}

async fn assert_output(events: &async_channel::Receiver<TransportEvent>, expected: &[u8]) {
    let received = tokio::time::timeout(DEADLINE, async {
        let mut data = Vec::new();
        while data.len() < expected.len() {
            if let TransportEvent::Output(bytes) = events.recv().await.unwrap() {
                data.extend_from_slice(&bytes);
            }
        }
        data
    }).await.expect("fragment reached the transport's terminal output");
    assert_eq!(received, expected);
}

#[tokio::test]
async fn telnet_auto_login_preserves_fragmented_prompts_and_reply_charset_on_tcp() {
    for (first, second) in CHARSETS {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let session = TelnetTransport::connect(TelnetConfig {
            hostname: "127.0.0.1".into(),
            port: listener.local_addr().unwrap().port(),
            username: Some(USERNAME.into()),
            password: Some(PASSWORD.into()),
            terminal_charset: Some(first.into()),
            ..TelnetConfig::default()
        }).await.unwrap();
        let (mut peer, _) = listener.accept().await.unwrap();
        let events = session.events();
        let mut negotiation = [0; 9];
        assert!(
            tokio::time::timeout(QUIET, peer.read_u8()).await.is_err(),
            "lazy IAC must not send negotiation before peer speaks IAC"
        );
        peer.write_all(&[IAC, 241]).await.unwrap(); // IAC NOP activates Telnet protocol
        tokio::time::timeout(DEADLINE, peer.read_exact(&mut negotiation)).await.unwrap().unwrap();
        assert_eq!(negotiation, [IAC, DO, OPT_SGA, IAC, WILL, OPT_TTYPE, IAC, WILL, OPT_NAWS]);
        session.write_classified(b"probe".as_slice().into()).await.unwrap();
        let mut command = [0; 5];
        tokio::time::timeout(DEADLINE, peer.read_exact(&mut command)).await.unwrap().unwrap();
        assert_eq!(&command, b"probe");

        for (prompt, prefix, credential, charset) in [
            ("用户名：", "用户", USERNAME, first),
            ("\r\n密码：", "\r\n密", PASSWORD, second),
        ] {
            if charset != first {
                session.set_text_encoding(charset);
            }
            let (head, tail) = split_prompt(prompt, prefix, charset);
            peer.write_all(&head).await.unwrap();
            assert_output(&events, &head).await;
            assert!(tokio::time::timeout(QUIET, peer.read_u8()).await.is_err());
            peer.write_all(&tail).await.unwrap();
            assert_output(&events, &tail).await;
            let expected = bytes(&format!("{credential}\r\n"), charset);
            let mut reply = vec![0; expected.len()];
            tokio::time::timeout(DEADLINE, peer.read_exact(&mut reply)).await.unwrap().unwrap();
            assert_eq!(reply, expected, "{charset} response to {prompt}");
        }
        session.close().await.unwrap();
    }
}

#[tokio::test]
async fn telnet_raw_tcp_auto_login_operates_without_iac_and_passes_0xff_unescaped() {
    let sjis_user = "テスト";
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let session = TelnetTransport::connect(TelnetConfig {
        hostname: "127.0.0.1".into(),
        port: listener.local_addr().unwrap().port(),
        username: Some(sjis_user.into()),
        password: Some(PASSWORD.into()),
        terminal_charset: Some("Shift_JIS".into()),
        ..TelnetConfig::default()
    })
    .await
    .unwrap();
    let (mut peer, _) = listener.accept().await.unwrap();
    let events = session.events();

    assert!(
        tokio::time::timeout(QUIET, peer.read_u8()).await.is_err(),
        "raw TCP mode must not send Telnet IAC bytes before peer sends 0xFF"
    );

    peer.write_all(b"login: ").await.unwrap();
    assert_output(&events, b"login: ").await;
    let expected_user = encoding_rs::SHIFT_JIS.encode(&format!("{sjis_user}\r\n")).0.into_owned();
    let mut user_reply = vec![0; expected_user.len()];
    tokio::time::timeout(DEADLINE, peer.read_exact(&mut user_reply)).await.unwrap().unwrap();
    assert_eq!(user_reply, expected_user);

    // Raw 0xFF byte from user input passes unescaped when Telnet IAC stays inactive.
    session.write(bytes::Bytes::from_static(&[0x01, 0xff, 0x02])).await.unwrap();
    let mut raw = [0u8; 3];
    tokio::time::timeout(DEADLINE, peer.read_exact(&mut raw)).await.unwrap().unwrap();
    assert_eq!(raw, [0x01, 0xff, 0x02]);
    assert!(!session.is_protocol_active());
    session.close().await.unwrap();
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test]
async fn serial_auto_login_preserves_fragmented_prompts_and_reply_charset_on_pty() {
    use netcatty_transport::serial::SerialTransport;
    use netcatty_transport::types::SerialConfig;
    use std::io::{Read, Write};

    for (first, second) in CHARSETS {
        let pair = portable_pty::native_pty_system().openpty(portable_pty::PtySize {
            rows: 24, cols: 80, pixel_width: 0, pixel_height: 0,
        }).unwrap();
        let session = SerialTransport::open(SerialConfig {
            port_name: pair.master.tty_name().unwrap().to_str().unwrap().into(),
            // Darwin PTYs do not implement the serial baud-rate ioctl.
            #[cfg(target_os = "macos")]
            baud_rate: 0,
            auto_login_username: Some(USERNAME.into()),
            auto_login_password: Some(PASSWORD.into()),
            terminal_charset: Some(first.into()),
            ..SerialConfig::default()
        }).unwrap();
        let events = session.events();
        let mut writer = pair.master.take_writer().unwrap();
        let mut reader = pair.master.try_clone_reader().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let reader_task = std::thread::spawn(move || {
            let mut data = [0; 128];
            while let Ok(n) = reader.read(&mut data) {
                if n == 0 || tx.send(data[..n].to_vec()).is_err() { break; }
            }
        });
        let read_reply = |len| {
            let deadline = std::time::Instant::now() + DEADLINE;
            let mut reply = Vec::new();
            while reply.len() < len {
                reply.extend(rx.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())).unwrap());
            }
            reply
        };
        session.write_classified(b"probe".as_slice().into()).await.unwrap();
        assert_eq!(read_reply(5), b"probe");

        for (prompt, prefix, credential, charset) in [
            ("用户名：", "用户", USERNAME, first),
            ("\r\n密码：", "\r\n密", PASSWORD, second),
        ] {
            if charset != first {
                session.set_text_encoding(charset);
            }
            let (head, tail) = split_prompt(prompt, prefix, charset);
            writer.write_all(&head).unwrap();
            assert_output(&events, &head).await;
            assert_eq!(rx.recv_timeout(QUIET), Err(std::sync::mpsc::RecvTimeoutError::Timeout));
            writer.write_all(&tail).unwrap();
            assert_output(&events, &tail).await;
            let expected = bytes(&format!("{credential}\r"), charset);
            assert_eq!(read_reply(expected.len()), expected, "{charset} response to {prompt}");
        }
        session.close().await.unwrap();
        drop(session);
        drop(writer);
        drop(pair);
        reader_task.join().unwrap();
    }
}
