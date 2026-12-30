use super::*;
use crate::plugin_host::HostViewSession;
use std::fs;
const VIEW: &str = "com.example.test.vault";
fn start(pool: &Pool, root: &std::path::Path, source: &str, instance: &str) -> HostViewSession {
    let entry = root.join("index.js");
    fs::write(&entry, source).unwrap();
    let launch = HostViewLaunch {
        root: root.into(),
        entry,
        storage_dir: root.join("data"),
        view_id: VIEW.into(),
        instance_id: instance.into(),
        params: Json::Null,
    };
    let manifest = json!({"id":"com.example.test","permissions":{"required":["views"]},"contributes":{"views":[{"id":VIEW}]}});
    HostViewSession::semantic(pool, "com.example.test", launch, manifest).unwrap()
}
async fn next(session: &HostViewSession) -> HostViewUpdate {
    tokio::time::timeout(Duration::from_secs(5), session.updates().recv())
        .await
        .expect("hung")
        .expect("closed")
}
const OK: &str = r#"
import {definePlugin} from "@netcatty/plugin-sdk";
export default definePlugin({activate(ctx) {
  if (["fetch","XMLHttpRequest","require","WebSocket","process","document","window"].some(k=>k in globalThis)) throw Error();
  const decoder = new TextDecoder("UTF-8",{fatal:true});
  if (decoder.decode(new Uint8Array([0xe7]),{stream:true})!=="" ||
      decoder.decode(new Uint8Array([0x8c,0xab]))!=="猫") throw Error();
  let bad=false;
  try { decoder.decode(new Uint8Array([0xff])); } catch { bad=true; }
  if (!bad || atob(btoa("test"))!=="test") throw Error();
  const id="com.example.test.vault";
  let count=0;
  ctx.subscriptions.add(ctx.views.onDidReceiveMessage(id,msg=>{
    if(msg.kind!=="host-ui.open") return;
    const timer=setInterval(()=>{throw Error("cancelled interval ran")},1);
    clearInterval(timer);
    queueMicrotask(()=>setTimeout(()=>ctx.views.postMessage(id,{
      kind:"host-ui.v2.update",instanceId:msg.instanceId,sequence:1,
      ops:[{op:"insert",parentId:"~",index:0,node:{kind:"text",id:"t",text:String(++count)}}]
    }),2));
  }));
}});
"#;

#[tokio::test]
async fn shared_context_routes_independent_views_and_releases_on_lock() {
    let pool = Pool::default();
    let dir = tempfile::tempdir().unwrap();
    let a = start(&pool, dir.path(), OK, "a");
    let HostViewUpdate::Semantic(first) = next(&a).await else {
        panic!("no first frame")
    };
    assert_eq!(first.node("t").unwrap().text, "1");
    let b = start(&pool, dir.path(), OK, "b");
    let HostViewUpdate::Semantic(second) = next(&b).await else {
        panic!("no second frame")
    };
    assert_eq!(second.node("t").unwrap().text, "2");
    pool.clear();
    assert!(!a.send_event(json!({"eventId":1})));
    for view in [&a, &b] {
        assert!(
            tokio::time::timeout(Duration::from_secs(2), view.updates().recv())
                .await
                .unwrap()
                .is_err()
        );
    }
}

#[tokio::test]
async fn rejects_outside_modules_and_stops_runaway_jobs() {
    let dir = tempfile::tempdir().unwrap();
    for attack in [
        "import 'file:///tmp/outside.js'",
        "import '../outside.js'",
        "import 'https://example.com/script.js'",
        "import 'node:fs'",
        "export default {activate(){function retry(){queueMicrotask(retry)} retry()}}",
    ] {
        let pool = Pool::default();
        let bad = start(&pool, dir.path(), attack, "bad");
        assert!(matches!(next(&bad).await, HostViewUpdate::Failed(_)));
    }
}

#[tokio::test]
async fn oom_and_busy_loop_leave_another_plugin_responsive() {
    let dir = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let live = Pool::default();
    let a = start(&live, other.path(), OK, "a");
    assert!(matches!(next(&a).await, HostViewUpdate::Semantic(_)));
    for source in [
        "export default {activate(){const a=[];for(;;)a.push(new ArrayBuffer(1048576))}}",
        "export default {activate(){while(true){}}}",
    ] {
        let pool = Pool::default();
        let bad = start(&pool, dir.path(), source, "bad");
        let HostViewUpdate::Failed(message) = next(&bad).await else {
            panic!("no failure")
        };
        eprintln!("{message}");
        if source.contains("while") {
            assert!(message.contains("timed out"));
        }
        let b = start(&live, other.path(), OK, "b");
        assert!(matches!(next(&b).await, HostViewUpdate::Semantic(_)));
    }
}

#[test]
fn platform_bindings_round_trip_real_driver_operations() {
    let rt = Runtime::new().unwrap();
    let context = Context::full(&rt).unwrap();
    context.with(|ctx|{
        codecs::install(&ctx).unwrap();
        intl::install(&ctx).unwrap();
        crypto::install(&ctx).unwrap();
        platform::install(&ctx, || false).unwrap();
        urls::install(&ctx).unwrap();
        let promise:rquickjs::Promise=ctx.eval(r#"(async()=>{
          const enc = new TextEncoder();
          const hex = data=>Array.from(new Uint8Array(data), b=>b.toString(16).padStart(2,"0")).join("");
          const digest=await crypto.subtle.digest("SHA-256",enc.encode("abc"));
          if(hex(digest)!=="ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad") return "digest";
          const key=await crypto.subtle.importKey("raw",enc.encode("password"),"PBKDF2",false,["deriveBits","deriveKey"]);
          const params={name:"PBKDF2",salt:enc.encode("salt"),hash:"SHA-256",iterations:1};
          const bytes=await crypto.subtle.deriveBits(params,key,256);
          if(hex(bytes)!=="120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b")return "derive";
          const h=await crypto.subtle.deriveKey(params,key,{name:"HMAC",hash:"SHA-256",length:256},false,["sign","verify"]);
          const data=crypto.getRandomValues(new Uint8Array(24));
          const tag=await crypto.subtle.sign("HMAC",h,data);
          if(!await crypto.subtle.verify("HMAC",h,tag,data))return "verify";
          data[0]^=1;
          if(await crypto.subtle.verify("HMAC",h,tag,data))return "verify changed";
          const obj={data}; obj.self=obj; const copy=structuredClone(obj);
          if(copy===obj || copy.self!==copy || copy.data[0]!==data[0])return "clone";
          const controller=new AbortController();let n=0;
          controller.signal.addEventListener("abort",()=>n++);
          controller.abort();controller.abort();
          if(!controller.signal.aborted || n!==1)return "abort";
          if(new Intl.Collator("en",{numeric:true}).compare("dev2","dev10")>=0 || "x3".localeCompare("x12",undefined,{numeric:true})>=0)return "collation";
          if(new Intl.NumberFormat("en-US",{maximumFractionDigits:2}).format(1000.123)!=="1,000.12")return "number";
          if(new Intl.DateTimeFormat("zh-CN",{timeZone:"UTC"}).format(0)!=="1970/1/1")return "date";
          const u=new URL("/query","https://example.com");u.searchParams.set("database","中 文");u.port="8123";
          if(u.href!=="https://example.com:8123/query?database=%E4%B8%AD+%E6%96%87"||u.searchParams.get("database")!=="中 文")return "url";
          const p=new URLSearchParams("?a=b");p.append("c","=&");if(String(p)!=="a=b&c=%3D%26")return "params";
          return "pass";
        })()"#).unwrap();
        assert_eq!(promise.finish::<String>().unwrap(),"pass");
    });
}

#[tokio::test]
async fn duplicate_cannot_close_owner_and_last_close_can_immediately_reopen() {
    let pool = Pool::default();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("index.js");
    fs::write(&file, OK).unwrap();
    let open = || {
        HostViewSession::semantic(
            &pool,
            "com.example.test",
            HostViewLaunch {
                root: dir.path().into(),
                entry: file.clone(),
                storage_dir: dir.path().join("data"),
                view_id: VIEW.into(),
                instance_id: "shared".into(),
                params: Json::Null,
            },
            json!({"id":"com.example.test","permissions":{"required":["views"]},"contributes":{"views":[{"id":VIEW}]}}),
        )
    };
    for _ in 0..12 {
        let owner = open().unwrap();
        assert!(open().is_err());
        let HostViewUpdate::Semantic(frame) = next(&owner).await else {
            panic!("missing frame")
        };
        assert_eq!(frame.node("t").unwrap().text, "1");
        let receiver = owner.updates();
        drop(owner);
        let new = open().unwrap();
        assert!(matches!(next(&new).await, HostViewUpdate::Semantic(_)));
        assert!(
            tokio::time::timeout(Duration::from_secs(1), receiver.recv())
                .await
                .unwrap()
                .is_err()
        );
    }
}

fn launch_with_api(pool: &Pool, root: &std::path::Path, prelude: &str) -> HostViewSession {
    let entry = root.join("entry.js");
    fs::create_dir_all(root.join("data")).unwrap();
    fs::write(
        &entry,
        OK.replace(
            "activate(ctx) {",
            &format!("async activate(ctx) {{\n{prelude}\n"),
        ),
    )
    .unwrap();
    HostViewSession::semantic(pool,"com.example.test",HostViewLaunch{
        root:root.into(),entry,storage_dir:root.join("data"),view_id:VIEW.into(),instance_id:"main".into(),params:Json::Null,
    },json!({"id":"com.example.test","version":"1","permissions":{"required":["views"],"optional":["storage",{"permission":"ui.interact","resources":["*"]}]},"features":{"required":["host.interactions"]},"contributes":{"views":[{"id":VIEW}]}})).unwrap()
}

#[tokio::test]
async fn private_storage_and_view_scope_survive_restart_but_never_cross_directories() {
    let dir = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let pool = Pool::default();
    let owner = launch_with_api(
        &pool,
        dir.path(),
        r#"
    await ctx.storage.set("hello.key", {label:"主机"});
    await ctx.storage.set("other",123);
    if (await ctx.storage.setIfAbsent("empty", null) !== true) throw Error();
    if (await ctx.storage.setIfAbsent("empty", 1) !== false) throw Error();
    if (await ctx.storage.get("empty") !== null) throw Error();
    await ctx.storage.delete("empty");
    const batch = ctx.storage.compareAndSetMany;
    if (await batch([{key:"a",value:null},{key:"b",value:[1]}]) !== true) throw Error();
    if (await batch([{key:"a",expected:null,value:2},{key:"b",expected:[2],value:[]}]) !== false) throw Error();
    if (await ctx.storage.get("a") !== null) throw Error();
    if (await batch([{key:"a",expected:null},{key:"b",expected:[1],value:[]}]) !== true) throw Error();
    if ((await ctx.storage.get("b")).length !== 0) throw Error();
    for (const invalid of [[],[{key:"a"}],[{key:"a",value:1},{key:"a",value:2}],
      [{key:"",value:1}],[{key:"b",expected:[],typo:1,value:2}],
      Array.from({length:65},(_,i)=>({key:String(i),value:1}))]) {
      let rejected=false; try { await batch(invalid); } catch { rejected=true; }
      if(!rejected)throw Error();
    }
    const cas = ctx.storage.compareAndSet;
    if (await cas("missing", null, "unexpected") !== false) throw Error();
    if (await cas("other", 123, null) !== true) throw Error();
    if (await cas("other", null, {name:"主机", items:[1,2]}) !== true) throw Error();
    const before = await ctx.storage.get("other");
    await ctx.storage.set("other", { ...before, items:[2,1] });
    if (await cas("other", before, "stale") !== false) throw Error();
    if ((await ctx.storage.get("other")).items[0] !== 2) throw Error();
    let invalid = false;
    try { await cas("other", before); } catch { invalid = true; }
    if (!invalid) throw Error();
    if ((await ctx.storage.keys({prefix:"hello."})).join() !== "hello.key") throw Error();
    await ctx.storage.delete("other");
    if ((await ctx.storage.get("other"))!==undefined) throw Error();
    await ctx.views.setState("com.example.test.vault","a",{ok:true});
    if (await ctx.views.getState("com.example.test.vault","b")!==undefined) throw Error();
    for(const action of [()=>ctx.views.getState("other.vault","a"),()=>ctx.storage.get(""),()=>ctx.vault.metadata({})]){
        let denied=false; try{await action();}catch{denied=true;} if(!denied)throw Error();
    }
    "#,
    );
    assert!(matches!(next(&owner).await, HostViewUpdate::Semantic(_)));
    drop(owner);
    let read = launch_with_api(
        &pool,
        dir.path(),
        r#"
    if ((await ctx.storage.get("hello.key")).label!=="主机" || !(await ctx.views.getState("com.example.test.vault","a")).ok) throw Error();
    "#,
    );
    assert!(matches!(next(&read).await, HostViewUpdate::Semantic(_)));
    let isolated = launch_with_api(
        &pool,
        other.path(),
        r#"
    if ((await ctx.storage.get("hello.key"))!==undefined || (await ctx.views.getState("com.example.test.vault","a"))!==undefined) throw Error();
    "#,
    );
    assert!(matches!(next(&isolated).await, HostViewUpdate::Semantic(_)));
}

#[tokio::test]
async fn authorization_before_storage_and_async_activation_during_prompt() {
    let service = super::super::DefaultPluginHostService::new(PathBuf::new());
    let mut rx = service.plugin_requests();
    service.restore_permission_modes(std::collections::BTreeMap::from([(
        "com.example.test:storage".into(),
        "ask".into(),
    )]));
    let dir = tempfile::tempdir().unwrap();
    let view = launch_with_api(
        &service.workers,
        dir.path(),
        r#"
    await new Promise(r=>setTimeout(r,3));
    let denied=false;
    try{await ctx.storage.set("blocked",123);}catch{denied=true;}
    if(!denied)throw Error();
    await ctx.storage.set("granted",123);
    if (await ctx.storage.compareAndSet("granted",123,"stale") !== false) throw Error();
    if(!await ctx.ui.confirm({title:"Approve"}))throw Error();
    "#,
    );
    for i in 0..4 {
        let req = tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(req.plugin_id, "com.example.test");
        if i < 2 {
            assert!(req.ask);
            assert_eq!(req.method, "storage.set");
            assert!(!dir.path().join("data/storage.json").exists());
            if i == 0 {
                req.deny()
            } else {
                req.respond(Ok(None))
            }
        } else if i == 2 {
            assert_eq!(req.method, "storage.compareAndSet");
            assert!(req.ask && req.args.is_null() && req.payload_bytes.is_none());
            // A different writer commits while the first one waits for permission.
            storage::invoke(
                &dir.path().join("data"),
                "storage.set",
                &json!(["granted", 456]),
                &CancellationToken::new(),
            )
            .unwrap();
            req.respond(Ok(None));
        } else {
            assert!(!req.ask);
            assert_eq!(req.method, "ui.confirm");
            assert_eq!(req.args[0]["title"], "Approve");
            req.respond(Ok(Some(json!(true))));
        }
    }
    assert!(matches!(next(&view).await, HostViewUpdate::Semantic(_)));
    let actual: Json =
        serde_json::from_slice(&fs::read(dir.path().join("data/storage.json")).unwrap()).unwrap();
    assert_eq!(actual, json!({"granted":"456"}));
    service
        .set_permission_mode("com.example.test", "storage", "deny", "1")
        .unwrap();
    assert!(!view.send_event(json!({"eventId":1})));
    let denied = launch_with_api(
        &service.workers,
        dir.path(),
        r#"
        let blocked=false;
        try {await ctx.storage.get("granted")}catch{blocked=true;}
        if(!blocked)throw Error();
    "#,
    );
    assert!(matches!(next(&denied).await, HostViewUpdate::Semantic(_)));
    assert!(rx.try_recv().is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires the local Netcatty SSH test lab on loopback"]
async fn live_ssh_survives_plugin_limits() {
    use crate::{
        ssh::{InMemoryHostKeyStore, SshTransport},
        traits::TerminalTransport,
        types::{HostKeyPolicy, SshAuthMethod, SshConnectConfig, SshKeyMaterial},
    };
    let cfg = SshConnectConfig {
        session_id: "live-monitor-lab".into(),
        hostname: "127.0.0.1".into(),
        port: 22222,
        username: "testuser".into(),
        use_ssh_agent: false,
        auth_method: SshAuthMethod::Key,
        host_key_policy: HostKeyPolicy::AcceptNew,
        keys: vec![SshKeyMaterial {
            key_id: None,
            label: "lab".into(),
            private_key_pem: None,
            private_key_path: Some(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../evidence/test-lab/id_ed25519"),
            ),
            certificate_openssh: None,
            passphrase: None,
        }],
        ..Default::default()
    };
    let keys = Arc::new(InMemoryHostKeyStore::new());
    let term = SshTransport::connect(cfg.clone(), keys.clone())
        .await
        .unwrap();
    let operations = super::super::monitor::MonitorOperations::default();
    let stop = CancellationToken::new();
    let execute = |args| {
        let c = cfg.clone();
        let k = keys.clone();
        let stop = stop.clone();
        let ops = &operations;
        async move { ops.execute(c, k, &args, stop).await }
    };
    let check = execute(json!({"command":"printf sample; printf diagnostics >&2; exit 7"}))
        .await
        .unwrap();
    assert_eq!(check["stdout"], "sample");
    assert_eq!(check["stderr"], "diagnostics");
    assert_eq!(check["exitCode"], 7);
    assert_eq!(
        execute(json!({"command":"head -c 4096 /dev/zero","maxOutputBytes":1024}))
            .await
            .unwrap_err(),
        "SSH command output exceeded limit"
    );
    assert_eq!(
        execute(json!({"command":"sleep 4","timeoutMs":1000}))
            .await
            .unwrap_err(),
        "SSH command timed out"
    );
    let dir = tempfile::tempdir().unwrap();
    for source in [
        "export default {activate(){const a=[];for(;;)a.push(new ArrayBuffer(1048576))}}",
        "export default {activate(){for(;;){}}}",
    ] {
        let pool = Pool::default();
        let bad = start(&pool, dir.path(), source, "bad");
        assert_eq!(
            term.exec_one_shot("printf during").await.unwrap().stdout,
            "during"
        );
        assert!(matches!(next(&bad).await, HostViewUpdate::Failed(_)));
        assert_eq!(
            term.exec_one_shot("printf after").await.unwrap().stdout,
            "after"
        );
    }
    term.close().await.unwrap();
}

#[tokio::test]
async fn view_activation_waits_for_approval_before_module_evaluation() {
    for approve in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let service = crate::plugin_host::DefaultPluginHostService::new(dir.path().to_owned());
        service.restore_permission_modes(std::collections::BTreeMap::from([(
            "com.example.test:views".into(),
            "ask".into(),
        )]));
        let mut requests = service.plugin_requests();
        let view = start(&service.workers, dir.path(), OK, "ask");
        let request = tokio::time::timeout(Duration::from_secs(3), requests.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(request.method, "views.activate");
        assert!(request.ask);
        assert!(view.updates().try_recv().is_err());
        if approve {
            request.respond(Ok(None));
            assert!(matches!(next(&view).await, HostViewUpdate::Semantic(_)));
        } else {
            request.deny();
            assert!(
                matches!(next(&view).await, HostViewUpdate::Failed(message) if message.contains("Permission"))
            );
        }
    }
}

fn bench_button(tree: &SemanticView, id: &str, title: &str) -> Option<String> {
    let node = tree.node(id)?;
    if node.kind == "Button" && node.props["title"] == title {
        return Some(id.to_owned());
    }
    node.children
        .iter()
        .find_map(|id| bench_button(tree, id, title))
}

/// Measure an SDK package with a fresh runtime on each open. Installation,
/// opening the view, and executing the first optional action are timed apart.
#[tokio::test]
#[ignore = "requires an isolated test package in NETCATTY_BENCH_NCPKG"]
async fn repeated_package_cold_start() {
    use crate::{plugin_host::DefaultPluginHostService, traits::PluginHostService};
    use std::path::Path;

    let archive = std::env::var_os("NETCATTY_BENCH_NCPKG").unwrap();
    let action = std::env::var("NETCATTY_BENCH_ACTION").ok();
    let dir = tempfile::tempdir().unwrap();
    let host = DefaultPluginHostService::new(dir.path().join("plugins"));
    let started = Instant::now();
    let plugin = host.install_ncpkg(Path::new(&archive)).await.unwrap();
    host.set_enabled(&plugin.id, true).await.unwrap();
    let page = &host.vault_page_views().unwrap()[0];
    eprintln!("install and enable {:?}", started.elapsed());
    for index in 0..5 {
        let start = Instant::now();
        let session = host
            .open_host_view(
                &plugin.id,
                &page.view_id,
                &format!("vault:bench-{index}"),
                json!({}),
            )
            .unwrap();
        let opened = Instant::now();
        let updates = session.updates();
        let read = || async {
            let frame = tokio::time::timeout(Duration::from_secs(5), updates.recv())
                .await
                .expect("runtime stalled")
                .unwrap();
            match frame {
                HostViewUpdate::Semantic(frame) => frame,
                HostViewUpdate::Failed(reason) => panic!("{reason}"),
            }
        };
        let tree = read().await;
        assert!(!tree.roots().is_empty());
        eprintln!(
            "round {index} open {:?}, first frame {:?}",
            opened - start,
            opened.elapsed()
        );
        if let Some(title) = &action {
            let id = tree
                .roots()
                .iter()
                .find_map(|id| bench_button(&tree, id, title))
                .expect("missing test button");
            let clicked = Instant::now();
            assert!(session.send_event(json!({"eventId":1,"nodeId":id,"type":"click"})));
            tokio::time::timeout(Duration::from_secs(5), async {
                while read().await.acknowledged() < 1 {}
            })
            .await
            .expect("action stalled");
            eprintln!("round {index} action {:?}", clicked.elapsed());
        }
        drop(session);
        tokio::time::timeout(Duration::from_secs(3), async {
            while updates.recv().await.is_ok() {}
        })
        .await
        .expect("worker did not release the view");
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[tokio::test]
async fn slow_host_setup_does_not_spend_the_plugin_turn() {
    // Delay the host's opening of its own bindings file without using a
    // production timing hook. The reader discards non-regular files.
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    fs::create_dir(&data).unwrap();
    let path = data.join("host-bindings.json");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&path)
            .status()
            .unwrap()
            .success()
    );
    let pool = Pool::default();
    let view = start(&pool, dir.path(), OK, "delayed");
    tokio::time::sleep(SLICE + Duration::from_millis(100)).await;
    // Open both ends so even a failed worker cannot block the test.
    let _release = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .unwrap();
    assert!(matches!(next(&view).await, HostViewUpdate::Semantic(_)));
}

#[tokio::test]
async fn activation_can_wait_for_a_host_reply_longer_than_one_turn() {
    let dir = tempfile::tempdir().unwrap();
    let service = crate::plugin_host::DefaultPluginHostService::new(dir.path().to_owned());
    let mut requests = service.plugin_requests();
    let view = launch_with_api(
        &service.workers,
        dir.path(),
        r#"if (!await ctx.ui.confirm({title:"Wait"})) throw Error();"#,
    );
    let request = tokio::time::timeout(Duration::from_secs(3), requests.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(request.method, "ui.confirm");
    tokio::time::sleep(SLICE + Duration::from_millis(100)).await;
    assert!(view.updates().is_empty());
    request.respond(Ok(Some(json!(true))));
    assert!(matches!(next(&view).await, HostViewUpdate::Semantic(_)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES with isolated source test packages"]
async fn parallel_package_open_and_close() {
    use crate::{plugin_host::DefaultPluginHostService, traits::PluginHostService};
    let source = PathBuf::from(std::env::var_os("NETCATTY_SOURCE_PACKAGES").unwrap());
    let dir = tempfile::tempdir().unwrap();
    let host = Arc::new(DefaultPluginHostService::new(dir.path().join("plugins")));
    let mut tasks = Vec::new();
    let barrier = Arc::new(tokio::sync::Barrier::new(2));
    for (name, open, close) in [
        ("database", "New Connection", "Close"),
        ("monitor", "New Panel", "Cancel"),
    ] {
        let archive = source.join(format!("{name}.ncpkg"));
        let plugin = host.install_ncpkg(&archive).await.unwrap();
        host.set_enabled(&plugin.id, true).await.unwrap();
        let view = host
            .vault_page_views()
            .unwrap()
            .into_iter()
            .find(|v| v.plugin_id == plugin.id)
            .unwrap()
            .view_id;
        let host = host.clone();
        let barrier = barrier.clone();
        tasks.push(tokio::spawn(async move {
            let mut turns = 0;
            for width in [1100, 760] {
                tokio::time::timeout(Duration::from_secs(30), barrier.wait())
                    .await
                    .unwrap();
                let session = host
                    .open_host_view(&plugin.id, &view, &format!("vault:{view}"), json!({}))
                    .unwrap();
                let updates = session.updates();
                session.set_viewport(width, 760);
                let find = |ack, title| {
                    let updates = updates.clone();
                    async move {
                        tokio::time::timeout(Duration::from_secs(5), async {
                            loop {
                                match updates.recv().await.unwrap() {
                                    HostViewUpdate::Failed(reason) => {
                                        panic!("{name} {ack} {reason}")
                                    }
                                    HostViewUpdate::Semantic(tree)
                                        if tree.acknowledged() == ack =>
                                    {
                                        if let Some(id) = tree
                                            .roots()
                                            .iter()
                                            .find_map(|id| bench_button(&tree, id, title))
                                        {
                                            return (id, Arc::downgrade(&tree));
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        })
                        .await
                        .unwrap_or_else(|_| panic!("{name} {ack} missing {title}"))
                    }
                };
                let (mut id, mut current) = find(0, open).await;
                for event in 1..=100 {
                    // Keep this probe below the host's 120 updates/second cap.
                    tokio::time::sleep(Duration::from_millis(16)).await;
                    assert!(
                        session.send_event(json!({"eventId":event,"nodeId":id,"type":"click"}))
                    );
                    let previous = current;
                    (id, current) = find(event, if event % 2 == 1 { close } else { open }).await;
                    assert!(
                        previous.upgrade().is_none(),
                        "{name} retained frame before {event}"
                    );
                    turns += 1;
                }
                drop(session);
                tokio::time::timeout(Duration::from_secs(3), async {
                    while let Ok(frame) = updates.recv().await {
                        if let HostViewUpdate::Failed(reason) = frame {
                            panic!("{name} {reason}");
                        }
                    }
                })
                .await
                .expect("view retained on close");
                assert!(current.upgrade().is_none(), "{name} retained last frame");
            }
            assert_eq!(turns, 200);
        }));
    }
    for task in tasks {
        task.await.unwrap();
    }
}

#[tokio::test]
async fn settings_scoped_events_disposal_and_secret_references_survive_restart() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("data")).unwrap();
    let device = netcatty_domain::storage::Device::new(
        root.join("profile"),
        Arc::new(netcatty_domain::MemorySecretStore::default()),
    );
    for write in [true, false] {
        let mut pool = Pool::default();
        pool.device = Some(device.clone());
        let entry = root.join("index.js");
        let common = r#"
        const key="com.example.test.rate",secret="com.example.test.token", opts={scopeId:"host-a"};
        async function refuse(job){try{await job()}catch{return}throw Error("not rejected")}
        await refuse(()=>ctx.settings.get("foreign.key"));
        await refuse(()=>ctx.settings.get(key));
        if(await ctx.settings.get(key,{scopeId:"host-b"})!==2)throw Error("scope crossed");
        "#;
        let action = if write {
            r#"
        let count=0, event;
        const sub=ctx.settings.onDidChange(e=>{count++;event=e;sub.dispose()});
        await refuse(()=>ctx.settings.update(key,3,opts));
        const result=await ctx.settings.update(key,4,opts);
        if(!result.restartRequired || count!==1 || event.scopeId!=="host-a" || event.settingId!==key || event.source!=="plugin")throw Error("event");
        await ctx.settings.update(secret,"private-setting-example");
        if(count!==1 || (await ctx.storage.keys()).length!==0)throw Error("private or disposed");
        "#
        } else {
            r#"
        await refuse(()=>ctx.settings.update(key,2,opts));
        if(await ctx.settings.get(key,opts)!==4)throw Error("reset");
        const ref=await ctx.settings.get(secret);
        if(ref.kind!=="secret" || JSON.stringify(ref).includes("private-setting-example"))throw Error("secret");
        "#
        };
        fs::write(
            &entry,
            OK.replace(
                "activate(ctx) {",
                &format!("async activate(ctx) {{\n{{\n{common}\n{action}\n}}\n"),
            ),
        )
        .unwrap();
        let mut permissions = vec!["views", "storage", "settings.read"];
        if write {
            permissions.push("settings.write");
        }
        let manifest = json!({"id":"com.example.test","version":"1","permissions":{"required":permissions},"contributes":{"views":[{"id":VIEW}],"settings":[
            {"id":"com.example.test.rate","scope":"host","control":"slider","minimum":2,"maximum":6,"step":2,"default":2,"restartRequired":true},
            {"id":"com.example.test.token","scope":"application","control":"password","secret":true}
        ]}});
        let launch = HostViewLaunch {
            root: root.into(),
            entry,
            storage_dir: root.join("data"),
            view_id: VIEW.into(),
            instance_id: "test".into(),
            params: Json::Null,
        };
        let session =
            HostViewSession::semantic(&pool, "com.example.test", launch, manifest).unwrap();
        let frame = next(&session).await;
        assert!(matches!(frame, HostViewUpdate::Semantic(_)), "{frame:?}");
        drop(session);
    }
    for file in ["secrets.json", "settings.json"] {
        assert!(!fs::read_to_string(root.join("data").join(file))
            .unwrap()
            .contains("private-setting-example"));
    }
}

#[tokio::test]
async fn file_handles_release_on_worker_exit_even_with_native_prompt_pending() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sample.txt");
    fs::write(&path, b"sample").unwrap();
    let service = crate::plugin_host::DefaultPluginHostService::new(dir.path().to_owned());
    let mut requests = service.plugin_requests();
    let mut previous: Option<(String, super::rpc::PluginRequest)> = None;
    for cycle in 0..20 {
        let view = launch_with_api(&service.workers, dir.path(), "await ctx.ui.openFile({});");
        let request = tokio::time::timeout(Duration::from_secs(3), requests.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(request.method, "ui.openFile");
        let files = request.files.upgrade().unwrap();
        if let Some((id, old)) = previous.take() {
            assert_ne!(request.runtime_id, old.runtime_id);
            assert!(files.access(&id).is_err());
            old.respond(Ok(Some(json!({"cancelled": false, "handleId":id}))));
            assert!(view.updates().try_recv().is_err());
        }
        let (_, id) = files.prepare_picker().unwrap().selected(&path).unwrap();
        let access = files.access(&id).unwrap();
        assert_eq!(access.read(6).unwrap(), b"sample");
        drop(files);
        match cycle % 4 {
            0 => drop(view),
            1 => service.invalidate_plugin("com.example.test"),
            2 => {
                service.set_plugins_locked(true);
                service.set_plugins_locked(false);
            }
            _ => service.revoke_grants("com.example.test").unwrap(),
        }
        assert!(request.cancellation.is_cancelled());
        assert!(!access.valid());
        tokio::time::timeout(Duration::from_secs(3), async {
            while request.files.upgrade().is_some() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("pending dialog retained a closed runtime's file table");
        previous = Some((id, request));
    }
}

#[tokio::test]
async fn file_handles_denied_permission_never_reaches_a_picker() {
    let dir = tempfile::tempdir().unwrap();
    let service = crate::plugin_host::DefaultPluginHostService::new(dir.path().to_owned());
    service.restore_permission_modes(std::collections::BTreeMap::from([(
        "com.example.test:ui.interact".into(),
        "deny".into(),
    )]));
    let mut requests = service.plugin_requests();
    let view = launch_with_api(
        &service.workers,
        dir.path(),
        r#"
        for (const call of [
            () => ctx.ui.openFile(),
            () => ctx.ui.saveFile({data:"x"}),
            () => ctx.ui.readFileHandle("stale"),
            () => ctx.ui.writeFileHandle("stale",new Uint8Array([1])),
            () => ctx.ui.reopenFileHandle("stale")
        ]) {
            let denied=false;
            try { await call(); } catch { denied=true; }
            if (!denied) throw Error();
        }
        "#,
    );
    assert!(matches!(next(&view).await, HostViewUpdate::Semantic(_)));
    assert!(requests.try_recv().is_err());
}

#[tokio::test]
async fn file_handles_prompt_once_per_operation_and_only_transfer_authorized_chunks() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("body.bin");
    let mut content = vec![0; 2 << 20];
    content.push(187);
    fs::write(&path, &content).unwrap();
    let target = dir.path().join("copy.bin");
    let service = crate::plugin_host::DefaultPluginHostService::new(dir.path().to_owned());
    service.restore_permission_modes(std::collections::BTreeMap::from([(
        "com.example.test:ui.interact".into(),
        "ask".into(),
    )]));
    let mut requests = service.plugin_requests();
    let view = launch_with_api(
        &service.workers,
        dir.path(),
        r#"
        let starved = false;
        const probe = setInterval(() => {
            ctx.storage.get("probe").catch(() => { starved = true; });
        }, 10);
        const {data} = await ctx.ui.openFile();
        clearInterval(probe);
        if (starved) throw Error("file chunks blocked an unrelated request");
        if (data.length !== (2 << 20) + 1 || data[2 << 20] !== 187) throw Error();
        await ctx.ui.saveFile({data});
        "#,
    );
    for (method, file, writing) in [
        ("ui.openFile", &path, false),
        ("ui.saveFile", &target, true),
    ] {
        let request = tokio::time::timeout(Duration::from_secs(5), requests.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(request.method, method);
        assert!(request.ask);
        assert!(request.args[0].get("data").is_none());
        let files = request.files.upgrade().unwrap();
        let (_, id) = files.prepare_picker().unwrap().selected(file).unwrap();
        let access = files.access(&id).unwrap();
        let size = content.len() as u64;
        let token = if writing {
            assert_eq!(request.args[0]["size"], size);
            access.begin_write(size).unwrap()
        } else {
            access.begin_read(size).unwrap().0
        };
        request.respond(Ok(Some(
            json!({"transfer":token,"handleId":id,"size":size}),
        )));
        for len in [2 << 20, 1] {
            let chunk = tokio::time::timeout(Duration::from_secs(5), requests.recv())
                .await
                .unwrap()
                .unwrap();
            assert!(!chunk.ask);
            if !writing && len > 1 {
                tokio::time::sleep(Duration::from_millis(80)).await;
            }
            assert_eq!(chunk.args[0]["handleId"], id);
            assert_eq!(chunk.args[0]["transfer"], token);
            let bytes = access
                .chunk(&token, chunk.payload_bytes.as_deref())
                .unwrap();
            assert_eq!(
                if writing {
                    &chunk.payload_bytes
                } else {
                    &bytes
                }
                .as_ref()
                .unwrap()
                .len(),
                len
            );
            chunk.respond_bytes(Ok(bytes));
        }
    }
    assert!(matches!(next(&view).await, HostViewUpdate::Semantic(_)));
    assert_eq!(fs::read(&target).unwrap(), content);
    assert!(requests.try_recv().is_err());
}

#[tokio::test]
async fn host_settings_reach_only_the_running_owner_and_revoke_open_forms() {
    use crate::{plugin_host::DefaultPluginHostService, types::PluginManifestSummary};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let device = netcatty_domain::storage::Device::new(
        root.join("profile"),
        Arc::new(netcatty_domain::MemorySecretStore::default()),
    );
    let host = Arc::new(DefaultPluginHostService::new(root.into()).with_device(Some(device)));
    let id = "com.example.test";
    let rate = "com.example.test.rate";
    let secret = "com.example.test.token";
    let decls = json!([
        {"id":rate,"scope":"host","control":"slider","minimum":2,"maximum":6,"step":2,"default":2,"restartRequired":true},
        {"id":secret,"scope":"application","control":"password","secret":true},
        {"id":"com.example.test.hide","scope":"application","control":"switch","when":"netcatty.surface == terminal-sidebar"}
    ]);
    let summary = PluginManifestSummary {
        id: id.into(),
        name: "Test".into(),
        version: "1.0.0".into(),
        description: String::new(),
        entry: "index.js".into(),
        enabled: true,
        permissions: vec![],
        views: vec![],
        extras: [("declaredSettings".into(), decls.clone())].into(),
    };
    DefaultPluginHostService::update_entry(&mut host.plugins.write(), summary, "v1".into());
    assert!(host.settings_editor(id, "old").is_err());
    for _ in 0..100 {
        let (editor, rx) = host.settings_editor(id, "v1").unwrap();
        assert_eq!(editor.declarations().len(), 2);
        drop(editor);
        assert!(rx.is_closed());
    }
    assert!(host.workers.workers.lock().is_empty());
    let (editor, rx) = host.settings_editor(id, "v1").unwrap();
    let (_observer, updates) = host.settings_editor(id, "v1").unwrap();
    let entry = root.join("index.js");
    fs::write(&entry,OK.replace("let count=0;",r#"
       let count=0;
       ctx.subscriptions.add(ctx.settings.onDidChange(async event=>{
          const v=await ctx.settings.get(event.settingId,{scopeId:event.scopeId});
          ctx.views.postMessage(id,{kind:"host-ui.v2.update",instanceId:"form",sequence:2,
             ops:[{op:"insert",parentId:"~",index:1,node:{kind:"text",id:"received",text:event.source+" "+v}}]});
       }));
    "#)).unwrap();
    let manifest = json!({"id":id,"version":"1.0.0","permissions":{"required":["views","settings.read"]},"contributes":{"views":[{"id":VIEW}],"settings":decls}});
    let launch = HostViewLaunch {
        root: root.into(),
        entry,
        storage_dir: root.join("data").join(id),
        view_id: VIEW.into(),
        instance_id: "form".into(),
        params: Json::Null,
    };
    let scope = Some("host-a");
    assert_eq!(editor.read(rate, scope).unwrap(), Some(json!(2)));
    let session = HostViewSession::semantic(&host.workers, id, launch, manifest).unwrap();
    assert!(matches!(next(&session).await, HostViewUpdate::Semantic(_)));
    assert!(editor.change(rate, scope, Some(&json!(3))).is_err());
    assert!(editor.change(rate, None, Some(&json!(4))).is_err());
    assert!(editor.change("foreign.key", scope, None).is_err());
    assert!(rx.is_empty());
    assert!(editor.change(rate, scope, Some(&json!(4))).unwrap());
    assert!(rx.is_empty());
    assert!(updates.try_recv().is_ok());
    let HostViewUpdate::Semantic(frame) = next(&session).await else {
        panic!("change not received")
    };
    assert_eq!(frame.node("received").unwrap().text, "host 4");
    drop(session);
    assert_eq!(editor.read(rate, Some("host-b")).unwrap(), Some(json!(2)));
    assert_eq!(editor.read(rate, scope).unwrap(), Some(json!(4)));
    editor.change(rate, scope, None).unwrap();
    assert_eq!(editor.read(rate, scope).unwrap(), Some(json!(2)));
    editor
        .change(secret, None, Some(&json!("private-test-token")))
        .unwrap();
    assert_eq!(editor.read(secret, None).unwrap(), Some(json!(true)));
    editor.change(secret, None, None).unwrap();
    assert_eq!(editor.read(secret, None).unwrap(), Some(json!(false)));
    host.set_plugins_locked(true);
    assert!(rx.is_closed());
    host.set_plugins_locked(false);
    assert!(editor.change(rate, scope, None).is_err());
    let (editor, _) = host.settings_editor(id, "v1").unwrap();
    host.invalidate_plugin(id);
    assert!(editor.read(rate, scope).is_err());
}

#[tokio::test]
async fn text_decoder_supports_utf16_and_streaming() {
    let pool = Pool::default();
    let dir = tempfile::tempdir().unwrap();
    let source = r#"
import {definePlugin} from "@netcatty/plugin-sdk";
export default definePlugin({activate(ctx) {
  const le = new TextDecoder("utf-16le");
  if (le.encoding !== "utf-16le") throw Error("enc:" + le.encoding);
  const bomAndCjk = new Uint8Array([0xff, 0xfe, 0x41, 0x00, 0xf2, 0x5d, 0x16, 0x7f, 0x91, 0x8f]);
  if (le.decode(bomAndCjk) !== "A已编辑") throw Error("le:" + le.decode(bomAndCjk));
  const keepBom = new TextDecoder("utf-16le", { ignoreBOM: true });
  if (keepBom.decode(new Uint8Array([0xff, 0xfe, 0x41, 0x00])) !== "\ufeffA") throw Error("bom");
  if (le.decode(new Uint8Array([0x2d]), { stream: true }) !== "" ||
      le.decode(new Uint8Array([0x4e])) !== "中") throw Error("stream");
  const be = new TextDecoder("utf-16be");
  if (be.encoding !== "utf-16be" || be.decode(new Uint8Array([0x4e, 0x2d])) !== "中") throw Error("be");
  let rejected = false;
  try { new TextDecoder("not-a-real-encoding"); } catch (e) { rejected = e instanceof RangeError; }
  if (!rejected) throw Error("label");
  ctx.subscriptions.add(ctx.views.onDidReceiveMessage("com.example.test.vault", msg => {
    if (msg.kind !== "host-ui.open") return;
    ctx.views.postMessage("com.example.test.vault", {
      kind: "host-ui.v2.update", instanceId: msg.instanceId, sequence: 1,
      ops: [{ op: "insert", parentId: "~", index: 0, node: { kind: "text", id: "ok", text: "utf16-ok" } }]
    });
  }));
}});
"#;
    let session = start(&pool, dir.path(), source, "utf16");
    let HostViewUpdate::Semantic(frame) = next(&session).await else {
        panic!("no frame")
    };
    assert_eq!(frame.node("ok").unwrap().text, "utf16-ok");
    pool.clear();
}

#[path = "timer_fairness_tests.rs"]
mod timer_fairness_tests;
