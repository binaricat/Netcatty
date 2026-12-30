//! Installed package tests. All state and synthetic ciphertext stay in the
//! temporary host or in this public-API-only guest.
use super::*;
use std::io::Write;
use tokio::time::timeout;

const ID: &str = "org.example.bucket";
const PROVIDER: &str = "org.example.bucket.storage";
const WAIT: Duration = Duration::from_secs(5);
const SOURCE: &str = r#"
export default {activate(api){
    let account = null, previous = null;
    const store = new Map();
    const ops = {
        async connect({payload,kind,operation}) {
            if (kind!=="sync" || operation!=="connect" || !Object.isFrozen(payload.configuration) ||
                payload.configuration.password || payload.configuration.pin || !payload.operationId.startsWith("sync:connect:"))
                throw Error();
            if (payload.credential) {
                const ref = payload.credential;
                if (ref.kind!=="secret" || ref.key!=="sync-credential" ||
                    (await api.secrets.get(ref.key))?.id!==ref.id ||
                    await api.secrets.getPlaintext(ref.key)!=="temporary-test-value") throw Error();
                const lease=await api.credentials.createLease(ref,{operationId:payload.operationId,purpose:"Transfer test"});
                if (lease.kind!=="secret-lease" || lease.operationId!==payload.operationId) throw Error();
            }
            account = {id:payload.configuration.bucket};
            return {account};
        },
        disconnect(){ account = null; },
        async getAccount(){
            if (!account) {
                try {
                    if (await api.secrets.get("sync-credential")) return {account:{id:"visible"}};
                } catch {}
            }
            if (account?.id==="credential") {
                return {account:{id:(await api.secrets.get("sync-credential")) ? "saved":"pending"}};
            }
            return {account};
        },
        getCapabilities(){ return {revisions:true,conditionalWrites:true,atomicReplacement:true}; },
        async writeObject({payload:p,input,output}) {
            if (p.key==="conflict") throw Object.assign(new Error("private"),{code:"failed_precondition"});
            if (p.key==="failure") throw new Error("private");
            if (p.key==="bad") return {created:true,revision:1};
            if (p.key==="skip") return {created:true};
            if (output || !p.operationId.startsWith("sync:write:")) throw Error();
            const old = store.get(p.key);
            if ("expectedRevision" in p && (old?.revision??null)!==p.expectedRevision)
                throw Error("revision mismatch [private]");
            const revision = String(Number(old?.revision??0)+1);
            const row = {byteLength:p.byteLength,revision};
            if (input) {
                const stream = await input;
                if (p.data!==undefined || p.inputStreamId!==stream.id || p.windowBytes!==262144) throw Error();
                row.chunks = [];
                let count = 0;
                for (;;) {
                    const part = await stream.read();
                    if (part===null) break;
                    count+=part.byteLength;
                    row.chunks.push(part);
                }
                if (count!==p.byteLength) throw Error();
            } else {
                if (p.encoding!=="base64") throw Error();
                row.data = p.data;
            }
            store.set(p.key,row);
            return {created:!old,revision};
        },
        async readObject({payload:p,input,output,cancellationToken}) {
            if (input || !output || output.id!==p.outputStreamId || !p.operationId.startsWith("sync:read:")) throw Error();
            if (p.key==="stale") {
                try {await previous.write(new Uint8Array([7]));} catch {return {found:false};}
                throw Error();
            }
            previous = output;
            if (p.key==="max" || p.key==="tooLarge") {
                const chunk = new Uint8Array(p.windowBytes).fill(5);
                const length = 64*1024*1024;
                for(let offset=0;offset<length;offset+=chunk.length) await output.write(chunk);
                if(p.key==="tooLarge") {
                    try { await output.write(new Uint8Array([1])); } catch {}
                }
                await output.end();
                return {found:true,streamed:true,byteLength:length};
            }
            if (p.key==="inline") return {found:true,encoding:"base64",data:"YQ==",byteLength:2};
            if (p.key==="overflow") return {found:true,encoding:"base64",data:"AAAA".repeat(30721),byteLength:92163};
            if (p.key==="invalid") return {found:true,encoding:"base64",data:"BAD!",byteLength:3};
            if (p.key==="mixed") {await output.write(new Uint8Array([1]));return {found:false};}
            if (p.key==="unfinished") return {found:true,streamed:true,byteLength:0};
            if (p.key==="incorrect") {await output.end();return {found:true,streamed:true,byteLength:1};}
            if (p.key==="wait") {
                account={id:"started"};
                await output.write(new Uint8Array([1]));
                await new Promise(resolve=>cancellationToken.onCancellationRequested(()=>{
                    account={id:"cancelled"};resolve();
                }));
                return {found:false};
            }
            const row = store.get(p.key);
            if (!row) return {found:false};
            const result = {found:true,byteLength:row.byteLength,revision:row.revision,contentType:"application/octet-stream"};
            if (!row.chunks) return {...result,encoding:"base64",data:row.data};
            for (const chunk of row.chunks) await output.write(chunk);
            await output.end();
            return {...result,streamed:true};
        },
        deleteObject({payload:p}) {
            if (p.expectedRevision && store.get(p.key)?.revision!==p.expectedRevision)
                throw Object.assign(Error("private"),{data:{pluginCode:"failed_precondition"}});
            return {deleted:store.delete(p.key)};
        }
    };
    api.subscriptions.add(api.providers.register(api.pluginId+".storage","sync",ops));
}};
"#;

fn mode(host: &DefaultPluginHostService, value: &str) {
    let rev = host
        .permission_snapshot(ID, "1.0.0")
        .unwrap()
        .policy_revision;
    host.set_permission_mode(ID, "provider.sync", value, &rev)
        .unwrap();
}

async fn fixture(
    permission: &str,
) -> (
    tempfile::TempDir,
    Arc<DefaultPluginHostService>,
    HostProvider,
) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("bucket.ncpkg");
    let mut pkg = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let mut manifest = json!({
        "manifestVersion":1,"name":"bucket","id":ID,"version":"1.0.0","publisher":"Example",
        "displayName":"Bucket","engines":{"api":">=0.2.0 <0.3.0","netcatty":">=0.0.0"},
        "main":{"browser":"index.js"},"activationEvents":[format!("onProvider:{PROVIDER}")],
        "features":{"required":["network.credential-lease"]},
        "permissions":{"required":["provider.sync"],"optional":[{"permission":"secrets","resources":["secret:sync-credential"]}]},
        "contributes":{"providers":[{"id":PROVIDER,"kind":"sync","label":"Storage",
            "configurationSchema":{"type":"object","properties":{
                "bucket":{"type":"string"},"password":{"type":"string"},"pin":{"type":"string","writeOnly":true}
            },"required":["bucket","password","pin"],"additionalProperties":false}}]}
    });
    manifest["permissions"]["required"] = json!([]);
    assert!(check_declarations(&manifest).is_err());
    manifest["permissions"]["required"] = json!(["provider.sync"]);
    for (name, data) in [
        ("netcatty.plugin.json", manifest.to_string()),
        ("index.js", SOURCE.into()),
    ] {
        pkg.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        pkg.write_all(data.as_bytes()).unwrap();
    }
    pkg.finish().unwrap();
    let device = netcatty_domain::storage::Device::new(
        root.path().join("test-vault"),
        Arc::new(netcatty_domain::MemorySecretStore::default()),
    );
    let host = Arc::new(
        DefaultPluginHostService::new(root.path().join("profile")).with_device(Some(device)),
    );
    host.install_ncpkg(&path).await.unwrap();
    host.set_enabled(ID, true).await.unwrap();
    let rev = host
        .permission_snapshot(ID, "1.0.0")
        .unwrap()
        .policy_revision;
    host.set_permission_mode(ID, "secrets", "deny", &rev)
        .unwrap();
    mode(&host, permission);
    let provider = host.providers("sync", "en").unwrap().pop().unwrap();
    (root, host, provider)
}

#[tokio::test]
async fn permission_modes_survive_restart_and_clear_only_the_installed_source() {
    let (root, host, provider) = fixture("ask").await;
    drop(provider);
    drop(host);
    let path = root.path().join("profile");
    let db = rusqlite::Connection::open(path.join("plugins.sqlite")).unwrap();
    // Desktop privateOwner(LOCAL_SOURCE, ID) and privateOwner(OFFICIAL_SOURCE, ID).
    let local = format!("permission:source:25bf8e1a2393f1108d37029b3df5593236c755742ec93465bbafa9b290bddcf6:{ID}:provider.sync");
    let official = format!("permission:source:6896191a14f6c66534bac457f50996b9330cd702cb6dbaae4c08d1d213e93d98:{ID}:provider.sync");
    let read = |key: &str| db.query_row("SELECT value_json FROM plugin_host_preferences WHERE key=?", [key], |r| r.get::<_, String>(0));
    assert_eq!(read(&local).unwrap(), "\"ask\"");
    db.execute("INSERT INTO plugin_host_preferences VALUES(?, ?, 1)", [&official[..], "\"allow\""]).unwrap();
    // Worker activation must enforce the mode before Settings ever lists packages.
    let cold = Arc::new(DefaultPluginHostService::new(path.clone()));
    let item = cold.providers("sync", "en").unwrap().pop().unwrap();
    let session = cold.sync_session(&item).await.unwrap();
    assert!(cold.permission_snapshot(ID, "1.0.0").unwrap().policies.iter()
        .any(|p| p.permission == "provider.sync" && p.mode == "ask"));
    drop(session);
    drop(cold);
    let host = DefaultPluginHostService::new(path);
    host.list_installed().await.unwrap();
    let snapshot = || host.permission_snapshot(ID, "1.0.0").unwrap();
    let before = snapshot();
    assert!(before.policies.iter().any(|p| p.permission == "provider.sync" && p.mode == "ask"));
    db.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert!(host.set_permission_mode(ID, "provider.sync", "allow", &before.policy_revision).is_err());
    db.execute_batch("ROLLBACK").unwrap();
    assert_eq!(snapshot(), before);
    mode(&host, "deny");
    assert!(host.set_permission_mode(ID, "provider.sync", "allow", &before.policy_revision).is_err());
    host.uninstall_package(ID, false).await.unwrap();
    assert_eq!(read(&local).unwrap(), "\"deny\"");
    host.install_ncpkg(&root.path().join("bucket.ncpkg")).await.unwrap();
    host.uninstall_package(ID, true).await.unwrap();
    assert!(matches!(read(&local), Err(rusqlite::Error::QueryReturnedNoRows)));
    assert_eq!(read(&official).unwrap(), "\"allow\"");
}

#[tokio::test]
async fn all_operations_use_same_worker_across_inline_and_streamed_round_trips() {
    let (_root, host, item) = fixture("allow").await;
    let session = host.sync_session(&item).await.unwrap();
    let stop = CancellationToken::new();
    assert!(session.get_account(&stop).await.unwrap().is_none());
    let account = session
        .connect(json!({"bucket":"public"}), None, &stop)
        .await
        .unwrap();
    assert_eq!(account, json!({"id":"public"}));
    assert_eq!(session.get_account(&stop).await.unwrap().unwrap(), account);
    assert_eq!(
        session.get_capabilities(&stop).await.unwrap()["conditionalWrites"],
        true
    );
    assert!(session
        .read_object("key", false, &stop)
        .await
        .unwrap()
        .is_none());
    for (n, prefer_stream) in [
        (0, false),
        (0, true),
        (INLINE_BYTES, false),
        (INLINE_BYTES + 1, false),
        (WINDOW_BYTES * 3 + 1, true),
    ] {
        let data = (0..n).map(|i| (i % 251) as u8).collect::<Vec<_>>();
        let created = session
            .write_object("key", data.clone(), Some(None), prefer_stream, &stop)
            .await
            .unwrap();
        assert_eq!(created, json!({"created":true,"revision":"1"}));
        let read = session
            .read_object("key", false, &stop)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(read.bytes, data);
        assert_eq!(read.revision.as_deref(), Some("1"));
        assert_eq!(
            read.content_type.as_deref(),
            Some("application/octet-stream")
        );
        let replaced = session
            .write_object("key", vec![1], Some(Some("1")), true, &stop)
            .await
            .unwrap();
        assert_eq!(replaced, json!({"created":false,"revision":"2"}));
        assert!(matches!(
            session
                .write_object("key", vec![], Some(None), false, &stop)
                .await,
            Err(TransportError::CloudConflict(412))
        ));
        assert!(matches!(
            session.delete_object("key", Some("1"), &stop).await,
            Err(TransportError::CloudConflict(412))
        ));
        assert!(session
            .delete_object("key", Some("2"), &stop)
            .await
            .unwrap());
        assert!(!session.delete_object("key", None, &stop).await.unwrap());
    }
    session.disconnect(&stop).await.unwrap();
    assert!(session.get_account(&stop).await.unwrap().is_none());
    drop(session);
    assert!(host.sync_sessions.lock().is_empty());
}

#[tokio::test]
async fn rejects_invalid_configuration_forged_credentials_and_truncated_transfers() {
    let (_root, host, item) = fixture("allow").await;
    let mut tampered = item.clone();
    tampered.configuration_schema = None;
    assert!(host.sync_session(&tampered).await.is_err());
    assert!(host.sync_sessions.lock().is_empty());
    let session = host.sync_session(&item).await.unwrap();
    let stop = CancellationToken::new();
    for bad in [
        json!({}),
        json!({"bucket":7}),
        json!({"bucket":"x","pin":"private"}),
        json!({"bucket":"x","password":"private"}),
    ] {
        assert!(session.connect(bad, None, &stop).await.is_err());
    }
    for bad in [
        json!({"kind":"secret","id":"not-a-real-secret-reference","key":"sync-credential"}),
        json!({"kind":"credential","id":"not-a-real-vault-credential","extra":"private"}),
    ] {
        assert!(session
            .connect(json!({"bucket":"x"}), Some(bad), &stop)
            .await
            .is_err());
    }
    for key in [
        "",
        "\0",
        "inline",
        "overflow",
        "invalid",
        "mixed",
        "unfinished",
        "incorrect",
        &"x".repeat(1025),
    ] {
        assert!(
            session.read_object(key, false, &stop).await.is_err(),
            "{key}"
        );
    }
    assert!(session
        .read_object("stale", false, &stop)
        .await
        .unwrap()
        .is_none());
    for key in ["failure", "bad", "skip"] {
        let err = session
            .write_object(key, vec![1], None, true, &stop)
            .await
            .unwrap_err();
        assert!(!err.to_string().contains("private"));
    }
    assert!(matches!(
        session
            .write_object("conflict", vec![], None, true, &stop)
            .await,
        Err(TransportError::CloudConflict(412))
    ));
    assert!(session
        .delete_object("key", Some("a\0b"), &stop)
        .await
        .is_err());
    assert!(session
        .delete_object("key", Some(&"x".repeat(257)), &stop)
        .await
        .is_err());
}

#[tokio::test]
async fn asks_each_time_invalidates_sessions_and_never_shares_an_approval() {
    let (_root, host, item) = fixture("ask").await;
    let mut prompts = host.plugin_requests();
    let session = host.sync_session(&item).await.unwrap();
    let stop = CancellationToken::new();
    for grant in [true, false] {
        let approve = async {
            let prompt = timeout(WAIT, prompts.recv()).await.unwrap().unwrap();
            assert!(prompt.ask);
            assert_eq!(prompt.permission, "provider.sync");
            assert_eq!(prompt.args, json!([PROVIDER, "getAccount"]));
            if grant {
                prompt.respond(Ok(None));
            } else {
                prompt.deny();
            }
        };
        let (result, _) = tokio::join!(session.get_account(&stop), approve);
        assert_eq!(result.is_ok(), grant);
    }
    mode(&host, "deny");
    assert!(matches!(
        session.get_account(&stop).await,
        Err(TransportError::Cancelled)
    ));
    drop(session);
    assert!(host.sync_session(&item).await.is_err());
    let fresh = host.providers("sync", "en").unwrap().pop().unwrap();
    let denied = host.sync_session(&fresh).await.unwrap();
    assert!(denied.get_account(&stop).await.is_err());
    drop(denied);
    assert!(host.sync_sessions.lock().is_empty());
}

#[tokio::test]
async fn cancelled_or_abandoned_streams_release_and_notify_and_waiters_are_pruned() {
    let (_root, host, item) = fixture("allow").await;
    let session = host.sync_session(&item).await.unwrap();
    let stop = CancellationToken::new();
    assert!(timeout(Duration::from_millis(25), host.sync_session(&item))
        .await
        .is_err());
    for abort in [false, true] {
        let child = stop.child_token();
        let mut read = Box::pin(session.read_object("wait", true, &child));
        let session_ref = &session;
        let stop_ref = &stop;
        let observe = |id: &'static str| async move {
            timeout(WAIT, async {
                loop {
                    if session_ref
                        .get_account(stop_ref)
                        .await
                        .unwrap()
                        .is_some_and(|account| account["id"] == id)
                    {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap();
        };
        tokio::select! {
            _ = &mut read => panic!("stream completed before cancellation"),
            _ = observe("started") => {}
        }
        if abort {
            drop(read);
        } else {
            child.cancel();
            assert!(matches!(read.await, Err(TransportError::Cancelled)));
        }
        observe("cancelled").await;
        assert!(session
            .read_object("stale", true, &stop)
            .await
            .unwrap()
            .is_none());
    }
    drop(session);
    assert!(host.sync_sessions.lock().is_empty());
}

#[tokio::test]
async fn one_hundred_session_cycles_drop_all_registrations_and_release_streams() {
    let (_root, host, item) = fixture("allow").await;
    let stop = CancellationToken::new();
    let available = host.command_slots.available_permits();
    for n in 0..100 {
        let session = host.sync_session(&item).await.unwrap();
        session
            .connect(json!({"bucket":"repeat"}), None, &stop)
            .await
            .unwrap();
        let data = vec![n; WINDOW_BYTES + 7];
        session
            .write_object("object", data.clone(), Some(None), false, &stop)
            .await
            .unwrap();
        assert_eq!(
            session
                .read_object("object", true, &stop)
                .await
                .unwrap()
                .unwrap()
                .bytes,
            data
        );
        assert!(session.delete_object("object", None, &stop).await.unwrap());
        session.disconnect(&stop).await.unwrap();
        drop(session);
        assert!(host.sync_sessions.lock().is_empty());
        assert_eq!(host.command_slots.available_permits(), available);
    }
}

#[test]
fn limits_follow_electron_and_rejected_transfers_remain_failed() {
    let contract: Value = serde_json::from_str(include_str!("../../contract.json")).unwrap();
    assert_eq!(
        contract["$defs"]["SyncLimits"]["const"]["inlineObjectBytes"],
        INLINE_BYTES
    );
    assert_eq!(
        contract["$defs"]["SyncLimits"]["const"]["maxObjectBytes"],
        MAX_BYTES
    );
    let mut stream = Transfer::output();
    stream.write(&[1]).unwrap();
    stream.end().unwrap();
    assert!(stream.write(&[2]).is_err());
    assert!(stream
        .finish_read(json!({"found":true,"streamed":true,"byteLength":1}))
        .is_err());
}

#[tokio::test]
async fn staged_secrets_are_resolvable_only_in_connect_until_commit() {
    let (_root, host, _) = fixture("allow").await;
    let rev = host
        .permission_snapshot(ID, "1.0.0")
        .unwrap()
        .policy_revision;
    host.set_permission_mode(ID, "secrets", "allow", &rev)
        .unwrap();
    let item = host.providers("sync", "en").unwrap().pop().unwrap();
    let session = host.sync_session(&item).await.unwrap();
    let stop = CancellationToken::new();
    let stage = host
        .stage_sync_credentials(
            &item,
            json!({"bucket":"credential","password":"temporary-test-value"}),
            None,
        )
        .unwrap();
    assert_eq!(stage.configuration, json!({"bucket":"credential"}));
    let config = stage.configuration.clone();
    let reference = stage.credential.clone();
    assert_eq!(
        session
            .connect(config.clone(), reference.clone(), &stop)
            .await
            .unwrap()["id"],
        "credential"
    );
    assert_eq!(
        session.get_account(&stop).await.unwrap().unwrap()["id"],
        "pending"
    );
    stage.commit().unwrap();
    assert_eq!(
        session.get_account(&stop).await.unwrap().unwrap()["id"],
        "saved"
    );
    session
        .connect(config.clone(), reference.clone(), &stop)
        .await
        .unwrap();
    host.clear_sync_credentials(&item).unwrap();
    assert!(session.connect(config, reference, &stop).await.is_err());
}

#[tokio::test]
async fn staged_secrets_stay_private_while_approval_is_pending_and_after_denial() {
    let (_root, host, _) = fixture("ask").await;
    let rev = host
        .permission_snapshot(ID, "1.0.0")
        .unwrap()
        .policy_revision;
    host.set_permission_mode(ID, "secrets", "allow", &rev)
        .unwrap();
    let item = host.providers("sync", "en").unwrap().pop().unwrap();
    let mut prompts = host.plugin_requests();
    let session = host.sync_session(&item).await.unwrap();
    let stop = CancellationToken::new();
    let stage = host
        .stage_sync_credentials(
            &item,
            json!({"bucket":"credential","password":"temporary-test-value"}),
            None,
        )
        .unwrap();
    let mut connect =
        Box::pin(session.connect(stage.configuration.clone(), stage.credential.clone(), &stop));
    let pending = tokio::select! {
        _ = &mut connect => panic!("connect completed without approval"),
        p = timeout(WAIT,prompts.recv()) => p.unwrap().unwrap(),
    };
    assert!(pending.ask);
    assert_eq!(pending.args, json!([PROVIDER, "connect"]));
    let mut denied = Some((pending, connect));
    for _ in 0..2 {
        let approve = async {
            let prompt = timeout(WAIT, prompts.recv()).await.unwrap().unwrap();
            assert!(prompt.ask);
            assert_eq!(prompt.args, json!([PROVIDER, "getAccount"]));
            prompt.respond(Ok(None));
        };
        let (account, _) = tokio::join!(session.get_account(&stop), approve);
        assert!(account.unwrap().is_none());
        if let Some((pending, connect)) = denied.take() {
            pending.deny();
            assert!(connect.await.is_err());
        }
    }
}

#[tokio::test]
async fn advertised_stream_limit_is_inclusive_and_overrun_cannot_be_hidden() {
    let (_root, host, item) = fixture("allow").await;
    let session = host.sync_session(&item).await.unwrap();
    let stop = CancellationToken::new();
    let object = session
        .read_object("max", true, &stop)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(object.bytes.len(), PluginSyncSession::MAX_OBJECT_BYTES);
    assert_eq!(object.bytes.first(), Some(&5));
    assert_eq!(object.bytes.last(), Some(&5));
    drop(object);
    assert!(session.read_object("tooLarge", true, &stop).await.is_err());
    assert!(session
        .read_object("missing", true, &stop)
        .await
        .unwrap()
        .is_none());
}
