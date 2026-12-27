use super::*;
use crate::plugin_host::HostViewSession;

const VIEW: &str = "com.example.viewport.page";
const SOURCE: &str = r#"
export default { activate(api) {
  const view="com.example.viewport.page";
  let sequence=0, id, count=0, changes=0;
  function emit(message){
    const op=sequence ? {op:"setText",nodeId:"t",text:message}
        : {op:"insert",parentId:"~",index:0,node:{id:"t",kind:"text",text:message}};
    api.views.postMessage(view,{kind:"host-ui.v2.update",instanceId:id,sequence:++sequence,ops:[op]});
  }
  const palette=env=>env.theme+" "+env.themeTokens["--background"];
  api.subscriptions.add(api.environment.onDidChange(env=>emit(palette(env))));
  api.subscriptions.add(api.views.onDidReceiveMessage(view,msg=>{
    if(msg.kind==="host-ui.open"){id=msg.instanceId; emit(palette(api.environment));}
    if(msg.kind==="host-ui.viewport"){emit(msg.width+"x"+msg.height+" #"+(++count));}
    if(msg.kind==="host-ui.visibility"){emit("visible "+msg.visible+" #"+(++changes));}
    if(msg.kind==="host-ui.event"){emit("count "+count+"/"+changes);}
  }));
}};
"#;

async fn expect(session: &HostViewSession, text: &str) {
    let frame = tokio::time::timeout(Duration::from_secs(5), session.updates().recv())
        .await
        .unwrap()
        .unwrap();
    let HostViewUpdate::Semantic(tree) = frame else {
        panic!("{frame:?}")
    };
    assert_eq!(tree.node("t").unwrap().text, text);
}

#[tokio::test]
async fn viewport_is_opt_in_and_deduplicated_while_theme_changes_reach_both() {
    for enabled in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let pool = Pool::default();
        let environment = |theme: &str, color: &str| {
            json!({"locale":"en","theme":theme,"reducedMotion":false,"highContrast":false,
                "themeTokens":{"--background":color}})
        };
        pool.set_environment(environment("light", "0 0% 100%"));
        let entry = dir.path().join("index.js");
        std::fs::write(&entry, SOURCE).unwrap();
        let launch = HostViewLaunch {
            root: dir.path().into(),
            entry,
            storage_dir: dir.path().join("data"),
            view_id: VIEW.into(),
            instance_id: "viewport".into(),
            params: Json::Null,
        };
        let mut manifest = json!({"id":"com.example.viewport","permissions":{"required":["views"]},"contributes":{"views":[{"id":VIEW}]}});
        if enabled {
            manifest["features"] = json!({"optional":["views.viewport","views.visibility"]});
        }
        let session =
            HostViewSession::semantic(&pool, "com.example.viewport", launch, manifest).unwrap();
        expect(&session, "light 0 0% 100%").await;
        session.set_viewport(0, 760);
        session.set_viewport(1100, 760);
        if enabled {
            expect(&session, "1100x760 #1").await;
        }
        for _ in 0..1000 {
            session.set_viewport(1100, 760);
        }
        pool.set_environment(environment("dark", "210 25% 10%"));
        expect(&session, "dark 210 25% 10%").await;
        session.set_viewport(760, 760);
        if enabled {
            expect(&session, "760x760 #2").await;
        }
        for _ in 0..1000 {
            assert!(session.set_visible(true));
        }
        for _ in 0..1000 {
            assert!(session.set_visible(false));
        }
        assert!(session.set_visible(true));
        if enabled {
            // Both callbacks ran, but only the resumed frame reaches the shell.
            expect(&session, "visible true #2").await;
        }
        assert!(session.send_event(json!({"eventId":1})));
        expect(&session, if enabled { "count 2/2" } else { "count 0/0" }).await;
        let updates = session.updates();
        drop(session);
        assert!(tokio::time::timeout(Duration::from_secs(3), updates.recv())
            .await
            .unwrap()
            .is_err());
    }
}

// A sibling on the same worker provides a completion barrier, independent of
// timer jitter. Only the background view listens to hide and changes its UI.
#[tokio::test]
async fn parked_updates_resume_once_without_replaying_history_or_stalling_siblings() {
    let dir = tempfile::tempdir().unwrap();
    let pool = Pool::default();
    let entry = dir.path().join("index.js");
    std::fs::write(
        &entry,
        r#"
export default {activate(api) {
  const page = "com.example.viewport.page";
  const seq = new Map();
  function emit(id, text) {
    const n = (seq.get(id) || 0) + 1;
    seq.set(id, n);
    const op = n === 1 ? {op:"insert",parentId:"~",index:0,node:{id:"t",kind:"text",text}}
                       : {op:"setText",nodeId:"t",text};
    api.views.postMessage(page,{kind:"host-ui.v2.update",instanceId:id,sequence:n,ops:[op]});
  }
  let rounds = 0;
  api.subscriptions.add(api.views.onDidReceiveMessage(page, msg => {
    const id = msg.instanceId;
    if (msg.kind === "host-ui.open") emit(id,"open");
    if (msg.kind === "host-ui.visibility" && id === "quiet") {
      emit("front", "quiet "+msg.visible);
      return;
    }
    if (msg.kind === "host-ui.visibility" && !msg.visible) {
      if (id === "bad") {
        api.views.postMessage(page,{kind:"host-ui.v2.update",instanceId:id,sequence:3,ops:[]});
        return;
      }
      const n = ++rounds;
      if (n % 10 === 0) emit(id,"intermediate");
      emit(id,"saved "+n);
      emit("front","alarm "+n);
    }
  }));
}};
"#,
    )
    .unwrap();
    let open = |id: &str| {
        let launch = HostViewLaunch {
            root: dir.path().into(),
            entry: entry.clone(),
            storage_dir: dir.path().join("data"),
            view_id: VIEW.into(),
            instance_id: id.into(),
            params: Json::Null,
        };
        let manifest = json!({"id":"com.example.viewport","permissions":{"required":["views"]},
            "features":{"optional":["views.visibility"]},"contributes":{"views":[{"id":VIEW}]}});
        HostViewSession::semantic(&pool, "com.example.viewport", launch, manifest).unwrap()
    };
    let front = open("front");
    expect(&front, "open").await;
    let back = open("back");
    expect(&back, "open").await;
    let updates = back.updates();
    for round in 1..=100 {
        assert!(back.set_visible(false));
        expect(&front, &format!("alarm {round}")).await;
        assert!(updates.is_empty(), "background redraw in cycle {round}");
        assert!(back.set_visible(false));
        assert!(back.set_visible(true));
        expect(&back, &format!("saved {round}")).await;
        assert!(updates.is_empty());
    }
    assert!(back.set_visible(false));
    expect(&front, "alarm 101").await;
    drop(back);
    assert!(tokio::time::timeout(Duration::from_secs(3), updates.recv())
        .await
        .unwrap()
        .is_err());

    // An unchanged view should not publish a duplicate on resume.
    let quiet = open("quiet");
    expect(&quiet, "open").await;
    for visible in [false, true] {
        assert!(quiet.set_visible(visible));
        expect(&front, &format!("quiet {visible}")).await;
    }
    let updates = quiet.updates();
    drop(quiet);
    assert!(tokio::time::timeout(Duration::from_secs(3), updates.recv())
        .await
        .unwrap()
        .is_err());

    // Invalid sequences must still fail immediately before the next show.
    let bad = open("bad");
    expect(&bad, "open").await;
    assert!(bad.set_visible(false));
    let update = tokio::time::timeout(Duration::from_secs(3), bad.updates().recv())
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(update, HostViewUpdate::Failed(_)));
}

#[tokio::test]
async fn non_opt_in_view_suppresses_parked_frames_and_flushes_latest_on_resume() {
    let dir = tempfile::tempdir().unwrap();
    let pool = Pool::default();
    let environment = |theme: &str, color: &str| {
        json!({"locale":"en","theme":theme,"reducedMotion":false,"highContrast":false,
            "themeTokens":{"--background":color}})
    };
    pool.set_environment(environment("light", "0 0% 100%"));
    let entry = dir.path().join("index.js");
    std::fs::write(&entry, SOURCE).unwrap();
    let launch = HostViewLaunch {
        root: dir.path().into(),
        entry,
        storage_dir: dir.path().join("data"),
        view_id: VIEW.into(),
        instance_id: "non-opt-in".into(),
        params: Json::Null,
    };
    // Manifest intentionally omits `views.visibility`.
    let manifest = json!({
        "id": "com.example.viewport",
        "permissions": {"required": ["views"]},
        "contributes": {"views": [{"id": VIEW}]}
    });
    let session =
        HostViewSession::semantic(&pool, "com.example.viewport", launch, manifest).unwrap();
    expect(&session, "light 0 0% 100%").await;

    // Hide the non-opt-in view; updates emitted while parked must be suppressed.
    assert!(session.set_visible(false));
    pool.set_environment(environment("dark", "10 10% 10%"));
    pool.set_environment(environment("dark", "20 20% 20%"));
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert!(
        session.updates().is_empty(),
        "non-opt-in view must not deliver frames while parked"
    );

    // Resuming flushes the latest valid semantic tree once without firing host-ui.visibility.
    assert!(session.set_visible(true));
    expect(&session, "dark 20 20% 20%").await;
    assert!(session.updates().is_empty());
    assert!(session.send_event(json!({"eventId": 1})));
    expect(&session, "count 0/0").await;
}

#[tokio::test]
async fn terminal_events_broadcast_bounded_snapshots_to_subscribed_plugins() {
    let dir = tempfile::tempdir().unwrap();
    let host = crate::plugin_host::DefaultPluginHostService::new(dir.path().join("plugins"));
    let entry = dir.path().join("index.js");
    std::fs::write(
        &entry,
        r#"
export default { activate(api) {
  const view = "com.example.termevt.page";
  let seq = 0, id;
  function emit(text) {
    const op = seq ? {op:"setText",nodeId:"t",text}
                   : {op:"insert",parentId:"~",index:0,node:{id:"t",kind:"text",text}};
    api.views.postMessage(view, {kind:"host-ui.v2.update",instanceId:id,sequence:++seq,ops:[op]});
  }
  api.subscriptions.add(api.views.onDidReceiveMessage(view, msg => {
    if (msg.kind === "host-ui.open") { id = msg.instanceId; emit("ready"); }
  }));
  api.subscriptions.add(api.terminals.onDidChange(ev => {
    emit(ev.type + ":" + ev.session.sessionId + ":" + ev.session.status + ":" + String(ev.commandText));
  }));
}};
"#,
    )
    .unwrap();
    let manifest = json!({
        "id": "com.example.termevt",
        "version": "1.0.0",
        "permissions": {"required": ["views", "terminal.metadata"]},
        "contributes": {"views": [{"id": "com.example.termevt.page"}]}
    });
    let launch = HostViewLaunch {
        root: dir.path().into(),
        entry,
        storage_dir: dir.path().join("data"),
        view_id: "com.example.termevt.page".into(),
        instance_id: "te-1".into(),
        params: Json::Null,
    };
    let session =
        HostViewSession::semantic(&host.workers, "com.example.termevt", launch, manifest).unwrap();
    expect(&session, "ready").await;

    host.publish_terminal_event(json!({
        "type": "connected",
        "commandText": "secret-cmd-never-delivered",
        "session": {
            "sessionId": "sess-9",
            "protocol": "ssh",
            "status": "connected",
            "cols": 100,
            "rows": 30
        }
    }))
    .unwrap();
    expect(&session, "connected:sess-9:connected:undefined").await;
}
