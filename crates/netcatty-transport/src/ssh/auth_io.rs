//! russh waits for the local keyboard-interactive reply inside its packet reader.
//! During that wait alone, retain any encrypted bytes in order and watch for EOF.
use super::{BoxedStream, Mutex};
use std::{
    collections::VecDeque,
    future::{poll_fn, Future},
    io,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::oneshot;

#[derive(Clone)]
pub(super) struct AuthIo(Arc<Mutex<StreamState>>);

struct StreamState {
    stream: BoxedStream,
    handshake: Option<oneshot::Receiver<()>>,
    pending: VecDeque<u8>,
    ended: bool,
    error: Option<io::Error>,
}

impl AuthIo {
    /// russh starts its own protocol reader after the SSH banner. If the
    /// caller abandons connect_stream during key exchange, wake that reader
    /// and let it release the socket even when the peer never responds.
    pub fn new(stream: BoxedStream) -> (Self, oneshot::Sender<()>) {
        let (ready, handshake) = oneshot::channel();
        let io = Self(Arc::new(Mutex::new(StreamState {
            stream,
            handshake: Some(handshake),
            pending: VecDeque::new(),
            ended: false,
            error: None,
        })));
        (io, ready)
    }

    pub async fn closed_during_challenge(&self) {
        const MAX_PENDING: usize = 64 * 1024;
        poll_fn(|cx| {
            let mut inner = self.0.lock();
            while !inner.ended {
                let room = MAX_PENDING - inner.pending.len();
                if room == 0 {
                    return Poll::Pending;
                }
                let mut bytes = [0; 4096];
                let mut buf = ReadBuf::new(&mut bytes[..room.min(4096)]);
                match Pin::new(&mut inner.stream).poll_read(cx, &mut buf) {
                    Poll::Pending => return Poll::Pending,
                    Poll::Ready(Ok(())) if !buf.filled().is_empty() => {
                        inner.pending.extend(buf.filled())
                    }
                    Poll::Ready(result) => {
                        inner.ended = true;
                        inner.error = result.err();
                    }
                }
            }
            Poll::Ready(())
        })
        .await
    }
}

impl AsyncRead for AuthIo {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let mut inner = self.0.lock();
        if let Some(handshake) = &mut inner.handshake {
            if let Poll::Ready(result) = Pin::new(handshake).poll(cx) {
                inner.handshake = None;
                if result.is_err() {
                    inner.ended = true;
                    return Poll::Ready(Ok(()));
                }
            }
        }
        if !inner.pending.is_empty() {
            let count = inner.pending.len().min(buf.remaining());
            let (first, second) = inner.pending.as_slices();
            let first_count = first.len().min(count);
            buf.put_slice(&first[..first_count]);
            buf.put_slice(&second[..count - first_count]);
            inner.pending.drain(..count);
            return Poll::Ready(Ok(()));
        }
        if inner.ended {
            return Poll::Ready(inner.error.take().map_or(Ok(()), Err));
        }
        Pin::new(&mut inner.stream).poll_read(cx, buf)
    }
}

impl AsyncWrite for AuthIo {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let mut inner = self.0.lock();
        // Once the challenge monitor observed EOF the empty local reply is
        // only a wake-up for russh to parse a buffered disconnect packet.
        if inner.ended {
            return Poll::Ready(Ok(bytes.len()));
        }
        Pin::new(&mut inner.stream).poll_write(cx, bytes)
    }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let mut inner = self.0.lock();
        if inner.ended {
            return Poll::Ready(Ok(()));
        }
        Pin::new(&mut inner.stream).poll_flush(cx)
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0.lock().stream).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{duplex, AsyncReadExt, AsyncWriteExt};
    use tokio::time::{timeout, Duration};

    #[tokio::test]
    async fn challenge_monitor_preserves_order_when_the_user_replies_or_the_peer_closes() {
        let (client, mut server) = duplex(256);
        let (mut connection, ready) = AuthIo::new(Box::new(client));
        ready.send(()).unwrap();
        server.write_all(b"first").await.unwrap();
        assert!(timeout(
            Duration::from_millis(10),
            connection.closed_during_challenge()
        )
        .await
        .is_err());
        server.write_all(b"second").await.unwrap();
        let mut received = [0; 11];
        connection.read_exact(&mut received).await.unwrap();
        assert_eq!(&received, b"firstsecond");
        connection.write_all(b"ordinary reply").await.unwrap();
        let mut ordinary = [0; 14];
        server.read_exact(&mut ordinary).await.unwrap();
        assert_eq!(&ordinary, b"ordinary reply");

        server.write_all(b"disconnect packet").await.unwrap();
        server.shutdown().await.unwrap();
        timeout(Duration::from_secs(1), connection.closed_during_challenge())
            .await
            .unwrap();
        connection.write_all(b"local reader wake-up").await.unwrap();
        connection.shutdown().await.unwrap();
        let mut final_packet = Vec::new();
        connection.read_to_end(&mut final_packet).await.unwrap();
        assert_eq!(final_packet, b"disconnect packet");
        let mut after_eof = Vec::new();
        server.read_to_end(&mut after_eof).await.unwrap();
        assert!(after_eof.is_empty());
    }
}
