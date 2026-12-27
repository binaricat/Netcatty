use super::*;

#[::core::prelude::v1::test]
fn only_owned_idle_sessions_expire_after_last_request_input_and_job() {
    let tracker = ActivityTracker::default();
    for id in ["one", "two", "job", "input"] {
        tracker.track(id);
    }
    let a = tracker.begin(&json!({"sessionIds":["one","two","user"]}));
    let b = tracker.begin(&json!({"sessionId":"one"}));
    tracker.touch("user");
    let timeout = Duration::from_secs(60);
    let future = Instant::now() + timeout - Duration::from_secs(1);
    for entry in tracker.0.lock().values() {
        entry.lock().last = future - timeout;
    }
    tracker.touch("input");
    assert!(
        tracker
            .expired(future, timeout, |id| id == "job")
            .is_empty()
    );
    drop(a);
    assert_eq!(
        tracker.expired(future + Duration::from_secs(2), timeout, |id| id == "input"),
        ["two"]
    );
    drop(b);
    assert_eq!(
        tracker.expired(future + Duration::from_secs(3), timeout, |_| false),
        ["one"]
    );
    assert_eq!(
        tracker.expired(future + timeout, timeout, |_| false),
        ["job"]
    );
    assert_eq!(
        tracker.expired(future + timeout + timeout, timeout, |_| false),
        ["input"]
    );
}
