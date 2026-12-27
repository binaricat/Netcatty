#[path = "../../../app/src/tokio_bridge.rs"]
mod tokio_bridge;

mod online {
    include!("../../../app/src/shell/online/linux.rs");

    pub async fn probe() {
        // Only the GPUI global lookup is bypassed. Keep a reference to observe cancellation.
        let pending = Arc::new(AtomicBool::new(false));
        let edge = pending.clone();
        let task = tokio::spawn(async move {
            let bus = zbus::Connection::session().await.unwrap();
            listen(&bus, &edge).await;
        });
        let mut watch = Some(OnlineWatch { pending: pending.clone(), task });
        for line in std::io::stdin().lines() {
            if line.unwrap() == "drop" {
                drop(watch.take());
            }
            let event = watch.as_mut().map_or_else(
                || pending.load(Ordering::Acquire),
                OnlineWatch::take_online,
            );
            println!("{event} {}", Arc::strong_count(&pending));
        }
    }
}

#[tokio::main(worker_threads = 2)]
async fn main() {
    online::probe().await;
}
