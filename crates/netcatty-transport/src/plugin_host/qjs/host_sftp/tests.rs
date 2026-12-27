use super::*;
use crate::plugin_host::{qjs::CommandPending, DefaultPluginHostService, PluginRequest};
use serde_json::json;
use std::time::Duration;

const ID: &str = "example.host-sftp";
const VERSION: &str = "1.0.0";
const TOKEN: &str = "hb_0123456789abcdef0123456789abcdef";

fn valid(op: &str, input: Json) -> bool {
    validate(op, &mut json!([input]))
}

#[test]
fn host_sftp_and_vault_annotation_schemas_enforce_bounds() {
    assert!(valid("vault.sftp.listDir", json!({"hostBindingToken": TOKEN, "path": "/srv"})));
    assert!(valid("vault.sftp.stat", json!({"hostBindingToken": TOKEN, "path": "/srv/a"})));
    assert!(valid("vault.sftp.mkdir", json!({"hostBindingToken": TOKEN, "path": "/srv/new"})));
    assert!(valid(
        "vault.sftp.readFile",
        json!({"hostBindingToken": TOKEN, "path": "/srv/a", "encoding": "base64", "maxBytes": 2097152})
    ));
    assert!(valid(
        "vault.sftp.writeFile",
        json!({"hostBindingToken": TOKEN, "path": "/srv/a", "data": "hello", "encoding": "utf8"})
    ));
    assert!(valid(
        "vault.sftp.delete",
        json!({"hostBindingToken": TOKEN, "path": "/srv/a", "recursive": true})
    ));
    assert!(valid(
        "vault.updateHostNotes",
        json!({"hostBindingToken": TOKEN, "notes": "primary node"})
    ));
    assert!(valid(
        "vault.updateHostTags",
        json!({"hostBindingToken": TOKEN, "tags": ["prod", "edge"]})
    ));

    // Bad paths, short tokens, extra keys, control chars, destructive deletes, >2MiB writes
    for bad in [
        json!({"hostBindingToken": "short", "path": "/srv"}),
        json!({"hostBindingToken": TOKEN, "path": ""}),
        json!({"hostBindingToken": TOKEN, "path": "/a\u{0}b"}),
        json!({"hostBindingToken": TOKEN, "path": "/srv", "extra": true}),
    ] {
        assert!(!valid("vault.sftp.listDir", bad));
    }
    for bad_delete in ["/", ".", "..", "~", "~/", "///..//"] {
        assert!(!valid(
            "vault.sftp.delete",
            json!({"hostBindingToken": TOKEN, "path": bad_delete})
        ));
    }
    assert!(!valid(
        "vault.sftp.readFile",
        json!({"hostBindingToken": TOKEN, "path": "/srv/a", "maxBytes": 2_097_153})
    ));
    assert!(!valid(
        "vault.sftp.writeFile",
        json!({"hostBindingToken": TOKEN, "path": "/srv/a", "data": "x".repeat(2_097_153), "encoding": "utf8"})
    ));
    assert!(!valid(
        "vault.updateHostNotes",
        json!({"hostBindingToken": TOKEN, "notes": "a\u{0}b"})
    ));
    assert!(!valid(
        "vault.updateHostTags",
        json!({"hostBindingToken": TOKEN, "tags": ["dup", "dup"]})
    ));
    assert!(!valid(
        "vault.updateHostTags",
        json!({"hostBindingToken": TOKEN, "tags": ["bad\nchar"]})
    ));

    let mut args = json!([{"ignored": true}, "extra"]);
    assert!(validate("vault.listGroups", &mut args));
    assert_eq!(args, json!([]));
}

struct Harness {
    host: DefaultPluginHostService,
    requests: tokio::sync::mpsc::Receiver<PluginRequest>,
    manifest: Json,
    dir: tempfile::TempDir,
}

impl Harness {
    fn new(mode: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("main.js"), include_str!("fixture/main.js")).unwrap();
        let host = DefaultPluginHostService::new(dir.path().join("plugins"));
        let mut modes: std::collections::BTreeMap<String, String> =
            ["vault.metadata", "vault.write", "sftp.read", "sftp.write"]
                .map(|p| (format!("{ID}:{p}"), mode.to_owned()))
                .into();
        modes.insert(format!("{ID}:storage"), "allow".into());
        host.restore_permission_modes(modes);
        let requests = host.plugin_requests();
        let manifest =
            serde_json::from_str(include_str!("fixture/netcatty.plugin.json")).unwrap();
        Self {
            host,
            requests,
            manifest,
            dir,
        }
    }

    fn invoke(&self, name: &str, params: Option<Json>) -> CommandPending {
        self.host
            .workers
            .start_command(
                ID,
                self.dir.path().into(),
                self.manifest.clone(),
                &format!("{ID}.{name}"),
                params,
                json!({"source":"host","context":{"netcatty.surface":"keybinding"}}),
            )
            .unwrap()
    }

    async fn receive(&mut self) -> PluginRequest {
        tokio::time::timeout(Duration::from_secs(4), self.requests.recv())
            .await
            .unwrap()
            .unwrap()
    }
}

#[tokio::test]
async fn all_nine_sftp_and_vault_annotation_rpcs_forward_with_exact_permissions() {
    for mode in ["allow", "ask"] {
        let mut h = Harness::new(mode);
        if mode == "allow" {
            h.host.set_tokio_handle(tokio::runtime::Handle::current());
        }
        for (name, params, method, permission, response) in [
            (
                "listDir",
                Some(json!({"hostBindingToken": TOKEN, "path": "/srv"})),
                "vault.sftp.listDir",
                "sftp.read",
                json!({"path": "/srv", "entries": [], "truncated": false}),
            ),
            (
                "stat",
                Some(json!({"hostBindingToken": TOKEN, "path": "/srv/a"})),
                "vault.sftp.stat",
                "sftp.read",
                json!({"exists": true, "type": "file", "size": 4, "mtime": 1700000000}),
            ),
            (
                "readFile",
                Some(json!({"hostBindingToken": TOKEN, "path": "/srv/a", "maxBytes": 16})),
                "vault.sftp.readFile",
                "sftp.read",
                json!({"data": "abcd", "encoding": "utf8", "bytes": 4, "truncated": false}),
            ),
            (
                "writeFile",
                Some(json!({"hostBindingToken": TOKEN, "path": "/srv/a", "data": "abcd", "encoding": "utf8"})),
                "vault.sftp.writeFile",
                "sftp.write",
                json!({"bytesWritten": 4}),
            ),
            (
                "mkdir",
                Some(json!({"hostBindingToken": TOKEN, "path": "/srv/sub"})),
                "vault.sftp.mkdir",
                "sftp.write",
                json!({"created": true}),
            ),
            (
                "delete",
                Some(json!({"hostBindingToken": TOKEN, "path": "/srv/a", "recursive": false})),
                "vault.sftp.delete",
                "sftp.write",
                json!({"deleted": true}),
            ),
            (
                "listGroups",
                None,
                "vault.listGroups",
                "vault.metadata",
                json!({"groups": [{"path": "Prod", "hostCount": 2}]}),
            ),
            (
                "updateHostNotes",
                Some(json!({"hostBindingToken": TOKEN, "notes": "db primary"})),
                "vault.updateHostNotes",
                "vault.write",
                json!({"updated": true}),
            ),
            (
                "updateHostTags",
                Some(json!({"hostBindingToken": TOKEN, "tags": ["prod"]})),
                "vault.updateHostTags",
                "vault.write",
                json!({"updated": true}),
            ),
        ] {
            let call = h.invoke(name, params.clone());
            let req = h.receive().await;
            assert_eq!(req.plugin_id, ID);
            assert_eq!(req.method, method);
            assert_eq!(req.permission, permission);
            assert_eq!(req.ask, mode == "ask");
            let expected = match &params {
                Some(p) => json!([p.clone()]),
                None => json!([]),
            };
            assert_eq!(req.args, expected);
            req.respond(Ok(Some(response.clone())));
            assert_eq!(call.wait().unwrap(), response);
        }
    }
}

#[tokio::test]
async fn sftp_read_permission_never_authorizes_sftp_write_and_missing_feature_blocks() {
    for issue in ["deny_write", "missing_feature", "missing_permission", "root_delete"] {
        let mut h = Harness::new("allow");
        let mut args = json!({"hostBindingToken": TOKEN, "path": "/srv/file.txt"});
        match issue {
            "deny_write" => {
                h.host.restore_permission_modes(
                    [
                        (format!("{ID}:sftp.read"), "allow".into()),
                        (format!("{ID}:sftp.write"), "deny".into()),
                    ]
                    .into(),
                );
            }
            "missing_feature" => h.manifest["features"] = json!({"required": ["vault.host-actions"]}),
            "missing_permission" => {
                h.manifest["permissions"]["required"] = json!(["commands", "sftp.read"]);
            }
            "root_delete" => args["path"] = json!("/"),
            _ => {}
        }
        let call = h.invoke("delete", Some(args));
        let result = tokio::task::spawn_blocking(move || call.wait());
        tokio::select! {
            r = result => assert!(r.unwrap().is_err(), "expected failure for {issue}"),
            _ = h.requests.recv() => panic!("unexpected host request for {issue}"),
        }
    }
}

#[tokio::test]
async fn cancellation_token_rejects_precancelled_and_cancels_midflight_with_disposer() {
    let mut h = Harness::new("allow");
    let pre = h.invoke(
        "readCancelled",
        Some(json!({"hostBindingToken": TOKEN, "path": "/srv/a"})),
    );
    let result = tokio::task::spawn_blocking(move || pre.wait());
    tokio::select! {
        r = result => assert!(r.unwrap().is_err()),
        _ = h.requests.recv() => panic!("pre-cancelled request must not reach host"),
    }

    let mid = h.invoke(
        "readMidFlightCancel",
        Some(json!({"hostBindingToken": TOKEN, "path": "/srv/a"})),
    );
    let outcome = mid.wait().unwrap();
    assert_eq!(outcome["cancelled"], true);
    assert_eq!(outcome["disposed"], true);
}

#[tokio::test]
async fn midflight_revoke_cancels_pending_sftp_and_rejects_subsequent_calls() {
    let mut h = Harness::new("ask");
    let call = h.invoke(
        "writeFile",
        Some(json!({"hostBindingToken": TOKEN, "path": "/srv/a", "data": "hi"})),
    );
    let req = h.receive().await;
    assert!(req.ask);
    let revision = h
        .host
        .permission_snapshot(ID, VERSION)
        .unwrap()
        .policy_revision;
    h.host
        .set_permission_mode(ID, "sftp.write", "deny", &revision)
        .unwrap();
    assert!(req.cancellation.is_cancelled());
    req.respond(Ok(Some(json!({"bytesWritten": 2}))));
    assert!(call.wait().is_err());

    let next = h.invoke(
        "writeFile",
        Some(json!({"hostBindingToken": TOKEN, "path": "/srv/a", "data": "hi"})),
    );
    assert!(next.wait().is_err());
    assert!(h.requests.is_empty());
}

#[test]
fn host_action_schema_rejects_conflicting_references_and_ambiguous_targets() {
    let target = json!({
        "kind":"host.selection","scope":"metadata","handle":"a".repeat(32),
        "revision":"rev1","expiresAt":1000
    });
    let selected = json!({"target":target, "expectedRevision":"rev1"});
    assert!(valid("vault.requestConnect", selected.clone()));
    assert!(valid("vault.revokeHostBinding", json!(TOKEN)));
    assert!(valid("vault.resolveHostBindings", json!({"hostBindingTokens":[TOKEN]})));
    assert!(valid("vault.selectHosts", json!({"title":"主机","durable":true})));
    let picker = |durable: bool, tokens: Json| valid("vault.selectHosts",
        json!({"title":"主机","durable":durable,"reuseHostBindingTokens":tokens}));
    assert!(picker(true, json!([TOKEN])));
    assert!(!picker(false, json!([TOKEN])));
    assert!(!picker(true, json!([TOKEN,TOKEN])));
    assert!(!picker(true, json!(["bad"])));
    assert!(!picker(true, json!([])));
    assert!(valid("vault.probeHost", json!({"hostBindingToken":TOKEN, "protocol":"vnc","port":5900})));
    assert!(!valid("vault.probeHost", json!({"hostBindingToken":TOKEN,"port":70000})));
    assert!(!valid("vault.execHostCommand", json!({"hostBindingToken":TOKEN,"command":"界".repeat(3000)})));
    assert!(!valid("vault.execHostCommand", json!({"hostBindingToken":TOKEN,"command":"true","timeoutMs":0})));
    let mut mixed = selected;
    mixed["hostBindingToken"] = json!(TOKEN);
    assert!(!valid("vault.requestConnect", mixed.clone()));
    mixed["endpoint"] = json!("tcp://127.0.0.1:5432");
    assert!(!valid("network.stream.connectViaHost", mixed));
    assert!(!valid("vault.requestConnect", json!({"target":target})));
    assert!(!valid("vault.requestConnect", json!({"hostBindingToken":TOKEN,"mode":"shell"})));
    assert!(!valid("vault.revokeHostBinding", json!({"hostBindingToken":TOKEN})));
    assert!(!valid("vault.selectHosts", json!({"title":"bad\nlabel"})));
    assert!(!valid("vault.selectHosts", json!({"title":"x","durable":"false"})));
    assert!(!valid("vault.resolveHostBindings", json!({"hostBindingTokens":[TOKEN,TOKEN]})));
    assert!(!valid("vault.resolveHostBindings", json!({"hostBindingTokens":[]})));
}

#[tokio::test]
async fn binding_revocation_uses_manifest_priority_and_respects_explicit_denials() {
    for (optional, permission) in [
        (json!([]), "vault.metadata"),
        (json!([{"permission":"network.hostStream","resources":["*"]}]), "network.hostStream"),
        (json!(["network.hostStream","vault.hostExec"]), "vault.hostExec"),
    ] {
        for mode in ["ask", "deny"] {
            let mut h = Harness::new("allow");
            h.manifest["permissions"]["optional"] = optional.clone();
            h.host.restore_permission_modes([
                (format!("{ID}:storage"), "allow".to_owned()),
                (format!("{ID}:{permission}"), mode.to_owned()),
            ].into());
            let call = h.invoke("revokeHostBinding", Some(json!({"hostBindingToken":TOKEN})));
            if mode == "deny" {
                assert!(call.wait().is_err());
                assert!(h.requests.try_recv().is_err());
            } else {
                let req = h.receive().await;
                assert_eq!(req.method, "vault.revokeHostBinding");
                assert_eq!(req.permission, permission);
                assert!(!req.ask);
                req.respond(Ok(Some(json!({"revoked":true}))));
                assert_eq!(call.wait().unwrap()["revoked"], true);
            }
        }
    }
}

#[test]
fn durable_picker_checks_expected_public_metadata() {
    let host = json!({"label":"East","hostname":"east.invalid","username":"demo",
        "protocol":"ssh","port":22,"group":""});
    let picker = |items: Json, durable: bool| valid("vault.selectHosts", json!({
        "title":"Restore","durable":durable,"expectedHostMetadata":items
    }));
    assert!(picker(json!([host]), true));
    assert!(!picker(json!([host]), false));
    assert!(!picker(json!([host, host]), true));
    assert!(!picker(json!([]), true));
    for (field, bad) in [
        ("password", json!("invalid")), ("id", json!("unknown")), ("hostname", json!("")),
        ("port", json!(0)), ("port", json!(65536)), ("protocol", json!("local")),
        ("username", Json::Null), ("group", json!("a".repeat(1025)))
    ] {
        let mut invalid = host.clone();
        invalid[field] = bad;
        assert!(!picker(json!([invalid]), true));
    }
    let many = (0..129).map(|i| {
        let mut item = host.clone();
        item["label"] = json!(i.to_string());
        item
    }).collect::<Vec<_>>();
    assert!(picker(json!(&many[..128]), true));
    assert!(!picker(json!(many), true));
}

#[tokio::test]
async fn guarded_picker_still_requires_metadata_permission_and_forwards_cancellation() {
    let params = json!({
        "title":"Restore SFTP host", "durable":true, "reuseHostBindingTokens":[TOKEN],
        "expectedHostMetadata":[{"label":"Web", "hostname":"web.invalid", "port":22,
            "username":"demo", "protocol":"ssh", "group":"Production"}]
    });
    for mode in ["ask", "deny"] {
        let mut harness = Harness::new(mode);
        let call = harness.invoke("selectHosts", Some(params.clone()));
        if mode == "deny" {
            assert!(call.wait().is_err());
            assert!(harness.requests.try_recv().is_err());
            continue;
        }
        let request = harness.receive().await;
        assert_eq!(request.method, "vault.selectHosts");
        assert_eq!(request.permission, "vault.metadata");
        assert_eq!(request.args[0], params);
        let result = json!({"cancelled":true, "reason":"selectionMismatch", "hosts":[], "groups":[]});
        request.respond(Ok(Some(result.clone())));
        assert_eq!(call.wait().unwrap(), result);
    }
}
