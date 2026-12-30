use super::*;
use std::{sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    time::timeout,
};

struct Runtime {
    bindings: Arc<HostBindings>,
    token: String,
    stop: CancellationToken,
    _root: tempfile::TempDir,
}

impl Runtime {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let stop = CancellationToken::new();
        let bindings = Arc::new(HostBindings::load(root.path(), "test", stop.clone()));
        let token = bindings
            .select(&[("test".into(), "endpoint".into())], true)
            .unwrap()[0]
            .2
            .clone()
            .unwrap();
        Self {
            bindings,
            token,
            stop,
            _root: root,
        }
    }

    async fn start(&self, socket: &TcpListener) -> Pending {
        let bindings = self.bindings.clone();
        let token = self.token.clone();
        let port = socket.local_addr().unwrap().port();
        let cancel = CancellationToken::new();
        let child = cancel.clone();
        let task = tokio::spawn(async move {
            bindings
                .probe_host(&token, "127.0.0.1".into(), port, "vnc", 3000, &child)
                .await
        });
        let (peer, _) = timeout(Duration::from_secs(1), socket.accept())
            .await
            .unwrap()
            .unwrap();
        Pending { peer, task, cancel }
    }

    async fn refused(&self, socket: &TcpListener, reason: &str) {
        let result = self
            .bindings
            .probe_host(
                &self.token,
                "127.0.0.1".into(),
                socket.local_addr().unwrap().port(),
                "vnc",
                100,
                &CancellationToken::new(),
            )
            .await;
        assert_eq!(result.unwrap_err(), reason);
        assert!(timeout(Duration::from_millis(20), socket.accept())
            .await
            .is_err());
    }
}

struct Pending {
    peer: tokio::net::TcpStream,
    task: tokio::task::JoinHandle<Result<serde_json::Value, &'static str>>,
    cancel: CancellationToken,
}

impl Pending {
    async fn closed(mut self, reason: &str) {
        assert_eq!(
            timeout(Duration::from_secs(1), self.task)
                .await
                .unwrap()
                .unwrap()
                .unwrap_err(),
            reason
        );
        assert_eq!(
            timeout(Duration::from_secs(1), self.peer.read(&mut [0]))
                .await
                .unwrap()
                .unwrap(),
            0
        );
    }
    async fn complete(mut self) {
        self.peer.write_all(b"RFB 003.008\n").await.unwrap();
        assert_eq!(self.task.await.unwrap().unwrap()["bannerVerified"], true);
    }
}

#[tokio::test]
async fn heartbeat_capacity_and_revocation_are_runtime_scoped() {
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let owners: Vec<_> = (0..5).map(|_| Runtime::new()).collect();
    let mut pending = Vec::new();
    for owner in &owners[..4] {
        let mut group = Vec::new();
        for _ in 0..12 {
            group.push(owner.start(&socket).await);
        }
        owner.refused(&socket, BUSY).await;
        pending.push(group);
    }
    owners[4].refused(&socket, BUSY).await;
    let first = pending[0].pop().unwrap();
    first.cancel.cancel();
    first.closed("Cancelled").await;
    let other = owners[4].start(&socket).await;
    owners[0].refused(&socket, BUSY).await;
    other.complete().await;
    owners[0].start(&socket).await.complete().await;

    assert!(owners[1].bindings.revoke(&owners[1].token).unwrap());
    for task in pending[1].drain(..) {
        task.closed("Host binding revoked").await;
    }
    owners[1].refused(&socket, "Host binding revoked").await;
    owners[2].stop.cancel();
    for task in pending[2].drain(..) {
        task.closed("Cancelled").await;
    }
    owners[2].refused(&socket, "Cancelled").await;
    for task in pending.into_iter().flatten() {
        task.complete().await;
    }
    for owner in &owners {
        assert_eq!(owner.bindings.probe_slots.available_permits(), 12);
    }
    assert_eq!(GLOBAL.available_permits(), 48);
}
