use super::*;
use std::{
    future::Future,
    pin::Pin,
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio_util::sync::WaitForCancellationFutureOwned;

pub(super) struct Device {
    pub rx: mpsc::Receiver<io::Result<Vec<u8>>>,
    pub caps: DeviceCapabilities,
    pub core: Arc<Engine>,
}
impl tokio_smoltcp::device::AsyncDevice for Device {
    fn capabilities(&self) -> &DeviceCapabilities {
        &self.caps
    }
}
impl futures::Stream for Device {
    type Item = io::Result<Vec<u8>>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.rx.poll_recv(cx)
    }
}
impl futures::Sink<Vec<u8>> for Device {
    type Error = io::Error;
    fn poll_ready(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn start_send(self: Pin<&mut Self>, packet: Vec<u8>) -> io::Result<()> {
        // Core may drop a packet under pressure. TCP handles retransmission.
        self.core.send_packet(&packet);
        Ok(())
    }
    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_close(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

type Closed = Pin<Box<WaitForCancellationFutureOwned>>;

// Split readers and writers can have different wakers. Both must observe
// shutdown even when the network stops delivering packets entirely.
pub(crate) struct Stream {
    socket: tokio_smoltcp::TcpStream,
    read_closed: Closed,
    write_closed: Closed,
    _owner: Arc<Slot>,
}
impl Stream {
    pub(super) fn new(socket: tokio_smoltcp::TcpStream, owner: Arc<Slot>) -> Self {
        let closed = &owner.get().expect("connected tunnel").closed;
        Self {
            socket,
            read_closed: Box::pin(closed.clone().cancelled_owned()),
            write_closed: Box::pin(closed.clone().cancelled_owned()),
            _owner: owner,
        }
    }
    fn check(&mut self, cx: &mut Context<'_>, read: bool) -> io::Result<()> {
        let signal = if read {
            &mut self.read_closed
        } else {
            &mut self.write_closed
        };
        if self._owner.get().unwrap().closed.is_cancelled() || signal.as_mut().poll(cx).is_ready() {
            return Err(io::Error::new(
                io::ErrorKind::ConnectionReset,
                "OpenVPN tunnel closed",
            ));
        }
        Ok(())
    }
}
impl AsyncRead for Stream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        self.check(cx, true)?;
        Pin::new(&mut self.socket).poll_read(cx, buf)
    }
}
impl AsyncWrite for Stream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.check(cx, false)?;
        Pin::new(&mut self.socket).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.check(cx, false)?;
        Pin::new(&mut self.socket).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.check(cx, false)?;
        Pin::new(&mut self.socket).poll_shutdown(cx)
    }
}
