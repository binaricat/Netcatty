use super::*;

fn granted(ticket: &PendingTransferSlot) -> bool {
    ticket.gate.state.lock().jobs[&ticket.ticket].phase == Phase::Granted
}

#[test]
fn scheduler_resource_keys_follow_host_session_and_local_fallbacks() {
    assert_eq!(resources(LOCAL_FS_KEY, LOCAL_FS_KEY), ["local"]);
    assert_eq!(
        resources("host:x#sftp=other", "host:x#sidebar=term"),
        ["host:x"]
    );
    assert_eq!(
        resources("dedicated-resume:uuid:host:x#sftp=tab", "session42"),
        ["host:x", "session:session42"]
    );
    assert_eq!(resources("session42", LOCAL_FS_KEY), ["session:session42"]);
}

#[test]
fn scheduler_invalid_limits_use_the_settings_default() {
    let gate = TransferConcurrencyGate::new(0);
    assert_eq!(gate.limit(), 6);
    for (limit, expected) in [(1, 1), (16, 16), (usize::MAX, 6)] {
        gate.set_limit(limit);
        assert_eq!(gate.limit(), expected);
    }
}

#[tokio::test]
async fn scheduler_both_endpoints_held_without_blocking_an_unrelated_host_or_local_copy() {
    let gate = Arc::new(TransferConcurrencyGate::new(1));
    let cancel = CancellationToken::new();
    let bridge = gate
        .enqueue_transfer("bridge", "host:a", "host:b")
        .acquire(&cancel)
        .await
        .unwrap();
    let left = gate.enqueue_transfer("left", LOCAL_FS_KEY, "host:a#sidebar=term");
    let right = gate.enqueue_transfer("right", "dedicated-resume:id:host:b", LOCAL_FS_KEY);
    let bypass = gate.enqueue_transfer("bypass", LOCAL_FS_KEY, "host:c");
    let local = gate.enqueue_transfer("local", LOCAL_FS_KEY, LOCAL_FS_KEY);
    assert!(!granted(&left) && !granted(&right));
    assert!(granted(&bypass) && granted(&local));
    drop(bridge);
    assert!(granted(&left) && granted(&right));
    drop((left, right, bypass, local));
    assert!(gate.state.lock().active.is_empty());
}

#[tokio::test]
async fn scheduler_profile_windows_alternate_owners_but_respect_priority() {
    let root = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let controller = |profile: &Path| {
        LiveSftpController::with_local_home(profile.into()).with_transfer_history(Some(profile))
    };
    let a = controller(root.path());
    let b = controller(root.path());
    let isolated = controller(other.path());
    a.set_transfer_concurrency(1);
    assert_eq!(b.transfer_concurrency(), 1);
    assert_eq!(isolated.transfer_concurrency(), 6);
    let run = |ctrl: &LiveSftpController, id: &str| {
        ctrl.concurrency_gate
            .enqueue_transfer(id, "host:one", LOCAL_FS_KEY)
    };
    let a1 = run(&a, "a1")
        .acquire(&CancellationToken::new())
        .await
        .unwrap();
    let a2 = run(&a, "a2");
    let b1 = run(&b, "b1");
    let b2 = run(&b, "b2");
    let free = run(&isolated, "a1");
    assert!(granted(&free));
    assert!(!granted(&a2) && !granted(&b1));
    drop(a1);
    assert!(granted(&b1) && !granted(&a2));
    drop(b1);
    assert!(granted(&a2) && !granted(&b2));
    let a3 = run(&a, "a3");
    assert!(!b.prioritize_transfer("a3"));
    assert!(a.prioritize_transfer("a3"));
    drop(a2);
    assert!(granted(&a3) && !granted(&b2));
    drop(a3);
    assert!(granted(&b2));
}

#[tokio::test]
async fn scheduler_park_cancel_and_capacity_changes_release_reserved_endpoints() {
    let gate = Arc::new(TransferConcurrencyGate::new(1));
    let run = |id: &str| gate.enqueue_transfer(id, "host:a", "host:b");
    let mut parked = run("paused");
    let other = run("other");
    assert!(granted(&parked));
    parked.park();
    parked.park();
    assert!(granted(&other));
    let later = run("later");
    assert!(gate.prioritize("paused"));
    parked.resume();
    gate.set_limit(2);
    assert!(granted(&parked) && !granted(&later));
    gate.set_limit(1);
    let stop = CancellationToken::new();
    stop.cancel();
    assert!(matches!(
        parked.acquire(&stop).await,
        Err(TransportError::Cancelled)
    ));
    assert!(!granted(&later));
    drop(other);
    assert!(granted(&later));
}

#[test]
fn scheduler_blocked_batch_only_checks_each_lane_head() {
    let gate = Arc::new(TransferConcurrencyGate::new(1));
    let run = |id: &str| gate.enqueue_transfer(id, LOCAL_FS_KEY, "host:busy");
    let blocker = run("first");
    let jobs: Vec<_> = (0..2000).map(|i| run(&i.to_string())).collect();
    assert!(gate.state.lock().examined <= jobs.len() * 3);
    drop(blocker);
    for job in jobs {
        assert!(granted(&job));
        drop(job);
    }
    let state = gate.state.lock();
    assert!(state.examined <= 2000 * 4);
    assert!(state.jobs.is_empty() && state.queues.is_empty() && state.active.is_empty());
}

#[tokio::test]
async fn scheduler_cancel_all_holds_granted_but_untaken_slots_and_forgets_closed_profile() {
    let root = tempfile::tempdir().unwrap();
    let key = root.path().canonicalize().unwrap();
    let ctrl = LiveSftpController::with_local_home(key.clone()).with_transfer_history(Some(&key));
    let mut reserved = ctrl
        .concurrency_gate
        .enqueue_transfer("reserved", "host:x", LOCAL_FS_KEY);
    assert!(granted(&reserved));
    let hold = ctrl.hold_transfer_admission();
    let nested = ctrl.hold_transfer_admission();
    drop(hold);
    let cancel = CancellationToken::new();
    assert!(tokio::time::timeout(
        std::time::Duration::from_millis(20),
        reserved.wait_for_slot(&cancel)
    )
    .await
    .is_err());
    drop(nested);
    assert!(granted(&reserved));
    drop(ctrl);
    assert!(PROFILES.lock().contains_key(&key));
    drop(reserved);
    assert!(!PROFILES.lock().contains_key(&key));
}
