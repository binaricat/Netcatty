use super::*;

#[test]
fn list_serial_port_infos_runs_cleanly() {
    let ports = list_serial_port_infos().expect("serial port enumeration should not fail");
    for p in &ports {
        assert!(!p.port_name.is_empty());
        assert!(!p.friendly_label.is_empty());
    }
}

#[test]
fn serial_cjk_byte_oriented_backspace() {
    // '中' is 3 UTF-8 bytes; 'a' is 1 byte.
    assert_eq!(encode_serial_backspace('中', true), vec![0x7f, 0x7f, 0x7f]);
    assert_eq!(encode_serial_backspace('中', false), vec![0x7f]);
    assert_eq!(encode_serial_backspace('a', true), vec![0x7f]);
}

#[test]
fn serial_auto_login_stays_armed_across_wake_cr() {
    let mut auto = TelnetAutoLogin::new(Some("admin".into()), Some("secret".into()));
    assert!(!auto.handle_user_input("\r"));
    assert!(!auto.is_disabled());
    assert_eq!(auto.feed_serial(b"\r\nrouter login: "), Some(b"admin\r".to_vec()));
    assert_eq!(auto.feed_serial(b"\r\nPassword: "), Some(b"secret\r".to_vec()));
    assert!(!auto.is_completed());
    assert_eq!(auto.feed_serial(b"\r\nrouter> "), None);
    assert!(auto.is_completed());
}

#[test]
fn password_prompt_matches_english_chinese_kylin() {
    assert!(is_password_prompt("Password:"));
    assert!(is_password_prompt("Password: "));
    assert!(is_password_prompt("root@host's password:"));
    assert!(is_password_prompt("请输入密码："));
    assert!(is_password_prompt("密码："));
    assert!(is_password_prompt("[sudo] password for user:"));
    assert!(!is_password_prompt("user@host:~$ "));
}

#[test]
fn ymodem_replays_file_header_and_keeps_packet_retry_budget_separate() {
    let mut sender = YmodemSender::new("boot.bin", vec![2, 5]);
    let header = sender.on_control_byte(YMODEM_CRC_REQ).unwrap().unwrap();
    assert!(sender.on_control_byte(YMODEM_ACK).unwrap().is_none());
    assert_eq!(sender.on_control_byte(YMODEM_NAK).unwrap(), Some(header.clone()));
    for _ in 0..9 {
        assert_eq!(sender.on_control_byte(YMODEM_NAK).unwrap(), Some(header.clone()));
    }
    assert!(sender.on_control_byte(YMODEM_ACK).unwrap().is_none());
    let data = sender.on_control_byte(YMODEM_CRC_REQ).unwrap().unwrap();
    assert_eq!(data[1], 1);
    for _ in 0..9 {
        assert_eq!(sender.on_control_byte(YMODEM_NAK).unwrap(), Some(data.clone()));
    }
    assert!(sender.on_control_byte(YMODEM_NAK).is_err());
    assert_eq!(sender.phase(), YmodemSenderPhase::Aborted);

    let mut sender = YmodemSender::new("boot.bin", vec![]);
    sender.on_control_byte(YMODEM_CRC_REQ).unwrap();
    for _ in 0..10 {
        sender.on_control_byte(YMODEM_ACK).unwrap();
        sender.on_control_byte(YMODEM_NAK).unwrap();
    }
    assert!(sender.on_control_byte(YMODEM_ACK).is_err());
    assert_eq!(sender.phase(), YmodemSenderPhase::Aborted);
}

#[test]
fn ymodem_full_transfer_state_machine() {
    let payload = b"Hello Netcatty YMODEM transfer test!".to_vec();
    let mut sender = YmodemSender::new("firmware.bin", payload.clone());

    let header = sender.on_control_byte(YMODEM_CRC_REQ).unwrap().unwrap();
    let (seq0, hbytes) = verify_ymodem_packet(&header).unwrap();
    assert_eq!(seq0, 0);
    assert!(hbytes.starts_with(b"firmware.bin\0"));

    assert!(sender.on_control_byte(YMODEM_ACK).unwrap().is_none());
    let data_pkt = sender.on_control_byte(YMODEM_CRC_REQ).unwrap().unwrap();
    let (seq1, dbytes) = verify_ymodem_packet(&data_pkt).unwrap();
    assert_eq!(seq1, 1);
    assert_eq!(&dbytes[..payload.len()], &payload[..]);

    let eot1 = sender.on_control_byte(YMODEM_ACK).unwrap().unwrap();
    assert_eq!(eot1, vec![YMODEM_EOT]);
    let eot2 = sender.on_control_byte(YMODEM_NAK).unwrap().unwrap();
    assert_eq!(eot2, vec![YMODEM_EOT]);
    assert!(sender.on_control_byte(YMODEM_ACK).unwrap().is_none());

    let batch_end = sender.on_control_byte(YMODEM_CRC_REQ).unwrap().unwrap();
    let (seq_end, end_bytes) = verify_ymodem_packet(&batch_end).unwrap();
    assert_eq!(seq_end, 0);
    assert!(end_bytes.iter().all(|&b| b == 0));

    assert!(sender.on_control_byte(YMODEM_ACK).unwrap().is_none());
    assert_eq!(sender.phase(), YmodemSenderPhase::Completed);
    assert_eq!(sender.bytes_sent(), payload.len());
}

#[test]
fn normalize_serial_lf_to_crlf_handles_lone_lf_and_split_crlf() {
    let mut prev_cr = false;
    assert_eq!(
        normalize_serial_lf_to_crlf(b"a\nb\r\nc\n", &mut prev_cr).as_ref(),
        b"a\r\nb\r\nc\r\n"
    );
    assert!(!prev_cr);

    // CRLF split across two read chunks must not turn into \r\r\n.
    assert_eq!(
        normalize_serial_lf_to_crlf(b"first\r", &mut prev_cr).as_ref(),
        b"first\r"
    );
    assert!(prev_cr);
    assert_eq!(
        normalize_serial_lf_to_crlf(b"\nsecond\n", &mut prev_cr).as_ref(),
        b"\nsecond\r\n"
    );
    assert!(!prev_cr);
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn serial_transport_convert_lf_to_crlf_prevents_staircase_and_respects_toggle() {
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
        convert_lf_to_crlf: true,
        ..SerialConfig::default()
    })
    .unwrap();
    let events = transport.events();
    let mut writer = pair.master.take_writer().unwrap();
    writer.write_all(b"line1\nline2\r\nline3\n").unwrap();
    writer.flush().unwrap();

    let received = tokio::time::timeout(Duration::from_secs(3), async {
        let mut out = Vec::new();
        while !out.windows(b"line3\r\n".len()).any(|w| w == b"line3\r\n") {
            if let TransportEvent::Output(bytes) = events.recv().await.unwrap() {
                out.extend_from_slice(&bytes);
            }
        }
        out
    })
    .await
    .unwrap();
    assert_eq!(received, b"line1\r\nline2\r\nline3\r\n");

    // Binary FileTransferOutput must stay untouched even when convert_lf_to_crlf is true.
    transport.set_file_transfer_active(true);
    writer.write_all(b"bin\nraw").unwrap();
    writer.flush().unwrap();
    let raw = tokio::time::timeout(Duration::from_secs(3), async {
        let mut out = Vec::new();
        while out.len() < 7 {
            if let TransportEvent::FileTransferOutput(bytes) = events.recv().await.unwrap() {
                out.extend_from_slice(&bytes);
            }
        }
        out
    })
    .await
    .unwrap();
    assert_eq!(raw, b"bin\nraw");

    transport.close().await.unwrap();
    drop(transport);
    drop(writer);
    drop(pair);

    // Also verify convert_lf_to_crlf: false passes lone \n verbatim.
    let pair2 = portable_pty::native_pty_system()
        .openpty(portable_pty::PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })
        .unwrap();
    let transport2 = SerialTransport::open(SerialConfig {
        port_name: pair2.master.tty_name().unwrap().to_str().unwrap().into(),
        convert_lf_to_crlf: false,
        ..SerialConfig::default()
    })
    .unwrap();
    let events2 = transport2.events();
    let mut writer2 = pair2.master.take_writer().unwrap();
    writer2.write_all(b"alpha\nbeta").unwrap();
    writer2.flush().unwrap();
    let raw2 = tokio::time::timeout(Duration::from_secs(3), async {
        let mut out = Vec::new();
        while out.len() < 10 {
            if let TransportEvent::Output(bytes) = events2.recv().await.unwrap() {
                out.extend_from_slice(&bytes);
            }
        }
        out
    })
    .await
    .unwrap();
    assert_eq!(raw2, b"alpha\nbeta");
    transport2.close().await.unwrap();
    drop(transport2);
    drop(writer2);
    drop(pair2);
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn dropping_idle_serial_transport_releases_open_lease_without_explicit_close() {
    let pair = portable_pty::native_pty_system()
        .openpty(portable_pty::PtySize::default())
        .unwrap();
    let lock = Arc::new(tokio::sync::Mutex::new(()));
    let transport = SerialTransport::open_with_raw_output(
        SerialConfig {
            port_name: pair.master.tty_name().unwrap().to_str().unwrap().into(),
            ..Default::default()
        },
        Some(lock.clone().lock_owned().await),
    )
    .unwrap();
    let events = transport.events();
    drop(transport);
    let _lease = tokio::time::timeout(Duration::from_secs(2), lock.lock())
        .await
        .expect("idle reader retained serial handles");
    assert!(events.is_closed());
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn serial_config_defaults_and_raw_output_display_normalizes_split_crlf() {
    assert!(SerialConfig::default().convert_lf_to_crlf);
    let parsed: SerialConfig = serde_json::from_str(
        r#"{
            "sessionId": "s1",
            "portName": "/dev/ttyS0",
            "baudRate": 115200,
            "dataBits": 8,
            "parity": "none",
            "stopBits": "One",
            "flowControl": "none",
            "localEcho": false,
            "byteOrientedBackspace": false,
            "autoLoginUsername": null,
            "autoLoginPassword": null,
            "lineDelayMs": 0
        }"#,
    )
    .unwrap();
    assert!(parsed.convert_lf_to_crlf);

    let pair = portable_pty::native_pty_system()
        .openpty(portable_pty::PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })
        .unwrap();
    let transport = SerialTransport::open_with_raw_output(
        SerialConfig {
            port_name: pair.master.tty_name().unwrap().to_str().unwrap().into(),
            ..SerialConfig::default()
        },
        None,
    )
    .unwrap();
    let p1 = transport.file_transfer_display_output(Bytes::from_static(b"head\r"));
    let p2 = transport.file_transfer_display_output(Bytes::from_static(b"\nmid\n"));
    assert_eq!(p1.as_ref(), b"head\r");
    assert_eq!(p2.as_ref(), b"\nmid\r\n");
    transport.close().await.unwrap();
    drop(transport);
    drop(pair);
}
