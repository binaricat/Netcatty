use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

#[tokio::test]
async fn start_preflights_all_then_polls_and_stops_real_ids() {
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    let exec: JobExecutorFn = Arc::new(move |action, args| {
        let calls = seen.clone();
        Box::pin(async move {
            let sid = args["sessionId"].as_str().unwrap_or_default();
            let id = args["jobId"].as_str().unwrap_or_default();
            let value = match action {
                JobAction::Review if sid == "missing" => return Err("closed".into()),
                JobAction::Review => json!({"target":sid}),
                JobAction::Start(JobPermission::Manual) => {
                    calls.fetch_add(1, Ordering::SeqCst);
                    json!({"sessionId":sid,"jobId":format!("real-{sid}")})
                }
                JobAction::Poll => json!({"jobId":id,"output":format!("output-{id}")}),
                JobAction::Stop => json!({"jobId":id,"ok":id=="real-a"}),
                _ => panic!("unexpected action"),
            };
            Ok(value.to_string())
        })
    });
    let batches = Batches::default();
    let permission = JobPermission::Manual;
    let start = |sid: &str| json!({"command":"pwd","sessionIds":["a",sid]});
    assert!(batches
        .execute(&exec, "terminal_start_bulk", &start("missing"), permission)
        .await
        .is_err());
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    let launched = batches
        .execute(&exec, "terminal_start_bulk", &start("b"), permission)
        .await
        .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    let control = json!({"bulkId":launched["bulkId"]});
    let poll = batches
        .execute(&exec, "terminal_poll_bulk", &control, permission)
        .await
        .unwrap();
    assert_eq!(poll["jobs"][1]["output"], "output-real-b");
    let stop = batches
        .execute(&exec, "terminal_stop_bulk", &control, permission)
        .await
        .unwrap();
    assert_eq!(stop["stopped"], 1);
    assert!(!stop["jobs"][1]["ok"].as_bool().unwrap());
}
