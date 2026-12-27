use super::*;
use crate::plugin_host::{qjs::CommandPending, DefaultPluginHostService, PluginRequest};
use serde_json::json;
use std::time::Duration;

const ID: &str = "example.port-forward";
const VERSION: &str = "1.0.0";
const TOKEN: &str = "hb_0123456789abcdef0123456789abcdef";

fn valid(op: &str, input: Json) -> bool {
    validate(op, &mut json!([input]))
}

#[test]
fn port_forward_schemas_enforce_loopback_bind_and_bounds() {
    assert!(valid(
        "portForward.create",
        json!({"hostBindingToken": TOKEN, "label": "PG", "type": "local", "localPort": 5432, "remoteHost": "127.0.0.1", "remotePort": 5432})
    ));
    for good_bind in ["127.0.0.1", "::1", "localhost"] {
        assert!(valid(
            "portForward.create",
            json!({"hostBindingToken": TOKEN, "label": "SOCKS", "type": "dynamic", "localPort": 1080, "bindAddress": good_bind})
        ));
    }
    for bad_bind in ["0.0.0.0", "::", "192.168.1.10", "example.com"] {
        assert!(!valid(
            "portForward.create",
            json!({"hostBindingToken": TOKEN, "label": "Expose", "type": "local", "localPort": 5432, "bindAddress": bad_bind})
        ));
    }
    for bad in [
        json!({"hostBindingToken": "short", "label": "PG", "type": "local", "localPort": 5432}),
        json!({"hostBindingToken": TOKEN, "label": "", "type": "local", "localPort": 5432}),
        json!({"hostBindingToken": TOKEN, "label": "PG", "type": "local", "localPort": 0}),
        json!({"hostBindingToken": TOKEN, "label": "PG", "type": "local", "localPort": 65536}),
        json!({"hostBindingToken": TOKEN, "label": "PG", "type": "invalid", "localPort": 5432}),
        json!({"hostBindingToken": TOKEN, "label": "PG", "type": "local", "localPort": 5432, "extra": true}),
    ] {
        assert!(!valid("portForward.create", bad));
    }

    for op in ["portForward.start", "portForward.stop", "portForward.delete"] {
        assert!(valid(op, json!({"ruleId": "pf-1"})));
        assert!(!valid(op, json!({"ruleId": ""})));
        assert!(!valid(op, json!({"ruleId": "bad\n"})));
        assert!(!valid(op, json!({"ruleId": "pf-1", "extra": 1})));
    }

    let mut args = json!([{"ignored": true}]);
    assert!(validate("portForward.list", &mut args));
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
            ["vault.metadata", "portForward.read", "portForward.manage"]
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
async fn all_five_port_forward_rpcs_forward_with_exact_permissions() {
    for mode in ["allow", "ask"] {
        let mut h = Harness::new(mode);
        if mode == "allow" {
            h.host.set_tokio_handle(tokio::runtime::Handle::current());
        }
        for (name, params, method, permission, response) in [
            (
                "list",
                None,
                "portForward.list",
                "portForward.read",
                json!({"rules": []}),
            ),
            (
                "create",
                Some(json!({"hostBindingToken": TOKEN, "label": "PG", "type": "local", "localPort": 5432, "remoteHost": "127.0.0.1", "remotePort": 5432})),
                "portForward.create",
                "portForward.manage",
                json!({"ok": true, "rule": {"id": "pf-1", "label": "PG", "type": "local", "localPort": 5432, "bindAddress": "127.0.0.1", "status": "inactive"}}),
            ),
            (
                "start",
                Some(json!({"ruleId": "pf-1"})),
                "portForward.start",
                "portForward.manage",
                json!({"ok": true}),
            ),
            (
                "stop",
                Some(json!({"ruleId": "pf-1"})),
                "portForward.stop",
                "portForward.manage",
                json!({"ok": true}),
            ),
            (
                "delete",
                Some(json!({"ruleId": "pf-1"})),
                "portForward.delete",
                "portForward.manage",
                json!({"ok": true}),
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
async fn denied_featureless_and_non_loopback_port_forward_calls_never_reach_shell() {
    for issue in ["deny_manage", "missing_feature", "missing_permission", "non_loopback"] {
        let mut h = Harness::new("allow");
        let mut args = json!({"hostBindingToken": TOKEN, "label": "PG", "type": "local", "localPort": 5432});
        match issue {
            "deny_manage" => {
                h.host.restore_permission_modes(
                    [
                        (format!("{ID}:portForward.read"), "allow".into()),
                        (format!("{ID}:portForward.manage"), "deny".into()),
                    ]
                    .into(),
                );
            }
            "missing_feature" => h.manifest["features"] = json!({"required": ["vault.host-actions"]}),
            "missing_permission" => {
                h.manifest["permissions"]["required"] = json!(["commands", "portForward.read"]);
            }
            "non_loopback" => args["bindAddress"] = json!("0.0.0.0"),
            _ => {}
        }
        let call = h.invoke("create", Some(args));
        let result = tokio::task::spawn_blocking(move || call.wait());
        tokio::select! {
            r = result => assert!(r.unwrap().is_err(), "expected failure for {issue}"),
            _ = h.requests.recv() => panic!("unexpected host request for {issue}"),
        }
    }
}

#[tokio::test]
async fn midflight_revoke_cancels_port_forward_and_blocks_followup() {
    let mut h = Harness::new("ask");
    let call = h.invoke("start", Some(json!({"ruleId": "pf-1"})));
    let req = h.receive().await;
    assert!(req.ask);
    let revision = h
        .host
        .permission_snapshot(ID, VERSION)
        .unwrap()
        .policy_revision;
    h.host
        .set_permission_mode(ID, "portForward.manage", "deny", &revision)
        .unwrap();
    assert!(req.cancellation.is_cancelled());
    req.respond(Ok(Some(json!({"ok": true}))));
    assert!(call.wait().is_err());

    let next = h.invoke("start", Some(json!({"ruleId": "pf-1"})));
    assert!(next.wait().is_err());
    assert!(h.requests.is_empty());
}
