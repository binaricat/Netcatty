use ashpd::{desktop::network_monitor::NetworkMonitor, zbus};
use futures::StreamExt;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub(super) struct OnlineWatch {
    pending: Arc<AtomicBool>,
    task: tokio::task::JoinHandle<()>,
}

impl OnlineWatch {
    pub(super) fn start(cx: &gpui_kit::App) -> Self {
        let pending = Arc::new(AtomicBool::new(false));
        let edge = pending.clone();
        let task = crate::tokio_bridge::TokioRuntime::handle(cx).spawn(async move {
            // The session bus is optional. Normal scheduled checks remain independent.
            if let Ok(bus) = zbus::Connection::session().await {
                listen(&bus, &edge).await;
            }
        });
        Self { pending, task }
    }

    pub(super) fn take_online(&mut self) -> bool {
        self.pending.swap(false, Ordering::AcqRel)
    }
}

impl Drop for OnlineWatch {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn listen(bus: &zbus::Connection, pending: &AtomicBool) {
    let Ok(dbus) = zbus::fdo::DBusProxy::new(bus).await else {
        return;
    };
    let Ok(mut owners) = dbus
        .receive_name_owner_changed_with_args(&[(0, "org.freedesktop.portal.Desktop")])
        .await
    else {
        return;
    };
    loop {
        // Cancel even an in-flight GetAvailable when the portal changes owners.
        let change = tokio::select! {
            biased;
            change = owners.next() => change,
            _ = observe(bus, pending) => {
                pending.store(false, Ordering::Release);
                owners.next().await
            }
        };
        pending.store(false, Ordering::Release);
        let Some(change) = change else { return };
        if change.args().is_ok_and(|args| args.new_owner().is_none()) {
            // Do not repeatedly activate a portal that just exited.
            if owners.next().await.is_none() {
                return;
            }
        }
    }
}

async fn observe(bus: &zbus::Connection, pending: &AtomicBool) -> Result<(), ashpd::Error> {
    let monitor = NetworkMonitor::with_connection(bus.clone()).await?;
    let changes = monitor.receive_changed().await?;
    futures::pin_mut!(changes);
    let mut last = None;
    loop {
        let available = monitor.is_available().await.ok();
        sample(&mut last, available, pending);
        if changes.next().await.is_none() {
            return Ok(());
        }
    }
}

fn sample(last: &mut Option<bool>, available: Option<bool>, pending: &AtomicBool) {
    if available != Some(true) || *last == Some(false) {
        pending.store(available == Some(true), Ordering::Release);
    }
    *last = available;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn dropping_watch_cancels_idle_subscription() {
        let (sender, receiver) = tokio::sync::oneshot::channel::<()>();
        let task = tokio::spawn(async move {
            let _sender = sender;
            std::future::pending::<()>().await;
        });
        let watch = OnlineWatch {
            pending: Arc::default(),
            task,
        };
        tokio::task::yield_now().await;
        drop(watch);
        assert!(
            tokio::time::timeout(std::time::Duration::from_secs(1), receiver)
                .await
                .unwrap()
                .is_err()
        );
    }

    #[test]
    fn only_observed_recovery_sets_one_pending_check() {
        let pending = AtomicBool::new(false);
        let mut last = None;
        for state in [
            None,
            Some(true),
            Some(true),
            Some(false),
            Some(false),
            None,
            Some(true),
        ] {
            sample(&mut last, state, &pending);
            assert!(!pending.load(Ordering::Acquire));
        }
        for state in [false, true, true] {
            sample(&mut last, Some(state), &pending);
        }
        assert!(pending.swap(false, Ordering::AcqRel));
        assert!(!pending.swap(false, Ordering::AcqRel));
        for state in [false, true, false] {
            sample(&mut last, Some(state), &pending);
        }
        assert!(!pending.load(Ordering::Acquire));
    }
}
