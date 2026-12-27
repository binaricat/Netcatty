//! Per-connection async actor for a plugin byte stream.
//! Owns the underlying TCP/SSH/TLS transport, enforces credit-based backpressure,
//! byte budgets, idle/lifetime timeouts, and supports in-band STARTTLS (`upgradeTls`).

use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;
use tokio_rustls::client::TlsStream;
use tokio_util::sync::CancellationToken;

use super::tls::{TlsConnectOptions, TlsUpgradeResult, connect_tls};

pub enum RawStream {
    Tcp(TcpStream),
    Ssh {
        stream: russh::ChannelStream<russh::client::Msg>,
        _lease: Option<Box<dyn std::any::Any + Send>>,
    },
}

impl AsyncRead for RawStream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Tcp(s) => Pin::new(s).poll_read(cx, buf),
            Self::Ssh { stream, .. } => Pin::new(stream).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for RawStream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        match self.get_mut() {
            Self::Tcp(s) => Pin::new(s).poll_write(cx, buf),
            Self::Ssh { stream, .. } => Pin::new(stream).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Tcp(s) => Pin::new(s).poll_flush(cx),
            Self::Ssh { stream, .. } => Pin::new(stream).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Tcp(s) => Pin::new(s).poll_shutdown(cx),
            Self::Ssh { stream, .. } => Pin::new(stream).poll_shutdown(cx),
        }
    }
}

pub enum ActiveStream {
    Plain(RawStream),
    Tls(Box<TlsStream<RawStream>>),
}

impl AsyncRead for ActiveStream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Plain(s) => Pin::new(s).poll_read(cx, buf),
            Self::Tls(s) => Pin::new(s.as_mut()).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for ActiveStream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        match self.get_mut() {
            Self::Plain(s) => Pin::new(s).poll_write(cx, buf),
            Self::Tls(s) => Pin::new(s.as_mut()).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Plain(s) => Pin::new(s).poll_flush(cx),
            Self::Tls(s) => Pin::new(s.as_mut()).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Plain(s) => Pin::new(s).poll_shutdown(cx),
            Self::Tls(s) => Pin::new(s.as_mut()).poll_shutdown(cx),
        }
    }
}

pub enum StreamCommand {
    Read(oneshot::Sender<Result<Option<Vec<u8>>, &'static str>>),
    Write(Vec<u8>, oneshot::Sender<Result<(), &'static str>>),
    EndWrite(oneshot::Sender<Result<(), &'static str>>),
    UpgradeTls(
        TlsConnectOptions,
        oneshot::Sender<Result<TlsUpgradeResult, &'static str>>,
    ),
    Close,
}

#[derive(Debug, Clone, Copy)]
pub struct ActorConfig {
    pub chunk_bytes: usize,
    pub connection_bytes: u64,
    pub connect_timeout: Duration,
    pub idle_timeout: Duration,
    pub lifetime_timeout: Duration,
}

pub fn spawn_stream_actor(
    stream: ActiveStream,
    default_host: String,
    config: ActorConfig,
    cancel: CancellationToken,
    on_exit: Box<dyn FnOnce() + Send>,
) -> mpsc::Sender<StreamCommand> {
    // Bounded channel provides natural write backpressure (max ~4 * 64 KiB in flight).
    let (tx, rx) = mpsc::channel(8);
    tokio::spawn(run_stream_actor(
        stream,
        default_host,
        config,
        cancel,
        rx,
        on_exit,
    ));
    tx
}

async fn run_stream_actor(
    stream: ActiveStream,
    default_host: String,
    config: ActorConfig,
    cancel: CancellationToken,
    mut rx: mpsc::Receiver<StreamCommand>,
    on_exit: Box<dyn FnOnce() + Send>,
) {
    struct ExitGuard(Option<Box<dyn FnOnce() + Send>>);
    impl Drop for ExitGuard {
        fn drop(&mut self) {
            if let Some(f) = self.0.take() {
                f();
            }
        }
    }
    let _exit = ExitGuard(Some(on_exit));

    let (mut read_half, mut write_half) = tokio::io::split(stream);
    let mut read_buf = vec![0u8; config.chunk_bytes];
    let mut pending_read: Option<oneshot::Sender<Result<Option<Vec<u8>>, &'static str>>> = None;
    let mut eof = false;
    let mut total_bytes: u64 = 0;

    let lifetime_deadline = Instant::now() + config.lifetime_timeout;
    let mut idle_deadline = Instant::now() + config.idle_timeout;

    loop {
        let idle_sleep = tokio::time::sleep_until(idle_deadline);
        let lifetime_sleep = tokio::time::sleep_until(lifetime_deadline);
        tokio::pin!(idle_sleep);
        tokio::pin!(lifetime_sleep);

        tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                if let Some(reply) = pending_read.take() {
                    let _ = reply.send(Err("Byte stream closed"));
                }
                break;
            }
            _ = &mut lifetime_sleep => {
                if let Some(reply) = pending_read.take() {
                    let _ = reply.send(Err("Byte stream lifetime exceeded"));
                }
                break;
            }
            _ = &mut idle_sleep => {
                if let Some(reply) = pending_read.take() {
                    let _ = reply.send(Err("Byte stream idle timeout"));
                }
                break;
            }
            read_res = read_half.read(&mut read_buf), if pending_read.is_some() && !eof => {
                let reply = pending_read.take().unwrap();
                match read_res {
                    Ok(0) => {
                        eof = true;
                        let _ = reply.send(Ok(None));
                    }
                    Ok(n) => {
                        idle_deadline = Instant::now() + config.idle_timeout;
                        total_bytes = total_bytes.saturating_add(n as u64);
                        if total_bytes > config.connection_bytes {
                            let _ = reply.send(Err("Byte stream byte limit exceeded"));
                            break;
                        }
                        let _ = reply.send(Ok(Some(read_buf[..n].to_vec())));
                    }
                    Err(_) => {
                        let _ = reply.send(Err("Byte stream transport failed"));
                        break;
                    }
                }
            }
            cmd = rx.recv() => {
                let Some(cmd) = cmd else {
                    break;
                };
                match cmd {
                    StreamCommand::Read(reply) => {
                        if pending_read.is_some() {
                            let _ = reply.send(Err("Byte stream has a pending read"));
                        } else if eof {
                            let _ = reply.send(Ok(None));
                        } else {
                            pending_read = Some(reply);
                        }
                    }
                    StreamCommand::Write(data, reply) => {
                        if data.is_empty() || data.len() > config.chunk_bytes {
                            let _ = reply.send(Err("Byte stream chunk size is invalid"));
                            continue;
                        }
                        total_bytes = total_bytes.saturating_add(data.len() as u64);
                        if total_bytes > config.connection_bytes {
                            let _ = reply.send(Err("Byte stream byte limit exceeded"));
                            break;
                        }
                        idle_deadline = Instant::now() + config.idle_timeout;
                        let write_fut = async {
                            write_half.write_all(&data).await?;
                            write_half.flush().await
                        };
                        let write_res = tokio::select! {
                            biased;
                            _ = cancel.cancelled() => {
                                let _ = reply.send(Err("Byte stream closed"));
                                break;
                            }
                            _ = tokio::time::sleep_until(idle_deadline) => {
                                let _ = reply.send(Err("Byte stream idle timeout"));
                                break;
                            }
                            res = write_fut => res,
                        };
                        match write_res {
                            Ok(()) => {
                                let _ = reply.send(Ok(()));
                            }
                            Err(_) => {
                                let _ = reply.send(Err("Byte stream transport failed"));
                                break;
                            }
                        }
                    }
                    StreamCommand::EndWrite(reply) => {
                        idle_deadline = Instant::now() + config.idle_timeout;
                        let res = tokio::select! {
                            biased;
                            _ = cancel.cancelled() => Err("Byte stream closed"),
                            r = write_half.shutdown() => r.map_err(|_| "Byte stream transport failed"),
                        };
                        let _ = reply.send(res);
                    }
                    StreamCommand::UpgradeTls(opts, reply) => {
                        let active = read_half.unsplit(write_half);
                        match active {
                            ActiveStream::Tls(tls) => {
                                let (r, w) = tokio::io::split(ActiveStream::Tls(tls));
                                read_half = r;
                                write_half = w;
                                let _ = reply.send(Err("Byte stream is already encrypted with TLS"));
                            }
                            ActiveStream::Plain(raw) => {
                                let handshake = tokio::select! {
                                    biased;
                                    _ = cancel.cancelled() => Err("Byte stream TLS upgrade cancelled"),
                                    res = tokio::time::timeout(
                                        config.connect_timeout,
                                        connect_tls(raw, &default_host, &opts),
                                    ) => match res {
                                        Ok(inner) => inner,
                                        Err(_) => Err("Byte stream TLS upgrade timeout"),
                                    }
                                };
                                match handshake {
                                    Ok((tls_stream, info)) => {
                                        let (r, w) =
                                            tokio::io::split(ActiveStream::Tls(Box::new(tls_stream)));
                                        read_half = r;
                                        write_half = w;
                                        idle_deadline = Instant::now() + config.idle_timeout;
                                        let _ = reply.send(Ok(info));
                                    }
                                    Err(err) => {
                                        let _ = reply.send(Err(err));
                                        if let Some(p) = pending_read.take() {
                                            let _ = p.send(Err(err));
                                        }
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    StreamCommand::Close => {
                        if let Some(reply) = pending_read.take() {
                            let _ = reply.send(Err("Byte stream closed"));
                        }
                        let _ = write_half.shutdown().await;
                        break;
                    }
                }
            }
        }
    }
    cancel.cancel();
}
