//! Remote (-R) clients belong to one listener attempt, even on a shared SSH session.
use super::{Arc, CancellationToken, Ordering, PortForwardRuntimeState, TcpStream, TunnelMetrics};
use crate::ssh::ForwardedTcpipHandler;
use tokio_util::task::TaskTracker;

pub(super) fn client_handler(
    host: String,
    port: u16,
    metrics: Arc<TunnelMetrics>,
    updates: async_channel::Sender<PortForwardRuntimeState>,
    cancel: CancellationToken,
) -> (ForwardedTcpipHandler, TaskTracker) {
    let clients = TaskTracker::new();
    let tracker = clients.clone();
    let handler: ForwardedTcpipHandler = Arc::new(move |channel, _, _, _, _| {
        let metrics = metrics.clone();
        let updates = updates.clone();
        let host = host.clone();
        let cancel = cancel.clone();
        tracker.spawn(async move {
            // The SSH handler may have cloned this callback before unregistering
            // it. Register the task first, then discard late channel accepts.
            if cancel.is_cancelled() {
                return;
            }
            metrics.active_connections.fetch_add(1, Ordering::Relaxed);
            let _ = updates.try_send(metrics.snapshot());

            let forward = async {
                let mut local = TcpStream::connect((host.as_str(), port)).await?;
                tokio::io::copy_bidirectional(&mut channel.into_stream(), &mut local).await
            };
            tokio::select! {
                biased;
                _ = cancel.cancelled() => {}
                result = forward => {
                    if let Ok((received, sent)) = result {
                        metrics.bytes_received.fetch_add(received, Ordering::Relaxed);
                        metrics.bytes_sent.fetch_add(sent, Ordering::Relaxed);
                    }
                }
            }
            metrics.active_connections.fetch_sub(1, Ordering::Relaxed);
            let _ = updates.try_send(metrics.snapshot());
        });
    });
    (handler, clients)
}
