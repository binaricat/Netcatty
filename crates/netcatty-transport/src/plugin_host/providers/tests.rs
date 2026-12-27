use super::*;
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
const ID: &str = "org.example.inventory";
const PROVIDER: &str = "org.example.inventory.reader";
const SOURCE: &str = r#"
export default {activate(api) {
  const id=api.pluginId+".reader";
  let name;
  const ops={
    detect(req) {
      if(!Object.isFrozen(req.payload.sample)||req.payload.sample.encoding!=="base64"||
         !req.requestId||req.operation!=="detect"||req.kind!=="importer"||req.providerId!==id||
         req.payload.fileName.includes("/")||req.input||req.output)throw Error("Invalid request");
      name=req.payload.fileName;
      return {confidence:atob(req.payload.sample.data)[0]==="!"?0:1};
    },
    async parse({payload,input,output,cancellationToken}) {
      if(payload.fileName!==name||this!==ops||cancellationToken.isCancellationRequested)throw Error("Changed instance");
      const reader=await input;
      let size=0;
      while(true) {
        const bytes=await reader.read();
        if(bytes===null)break;
        size+=bytes.byteLength;
      }
      const emit=row=>output.write(new TextEncoder().encode(JSON.stringify(row)+"\n"));
      await emit({type:"progress",completed:1,total:1});
      if(name==="pending") return new Promise(()=>{});
      if(name==="invalid") {
        try {await emit({type:"draft",draft:{kind:"host",value:{hostname:"ignored",startupCommand:"invalid"}}})}catch{}
      }
      await emit({type:"draft",draft:{kind:"host",value:{hostname:"test.invalid",label:String(size)}}});
      await output.end();
      return {parsed:name==="mismatch"?0:1,warnings:0,errors:0};
    }
  };
  const old=api.providers.register(id,"importer",ops);
  old.dispose();
  const handle=api.providers.register(id,"importer",ops);
  old.dispose();
  api.subscriptions.add(handle);
  for (const pair of [[id,ops],["org.other.reader",ops],[id,{}]]) {
    let rejected=false;
    try {api.providers.register(pair[0],"importer",pair[1])} catch {rejected=true}
    if (!rejected)throw Error("Invalid registration");
  }
}};
"#;

fn manifest() -> Value {
    json!({
        "manifestVersion":1,"name":"inventory","id":ID,"version":"1.0.0","publisher":"Example",
        "displayName":"Inventory","engines":{"api":">=0.2.0 <0.3.0","netcatty":">=0.0.0"},
        "main":{"browser":"index.js"},"activationEvents":[format!("onProvider:{PROVIDER}")],
        "permissions":{"required":["provider.importer"]},
        "contributes":{"providers":[{"id":PROVIDER,"label":{"en":"Import","zh":"读取"},"kind":"importer"}]}
    })
}
async fn fixture() -> (
    tempfile::TempDir,
    Arc<DefaultPluginHostService>,
    HostImporter,
) {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("inventory.ncpkg");
    let mut pkg = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    for (name, body) in [
        ("netcatty.plugin.json", manifest().to_string()),
        ("index.js", SOURCE.into()),
    ] {
        pkg.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        pkg.write_all(body.as_bytes()).unwrap();
    }
    pkg.finish().unwrap();
    let host = Arc::new(DefaultPluginHostService::new(tmp.path().join("profile")));
    host.install_ncpkg(&path).await.unwrap();
    host.set_enabled(ID, true).await.unwrap();
    let item = host.importers("zh-CN").unwrap().pop().unwrap();
    assert_eq!(item.title, "读取");
    (tmp, host, item)
}

#[test]
fn declarations_must_be_owned_unique_and_permitted() {
    let mut m = manifest();
    check_declarations(&m).unwrap();
    m["permissions"]["required"] = json!([]);
    assert!(check_declarations(&m).is_err());
    let mut m = manifest();
    m["contributes"]["providers"][0]["id"] = json!("org.other.file");
    assert!(check_declarations(&m).is_err());
    let mut m = manifest();
    let rows = m["contributes"]["providers"].as_array_mut().unwrap();
    rows.push(rows[0].clone());
    assert!(check_declarations(&m).is_err());
}

#[tokio::test]
async fn installed_importer_streams_and_rejects_untrusted_output() {
    let (tmp, host, item) = fixture().await;
    for (name, bytes, valid) in [
        ("inventory", vec![b'x'; 1024 * 1024 + 7], true),
        ("no", vec![b'!'], false),
        ("invalid", vec![b'x'], false),
        ("mismatch", vec![b'x'], false),
        ("empty", vec![], false),
    ] {
        let path = tmp.path().join(name);
        std::fs::write(&path, &bytes).unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let seen = count.clone();
        let result = host
            .preview_import(
                item.clone(),
                path,
                CancellationToken::new(),
                Arc::new(move |_| {
                    seen.fetch_add(1, Ordering::Relaxed);
                }),
            )
            .await;
        if valid {
            let records = result.unwrap();
            assert_eq!(
                records[1]["draft"]["value"]["label"],
                bytes.len().to_string()
            );
            assert_eq!(count.load(Ordering::Relaxed), 1);
        } else {
            assert!(result.is_err(), "{name}");
            if name == "no" {
                assert_eq!(count.load(Ordering::Relaxed), 0);
            }
        }
        assert_eq!(Arc::strong_count(&count), 1);
    }
}

#[tokio::test]
async fn two_authorizations_denial_revocation_and_lock_invalidate_pending_previews() {
    let (tmp, host, _) = fixture().await;
    let revision = host
        .permission_snapshot(ID, "1.0.0")
        .unwrap()
        .policy_revision;
    host.set_permission_mode(ID, "provider.importer", "ask", &revision)
        .unwrap();
    let item = host.importers("en").unwrap().pop().unwrap();
    let mut prompts = host.plugin_requests();
    let path = tmp.path().join("inventory");
    std::fs::write(&path, "hi").unwrap();
    let run = || {
        let (host, path, item) = (host.clone(), path.clone(), item.clone());
        tokio::spawn(async move {
            host.preview_import(item, path, CancellationToken::new(), Arc::new(|_| {}))
                .await
        })
    };
    let preview = run();
    for approve in [true, false] {
        let req = tokio::time::timeout(Duration::from_secs(5), prompts.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(req.plugin_id, ID);
        assert!(req.ask);
        assert_eq!(
            req.args,
            json!([PROVIDER, if approve { "detect" } else { "parse" }])
        );
        if approve {
            req.respond(Ok(None))
        } else {
            req.deny()
        }
    }
    assert!(preview.await.unwrap().is_err());
    // A cancelled permission request must not dismiss the other window's prompt.
    let first = run();
    let first_grant = tokio::time::timeout(Duration::from_secs(5), prompts.recv())
        .await
        .unwrap()
        .unwrap();
    let second = run();
    let second_grant = tokio::time::timeout(Duration::from_secs(5), prompts.recv())
        .await
        .unwrap()
        .unwrap();
    first.abort();
    assert!(first.await.unwrap_err().is_cancelled());
    tokio::time::timeout(Duration::from_secs(2), first_grant.cancellation.cancelled())
        .await
        .unwrap();
    assert!(!second_grant.cancellation.is_cancelled());
    first_grant.respond(Ok(None));
    second_grant.respond(Ok(None));
    let parse = tokio::time::timeout(Duration::from_secs(5), prompts.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(parse.args, json!([PROVIDER, "parse"]));
    parse.respond(Ok(None));
    assert!(second.await.unwrap().is_ok());
    let stale = host.importer_invalidation(&item).unwrap();
    let preview = run();
    let req = tokio::time::timeout(Duration::from_secs(5), prompts.recv())
        .await
        .unwrap()
        .unwrap();
    host.revoke_grants(ID).unwrap();
    req.respond(Ok(None));
    assert!(preview.await.unwrap().is_err());
    assert!(stale.is_cancelled());
    assert!(!host.importer_current(&item));
    host.set_plugins_locked(true);
    assert!(host.importers("en").unwrap().is_empty());
    host.set_plugins_locked(false);
    assert!(run().await.unwrap().is_err());
}

#[tokio::test]
async fn repeated_installation_previews_release_on_cancel_and_success() {
    let (tmp, host, item) = fixture().await;
    let pending = tmp.path().join("pending");
    let valid = tmp.path().join("valid");
    std::fs::write(&pending, "x").unwrap();
    std::fs::write(&valid, "ok").unwrap();
    for _ in 0..100 {
        for path in [&pending, &valid] {
            let cancel = path == &pending;
            let stop = CancellationToken::new();
            let signal = stop.clone();
            let owned = Arc::new(());
            let guard = owned.clone();
            let result = host
                .preview_import(
                    item.clone(),
                    path.clone(),
                    stop,
                    Arc::new(move |_| {
                        let _ = &guard;
                        if cancel {
                            signal.cancel();
                        }
                    }),
                )
                .await;
            assert_eq!(result.is_ok(), !cancel, "{result:?}");
            assert_eq!(Arc::strong_count(&owned), 1);
        }
    }
    host.set_enabled(ID, false).await.unwrap();
    assert!(!host.importer_current(&item));
    assert!(host.importers("en").unwrap().is_empty());
}

#[tokio::test]
async fn maximum_file_is_streamed_and_changed_input_never_enters_a_preview() {
    use qjs::provider::Streams;
    let (tmp, host, item) = fixture().await;
    let path = tmp.path().join("capacity");
    let file = std::fs::File::create(&path).unwrap();
    let limit = validation::MAX_INPUT as u64;
    file.set_len(limit).unwrap();
    let records = host
        .preview_import(
            item,
            path.clone(),
            CancellationToken::new(),
            Arc::new(|_| {}),
        )
        .await
        .unwrap();
    assert_eq!(records[1]["draft"]["value"]["label"], limit.to_string());
    let start = || ImportStream::open(&path, "capacity", Arc::new(|_| {}));
    let (mut stream, sample) = start().unwrap();
    assert!(sample.to_string().len() <= validation::SAMPLE);
    file.set_len(limit + 1).unwrap();
    assert!(stream.read().is_err());
    assert!(start().is_err());
    #[cfg(unix)]
    {
        let link = tmp.path().join("shortcut");
        file.set_len(16).unwrap();
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(ImportStream::open(&link, "shortcut", Arc::new(|_| {})).is_err());
    }
}
