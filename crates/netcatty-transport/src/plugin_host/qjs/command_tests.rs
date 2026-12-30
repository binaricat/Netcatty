use super::*;

const ID: &str = "com.example.actions";
const SOURCE: &str = r#"
export default {activate(api) {
  const prefix=api.pluginId+".";
  const {registerCommand:register, executeCommand:execute}=api.commands;
  let count=0;
  const old=register(prefix+"nested", ()=>"stale");
  old.dispose();
  api.subscriptions.add(register(prefix+"nested", async (args, invocation)=>{
    await new Promise(resolve=>setTimeout(resolve, 1));
    return [invocation.source, invocation.context, args];
  }));
  old.dispose();
  api.subscriptions.add(register(prefix+"run", async (args, inv)=>{
    if (args === "condition") {
        for(const id of ["netcatty.surface","org.other.flag",prefix+"child.bad"]) {
            try {await api.contextKeys.set(id,true); return false;} catch {}
        }
        await api.contextKeys.set(prefix+"flag",true);
        return true;
    }
    if (args === "pending") return new Promise(()=>{});
    if (args === "fail") throw Error("private details");
    if (args === "nested") return execute(prefix+"nested", {ok:true});
    if (args === "denied") {
       let blocked=0;
       for (const fn of [()=>register(prefix+"run",()=>{}),()=>register("other.run",()=>{}),
                        ()=>execute("other.run"), ()=>execute(prefix+"disabled"),
                        ()=>execute(prefix+"missing")]) {
         try {await fn()} catch {blocked++}
       }
       return blocked;
    }
    return [++count, args === undefined, args, inv];
  }));
}};
"#;

fn setup() -> (tempfile::TempDir, Pool, Json) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("index.js"), SOURCE).unwrap();
    let pool = Pool::default();
    *pool.plugins_root.lock() = dir.path().join("plugins");
    let manifest = json!({
        "name":"actions","id":ID,"version":"1.0.0","main":{"browser":"index.js"},
        "permissions":{"required":["commands"]},
        "activationEvents":["onCommand:com.example.actions.run","onCommand:com.example.actions.nested"],
        "contributes":{"commands":[
          {"id":"com.example.actions.run","title":"Run"},
          {"id":"com.example.actions.nested","title":"Nested"},
          {"id":"com.example.actions.disabled","title":"Disabled","enablement":"absent"}
        ]}
    });
    (dir, pool, manifest)
}

fn start(
    pool: &Pool,
    dir: &tempfile::TempDir,
    manifest: &Json,
    args: Option<Json>,
) -> CommandPending {
    pool.start_command(
        ID,
        dir.path().to_owned(),
        manifest.clone(),
        "com.example.actions.run",
        args,
        json!({"source":"host","context":{"netcatty.surface":"keybinding"}}),
    )
    .unwrap()
}

#[test]
fn command_only_runtime_reuses_registrations_and_stops_after_last_call() {
    let (dir, pool, manifest) = setup();
    let first = start(&pool, &dir, &manifest, None);
    let second = start(&pool, &dir, &manifest, Some(Json::Null));
    let pinned = start(&pool, &dir, &manifest, Some(json!("denied")));
    assert_eq!(
        first.wait().unwrap(),
        json!([1,true,null,{"source":"host","context":{"netcatty.surface":"keybinding"}}])
    );
    assert_eq!(second.wait().unwrap()[0], 2);
    assert_eq!(
        start(&pool, &dir, &manifest, Some(json!("nested")))
            .wait()
            .unwrap(),
        json!(["plugin",{},{"ok":true}])
    );
    assert!(start(&pool, &dir, &manifest, Some(json!("fail")))
        .wait()
        .is_err());
    for n in 3..=102 {
        let result = start(&pool, &dir, &manifest, Some(json!(n)))
            .wait()
            .unwrap();
        assert_eq!(result[0], n);
        assert_eq!(result[2], n);
    }
    let worker = pool.workers.lock()[ID].clone();
    assert_eq!(pinned.wait().unwrap(), 5);
    assert!(worker.upgrade().is_none());
    assert_eq!(start(&pool, &dir, &manifest, None).wait().unwrap()[0], 1);
}

#[test]
fn invoking_guest_commands_requires_permission_and_invalidation_cancels() {
    let (dir, pool, mut manifest) = setup();
    manifest["permissions"]["required"] = json!([]);
    let call = start(&pool, &dir, &manifest, Some(json!("nested")));
    assert!(call.wait().is_err());
    let call = start(&pool, &dir, &manifest, Some(json!("pending")));
    pool.stop(ID);
    assert!(call.wait().is_err());
    assert!(pool.workers.lock().get(ID).is_none());
}

#[tokio::test]
async fn permission_dialog_denial_and_revocation_during_nested_command() {
    let (dir, _, manifest) = setup();
    let service = crate::plugin_host::DefaultPluginHostService::new(dir.path().join("plugins"));
    service.restore_permission_modes(std::collections::BTreeMap::from([(
        format!("{ID}:commands"),
        "ask".into(),
    )]));
    let mut requests = service.plugin_requests();
    for action in ["deny", "allow", "revoke"] {
        let call = start(&service.workers, &dir, &manifest, Some(json!("nested")));
        let req = tokio::time::timeout(Duration::from_secs(3), requests.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(req.method, "commands.execute");
        assert_eq!(req.permission, "commands");
        assert!(req.ask);
        match action {
            "deny" => req.deny(),
            "allow" => req.respond(Ok(None)),
            _ => {
                service.revoke_grants(ID).unwrap();
                assert!(req.cancellation.is_cancelled());
                req.respond(Ok(None));
            }
        }
        let result = call.wait();
        if action == "allow" {
            assert_eq!(result.unwrap(), json!(["plugin",{},{"ok":true}]));
        } else {
            assert!(result.is_err());
        }
    }
}

#[tokio::test]
async fn command_first_worker_checks_view_consent_and_shares_state_after_retry() {
    use crate::plugin_host::{DefaultPluginHostService, HostViewSession};
    let (dir, _, mut manifest) = setup();
    let view_id = "com.example.actions.counter";
    manifest["permissions"]["required"] = json!(["views"]);
    manifest["contributes"]["views"] = json!([{"id":view_id}]);
    let source = r#"
    export default {activate(api) {
      let count = 0;
      api.subscriptions.add(api.commands.registerCommand(api.pluginId+".run", ()=>++count));
      const view = api.pluginId+".counter";
      api.subscriptions.add(api.views.onDidReceiveMessage(view, msg=>{
        if(msg.kind!=="host-ui.open") return;
        api.views.postMessage(view, {
          kind:"host-ui.v2.update", instanceId:msg.instanceId, sequence:1,
          ops:[{op:"insert",parentId:"~",index:0,node:{kind:"text",id:"t",text:String(++count)}}]
        });
      }));
    }};
    "#;
    let entry = dir.path().join("index.js");
    std::fs::write(&entry, source).unwrap();
    let service = DefaultPluginHostService::new(dir.path().join("plugins"));
    service.restore_permission_modes(std::collections::BTreeMap::from([(
        format!("{ID}:views"),
        "ask".into(),
    )]));
    let mut requests = service.plugin_requests();
    let first = start(&service.workers, &dir, &manifest, None);
    let timeout = Duration::from_secs(3);
    for (instance, grant) in [("denied", false), ("retry", true)] {
        let launch = HostViewLaunch {
            root: dir.path().into(),
            entry: entry.clone(),
            storage_dir: dir.path().join("plugins/data").join(ID),
            view_id: view_id.into(),
            instance_id: instance.into(),
            params: Json::Null,
        };
        let view =
            HostViewSession::semantic(&service.workers, ID, launch, manifest.clone()).unwrap();
        let req = tokio::time::timeout(timeout, requests.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(req.method, "views.activate");
        assert!(req.ask && view.updates().try_recv().is_err());
        if grant {
            req.respond(Ok(None));
        } else {
            req.deny();
        }
        let update = tokio::time::timeout(timeout, view.updates().recv())
            .await
            .unwrap()
            .unwrap();
        match update {
            HostViewUpdate::Semantic(tree) if grant => {
                assert_eq!(tree.node("t").unwrap().text, "2")
            }
            HostViewUpdate::Failed(reason) if !grant => assert!(reason.contains("Permission")),
            _ => panic!("Unexpected view consent result"),
        }
    }
    assert_eq!(first.wait().unwrap(), 1);
}

#[tokio::test]
async fn command_cleanup_cancels_orphan_dialogs_without_disturbing_earlier_prompts() {
    let (dir, _, mut manifest) = setup();
    manifest["permissions"]["required"] = json!(["ui.interact"]);
    manifest["features"]["required"] = json!(["host.interactions"]);
    let source = r#"
    export default {activate(api) {
      const prompt = label => api.ui.confirm(label).catch(() => null);
      prompt("already open");
      api.commands.registerCommand(api.pluginId+".run", async mode => {
        if (!mode) return "ready";
        const answer = prompt(mode);
        if (mode === "fail") throw Error("failed");
        if (mode === "timeout" || mode === "await") return answer;
        return "done";
      });
    }};
    "#;
    std::fs::write(dir.path().join("index.js"), source).unwrap();
    let service = crate::plugin_host::DefaultPluginHostService::new(dir.path().join("plugins"));
    let mut requests = service.plugin_requests();
    let keep = start(&service.workers, &dir, &manifest, None);
    let timeout = Duration::from_secs(3);
    let prior = tokio::time::timeout(timeout, requests.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(prior.method, "ui.confirm");
    let waiting = start(&service.workers, &dir, &manifest, Some(json!("await")));
    let waiting_prompt = tokio::time::timeout(timeout, requests.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(
        start(&service.workers, &dir, &manifest, Some(json!("fail")))
            .wait()
            .is_err()
    );
    let abandoned = tokio::time::timeout(timeout, requests.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(abandoned.cancellation.is_cancelled());
    assert!(!waiting_prompt.cancellation.is_cancelled());
    waiting_prompt.respond(Ok(Some(json!(true))));
    assert_eq!(waiting.wait().unwrap(), true);
    for mode in ["fail", "success", "timeout"] {
        if mode == "timeout" {
            // Exercise the normal worker deadline without a 30 second delay.
            let (result, _rx) = std::sync::mpsc::sync_channel(1);
            let invocation = command::Invocation {
                payload: json!({"command":"com.example.actions.run","args":mode,
                    "invocation":{"source":"host","context":{}}})
                .to_string(),
                deadline: Instant::now() + Duration::from_millis(100),
                cancelled: tokio_util::sync::CancellationToken::new(),
                result,
            };
            let worker = service.workers.workers.lock()[ID].upgrade().unwrap();
            assert!(worker.tx.try_send(Command::Execute(invocation)).is_ok());
        } else {
            let result = start(&service.workers, &dir, &manifest, Some(json!(mode))).wait();
            assert_eq!(result.is_ok(), mode == "success");
        }
        let prompt = tokio::time::timeout(timeout, requests.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(prompt.method, "ui.confirm");
        tokio::time::timeout(timeout, prompt.cancellation.cancelled())
            .await
            .unwrap();
        assert!(!prior.cancellation.is_cancelled());
        prompt.respond(Ok(Some(json!(true))));
    }
    prior.respond(Ok(Some(json!(false))));
    assert_eq!(
        start(&service.workers, &dir, &manifest, None)
            .wait()
            .unwrap(),
        "ready"
    );
    assert_eq!(keep.wait().unwrap(), "ready");
}

#[test]
fn command_context_is_scoped_to_live_worker_without_guest_exposure() {
    let (dir, pool, manifest) = setup();
    let mut gated = manifest.clone();
    gated["contributes"]["commands"][0]["enablement"] = json!("com.example.actions.flag");
    let test = || {
        pool.start_command(
            ID,
            dir.path().to_owned(),
            gated.clone(),
            "com.example.actions.run",
            None,
            json!({"context":{}}),
        )
    };
    assert!(test().is_err());
    let owner = start(&pool, &dir, &manifest, Some(json!("pending")));
    assert_eq!(
        start(&pool, &dir, &manifest, Some(json!("condition")))
            .wait()
            .unwrap(),
        true
    );
    let result = test().unwrap().wait().unwrap();
    assert_eq!(result[3]["context"], json!({}));
    pool.stop(ID);
    assert!(owner.wait().is_err());
    assert!(test().is_err());
}

#[test]
fn command_condition_tracks_another_live_worker_without_sharing_its_values() {
    let (dir, pool, manifest) = setup();
    let consumer = tempfile::tempdir().unwrap();
    let other = "com.example.viewer";
    let mut gated: Json = serde_json::from_str(&manifest.to_string().replace(ID, other)).unwrap();
    gated["contributes"]["commands"][0]["enablement"] =
        json!("com.example.actions.flag && !com.example.viewer.flag");
    std::fs::write(consumer.path().join("index.js"), SOURCE).unwrap();
    let run = || {
        pool.start_command(
            other,
            consumer.path().to_owned(),
            gated.clone(),
            "com.example.viewer.run",
            None,
            json!({"source":"host","context":{"netcatty.surface":"keybinding"}}),
        )
    };
    assert!(run().is_err());
    let owner = start(&pool, &dir, &manifest, Some(json!("pending")));
    assert_eq!(
        start(&pool, &dir, &manifest, Some(json!("condition")))
            .wait()
            .unwrap(),
        true
    );
    let result = run().unwrap().wait().unwrap();
    assert_eq!(
        result[3]["context"],
        json!({"netcatty.surface":"keybinding"})
    );
    pool.stop(ID);
    assert!(owner.wait().is_err());
    assert!(run().is_err());
}

#[test]
fn environment_only_reaches_live_workers_during_shutdown() {
    let pool = Pool::default();
    let (tx, rx) = mpsc::sync_channel(4);
    let stop = CancellationToken::new();
    let worker = Arc::new(Worker {
        leases: crate::plugin_host::CredentialLeases::new(stop.clone()),
        keys: Arc::new(context::Keys::new(&pool.changes, ID)),
        plugin: ID.into(),
        version: "1".into(),
        runtime_id: 1,
        instances: Mutex::default(),
        root: PathBuf::new(),
        tx,
        stop,
        stopped: Arc::new(AtomicBool::new(false)),
    });
    pool.workers.lock().insert(ID.into(), Arc::downgrade(&worker));
    pool.set_environment(json!({"theme":"light"}));
    assert!(matches!(rx.try_recv(), Ok(Command::Environment(_))));
    worker.cancel();
    pool.set_environment(json!({"theme":"dark"}));
    assert!(matches!(rx.try_recv(), Ok(Command::Stop)));
    assert!(rx.try_recv().is_err());
    assert_eq!(pool.environment.lock().as_ref().unwrap()["theme"], "dark");
}
