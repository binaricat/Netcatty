use super::*;
use crate::chrome::overlays::ToastHub;

#[::core::prelude::v1::test]
fn quit_stops_the_notification_listener_even_if_a_window_is_still_referenced() {
    let hub = ToastHub::global();
    let other = hub.subscribe();
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    ui.run_until_parked();
    assert_eq!(hub.listener_count(), 2);
    app.quit();
    assert_eq!(hub.listener_count(), 1);
    assert!(!other.is_closed());
    hub.unsubscribe(&other);
    drop(shell);
    drop(ui);
}

#[::core::prelude::v1::test]
fn quit_during_a_notification_timeout_leaves_other_listeners_and_toasts_intact() {
    let hub = ToastHub::global();
    let other = hub.subscribe();
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    let item = hub.push(
        crate::chrome::overlays::ToastKind::Info,
        "pending",
        None,
        Some(60000),
        None,
        None,
    );
    ui.run_until_parked();
    assert!(other.try_recv().is_ok());
    assert_eq!(hub.listener_count(), 2);
    app.quit();
    assert_eq!(hub.listener_count(), 1);
    assert!(hub.dismiss(&item.id));
    assert!(other.try_recv().is_ok());
    hub.unsubscribe(&other);
    drop(shell);
    drop(ui);
}
