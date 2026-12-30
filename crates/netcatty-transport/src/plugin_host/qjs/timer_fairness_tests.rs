use super::*;

#[tokio::test]
async fn due_timer_runs_before_event_backlog_drains() {
    let pool = Pool::default();
    let root = tempfile::tempdir().unwrap();
    let session = start(
        &pool,
        root.path(),
        r#"
export default {activate(api) {
  let handled=0, atTimer=0;
  const view="com.example.test.vault";
  api.subscriptions.add(api.views.onDidReceiveMessage(view, msg => {
    if(msg.kind!=="host-ui.event") return;
    const publish=()=>{
      if(handled!==32 || !atTimer) return;
      api.views.postMessage(view,{kind:"host-ui.v2.update",instanceId:msg.instanceId,sequence:1,acknowledgedEvent:handled,
        ops:[{op:"insert",parentId:"~",index:0,node:{kind:"text",id:"t",text:String(atTimer)}}]});
    };
    if(++handled===1) {
      setTimeout(()=>{ atTimer=handled; publish(); },1);
      // Make the timeout due within this turn, before reading the next event.
      const until=Date.now()+10;
      while(Date.now()<until) {}
    }
    publish();
  }));
}};
"#,
        "backlog",
    );
    for id in 1..=32 {
        assert!(session.send_event(json!({"type":"click","eventId":id,"nodeId":"target"})));
    }
    let HostViewUpdate::Semantic(tree) = next(&session).await else {
        panic!("event burst failed")
    };
    assert_eq!(tree.acknowledged(), 32);
    let count: usize = tree.node("t").unwrap().text.parse().unwrap();
    assert!(
        (1..=8).contains(&count),
        "overdue timer waited for {count} handlers"
    );
}
