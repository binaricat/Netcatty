//! A Windows serial pipe carries bytes without hardware framing. Keep its
//! asynchronous handles alive only while this transport owns the tab lease.
use super::*;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

impl SerialTransport {
    pub(super) fn open_pipe<S>(
        stream: S,
        config: SerialConfig,
        lease: Option<tokio::sync::OwnedMutexGuard<()>>,
        raw_output: bool,
    ) -> Self
    where
        S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    {
        let (events_tx, events_rx) = async_channel::bounded(512);
        let (outbound, writes) = async_channel::bounded::<Bytes>(128);
        let writer = SerialWriter::Pipe(outbound);
        let closed = Arc::new(AtomicBool::new(false));
        let binary_transfer = Arc::new(AtomicBool::new(false));
        let auto_login = Arc::new(Mutex::new(EncodedAutoLogin::new(
            config.auto_login_username,
            config.auto_login_password,
            config.terminal_charset.as_deref(),
        )));
        let _ = events_tx.try_send(TransportEvent::Status(SessionStatus::Connected));
        let login = auto_login.clone();
        let binary = binary_transfer.clone();
        let events = events_tx.clone();
        let stopped = closed.clone();
        let replies = writer.clone();
        let convert_lf = config.convert_lf_to_crlf;
        tokio::spawn(async move {
            let _lease = lease;
            let (mut input, mut output) = tokio::io::split(stream);
            let read = async {
                let mut buf = [0; 4096];
                let mut prev_cr = false;
                loop {
                    let n = if login.lock().detector.has_unsent_credentials() {
                        match tokio::time::timeout(Duration::from_millis(50), input.read(&mut buf))
                            .await
                        {
                            Ok(result) => result?,
                            Err(_) => {
                                login.lock().detector.serial_tick();
                                continue;
                            }
                        }
                    } else {
                        input.read(&mut buf).await?
                    };
                    if n == 0 {
                        return Ok::<_, std::io::Error>(());
                    }
                    let bytes = Bytes::copy_from_slice(&buf[..n]);
                    let event = if raw_output || binary.load(Ordering::Acquire) {
                        TransportEvent::FileTransferOutput(bytes)
                    } else {
                        handle_login_output(&bytes, &login, &replies);
                        TransportEvent::Output(if convert_lf {
                            normalize_serial_lf_to_crlf(&bytes, &mut prev_cr)
                        } else {
                            bytes
                        })
                    };
                    if events.send(event).await.is_err() {
                        return Ok(());
                    }
                }
            };
            let write = async {
                while let Ok(bytes) = writes.recv().await {
                    output.write_all(&bytes).await?;
                    output.flush().await?;
                }
                Ok::<_, std::io::Error>(())
            };
            let result = tokio::select! {
                biased;
                _ = events.closed() => return,
                result = read => result,
                result = write => result,
            };
            stopped.store(true, Ordering::Release);
            let exit = i32::from(result.is_err());
            if let Err(error) = result {
                let _ = events.send(TransportEvent::Error(error.to_string())).await;
            }
            let _ = events
                .send(TransportEvent::Exited(
                    netcatty_domain::session_exit::SessionExit::Exited(Some(exit)),
                ))
                .await;
            let _ = events
                .send(TransportEvent::Status(SessionStatus::Disconnected))
                .await;
        });
        Self {
            auto_login,
            session_id: config.session_id,
            events_rx,
            events_tx,
            writer,
            local_echo: config.local_echo && config.line_mode != Some(true),
            convert_lf_to_crlf: convert_lf,
            display_prev_cr: Mutex::new(false),
            binary_transfer,
            line_delay_ms: config.line_delay_ms,
            closed,
            paste_interrupt: tokio::sync::watch::channel(0).0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn duplex_pipe_preserves_bytes_and_close_releases_the_open_lease() {
        let lock = Arc::new(tokio::sync::Mutex::new(()));
        let lease = lock.clone().lock_owned().await;
        let (mut peer, client) = tokio::io::duplex(64);
        let transport = SerialTransport::open_pipe(client, Default::default(), Some(lease), true);
        let events = transport.events();
        assert!(matches!(
            events.recv().await,
            Ok(TransportEvent::Status(SessionStatus::Connected))
        ));
        peer.write_all(&[0, 10, 255]).await.unwrap();
        assert!(
            matches!(events.recv().await,Ok(TransportEvent::FileTransferOutput(b)) if b.as_ref()==[0,10,255])
        );
        transport.write(Bytes::from_static(b"test")).await.unwrap();
        let mut buf = [0; 4];
        peer.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"test");
        transport.close().await.unwrap();
        let _guard = tokio::time::timeout(Duration::from_secs(1), lock.lock())
            .await
            .unwrap();
        assert_eq!(peer.read(&mut buf).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn interrupt_aborts_paced_line_delay_write_immediately() {
        let (mut peer, client) = tokio::io::duplex(256);
        let cfg = SerialConfig {
            line_delay_ms: 5_000,
            ..Default::default()
        };
        let transport = Arc::new(SerialTransport::open_pipe(client, cfg, None, true));
        let writer = Arc::clone(&transport);
        let paste = tokio::spawn(async move {
            writer
                .write(Bytes::from_static(b"line1\nline2\nline3\n"))
                .await
        });

        // Wait until first line arrives on the peer.
        let mut first = [0u8; 6];
        tokio::time::timeout(Duration::from_secs(2), peer.read_exact(&mut first))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&first, b"line1\n");

        // Interrupt mid-paste: paste must finish well before the 5s delay and emit 0x03 without line2.
        let started = std::time::Instant::now();
        transport.interrupt().await.unwrap();
        tokio::time::timeout(Duration::from_secs(1), paste)
            .await
            .expect("paced paste aborted promptly")
            .unwrap()
            .unwrap();
        assert!(started.elapsed() < Duration::from_secs(1));

        let mut ctrl_c = [0u8; 1];
        tokio::time::timeout(Duration::from_secs(1), peer.read_exact(&mut ctrl_c))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(ctrl_c, [0x03]);
        transport.close().await.unwrap();
    }
}
