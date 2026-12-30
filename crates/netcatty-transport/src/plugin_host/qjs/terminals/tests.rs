use super::*;
use crate::plugin_host::{qjs::CommandPending, DefaultPluginHostService, PluginRequest};
use serde_json::json;
use std::time::Duration;

const ID: &str = "example.terminals";
const VERSION: &str = "1.0.0";

fn valid(op: &str, input: Json) -> bool {
    validate(op, &mut json!([input]))
}

#[test]
fn shared_contract_bounds_and_control_characters_are_checked() {
    assert!(valid("terminals.readScreen", json!({"sessionId":"sess-1"})));
    assert!(valid(
        "terminals.readScreen",
        json!({"sessionId":"sess-1","maxRows":300})
    ));
    for bad in [
        json!({"sessionId":""}),
        json!({"maxRows":80}),
        json!({"sessionId":"sess-1","maxRows":301}),
        json!({"sessionId":"sess-1","maxRows":0}),
        json!({"sessionId":"sess-1","maxRows":"80"}),
        json!({"sessionId":"sess\u{7f}"}),
        json!({"sessionId":"sess-1","extra":true}),
        json!({"sessionId":"s".repeat(129)}),
    ] {
        assert!(!valid("terminals.readScreen", bad));
    }

    assert!(valid(
        "terminals.sendInput",
        json!({"sessionId":"sess-1","data":"ls\n"})
    ));
    for bad in [
        json!({"sessionId":"sess-1"}),
        json!({"sessionId":"sess-1","data":""}),
        json!({"sessionId":"sess-1","data":"a\u{0}"}),
        json!({"sessionId":"sess-1","data":"a".repeat(8193)}),
        json!({"sessionId":"sess-1","data":"ls","paste":true}),
    ] {
        assert!(!valid("terminals.sendInput", bad));
    }

    assert!(valid("workspace.focusTab", json!({"tabId":"vault"})));
    for bad in [
        json!({}),
        json!({"tabId":""}),
        json!({"tabId":"a\u{1f}"}),
        json!({"tabId":"v","extra":1}),
    ] {
        assert!(!valid("workspace.focusTab", bad));
    }
}

#[test]
fn parameterless_operations_drop_plugin_arguments() {
    for op in [
        "terminals.listSessions",
        "terminals.openLocal",
        "workspace.listTabs",
    ] {
        let mut args = json!([{"unexpected":true}, "extra"]);
        assert!(validate(op, &mut args));
        assert_eq!(args, json!([]));
        let mut none = json!([]);
        assert!(validate(op, &mut none));
    }
    let mut empty = json!([]);
    assert!(!validate("terminals.readScreen", &mut empty));
    assert!(!validate("terminals.unknown", &mut json!([{}])));
    assert!(!validate("terminals.readScreen", &mut json!("not-an-array")));
    assert!(handles("workspace.focusTab"));
    assert!(!handles("workspace.unknown"));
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
        std::fs::write(
            dir.path().join("main.js"),
            include_str!("fixture/main.js"),
        )
        .unwrap();
        let host = DefaultPluginHostService::new(dir.path().join("plugins"));
        host.restore_permission_modes(
            [
                "terminal.metadata",
                "terminal.output",
                "terminal.input",
                "ui.interact",
                "workspace.read",
                "workspace.navigate",
            ]
            .map(|p| (format!("{ID}:{p}"), mode.to_owned()))
            .into(),
        );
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
async fn every_operation_forwards_with_its_own_permission_and_arguments() {
    for mode in ["allow", "ask"] {
        let mut h = Harness::new(mode);
        if mode == "allow" {
            h.host.set_tokio_handle(tokio::runtime::Handle::current());
        }
        for (name, params, method, permission, response) in [
            (
                "listSessions",
                None,
                "terminals.listSessions",
                "terminal.metadata",
                json!({"sessions":[]}),
            ),
            (
                "readScreen",
                Some(json!({"sessionId":"sess-1","maxRows":10})),
                "terminals.readScreen",
                "terminal.output",
                json!({"sessionId":"sess-1","rows":24,"cols":80,"lines":[]}),
            ),
            (
                "sendInput",
                Some(json!({"sessionId":"sess-1","data":"ls"})),
                "terminals.sendInput",
                "terminal.input",
                json!({"sent":true}),
            ),
            (
                "openLocal",
                None,
                "terminals.openLocal",
                "ui.interact",
                json!({"opened":true,"sessionId":"sess-tab-local-1"}),
            ),
            (
                "listTabs",
                None,
                "workspace.listTabs",
                "workspace.read",
                json!({"activeTabId":"vault","tabs":[]}),
            ),
            (
                "focusTab",
                Some(json!({"tabId":"vault"})),
                "workspace.focusTab",
                "workspace.navigate",
                json!({"focused":true}),
            ),
        ] {
            let call = h.invoke(name, params.clone());
            let req = h.receive().await;
            assert_eq!(req.plugin_id, ID);
            assert_eq!(req.method, method);
            assert_eq!(req.permission, permission);
            assert_eq!(req.ask, mode == "ask");
            let expected = match &params {
                Some(params) => json!([params.clone()]),
                None => json!([]),
            };
            assert_eq!(req.args, expected);
            req.respond(Ok(Some(response.clone())));
            assert_eq!(call.wait().unwrap(), response);
        }
    }
}

#[tokio::test]
async fn unsupported_denied_and_malformed_calls_never_reach_the_shell() {
    for issue in ["deny", "feature", "permission", "malformed"] {
        let mut h = Harness::new(if issue == "deny" { "deny" } else { "ask" });
        let mut args = json!({"sessionId":"sess-1","data":"ls"});
        match issue {
            "feature" => h.manifest["features"] = json!({}),
            "permission" => {
                h.manifest["permissions"]["required"] = json!(["commands", "terminal.output"])
            }
            "malformed" => args["data"] = json!("a\u{0}"),
            _ => {}
        }
        let call = h.invoke("sendInput", Some(args));
        let result = tokio::task::spawn_blocking(move || call.wait());
        tokio::select! {
            r = result => assert!(r.unwrap().is_err()),
            _ = h.requests.recv() => panic!("unexpected prompt or operation for {issue}"),
        }
    }
}

#[tokio::test]
async fn late_approval_is_cancelled_and_a_revoked_grant_stops_the_next_call() {
    let mut h = Harness::new("ask");
    let call = h.invoke("sendInput", Some(json!({"sessionId":"sess-1","data":"ls"})));
    let req = h.receive().await;
    assert!(req.ask);
    let revision = h
        .host
        .permission_snapshot(ID, VERSION)
        .unwrap()
        .policy_revision;
    h.host
        .set_permission_mode(ID, "terminal.input", "deny", &revision)
        .unwrap();
    assert!(req.cancellation.is_cancelled());
    assert!(!h.host.grant_session_permission(&req));
    assert!(h.host.permission_snapshot(ID, VERSION).unwrap().grants.is_empty());
    req.respond(Ok(Some(json!({"sent":true}))));
    assert!(call.wait().is_err());
    let next = h.invoke("sendInput", Some(json!({"sessionId":"sess-1","data":"ls"})));
    assert!(next.wait().is_err());
    assert!(h.requests.is_empty());
}

#[tokio::test]
async fn one_hundred_operations_release_their_workers_and_pending_requests() {
    let mut h = Harness::new("allow");
    h.host.set_tokio_handle(tokio::runtime::Handle::current());
    for n in 0..100 {
        let call = h.invoke("readScreen", Some(json!({"sessionId":"sess-1"})));
        let req = h.receive().await;
        let weak = h.host.workers.workers.lock()[ID].clone();
        let token = req.cancellation.clone();
        if n % 2 == 0 {
            req.respond(Ok(Some(json!({"sessionId":"sess-1","rows":24,"cols":80,"lines":[]}))));
            assert!(call.wait().is_ok());
        } else {
            drop(call);
            assert!(token.is_cancelled());
            drop(req);
        }
        assert!(weak.upgrade().is_none());
        assert!(token.is_cancelled());
        assert!(h.requests.is_empty());
    }
}

#[test]
fn selection_sharing_and_input_draft_validation_enforces_caps() {
    assert!(valid("terminals.shareSelection", json!("Share current selection")));
    assert!(valid("terminals.readSelection", json!({"title": "Share selection"})));
    let mut empty_args = json!([]);
    assert!(validate("terminals.shareSelection", &mut empty_args));
    assert_eq!(empty_args[0]["title"], "Share terminal selection");
    assert!(!valid("terminals.shareSelection", json!("bad\u{0}title")));
    assert!(!valid("terminals.shareSelection", json!({"extra": true})));

    let handle = "a".repeat(64);
    assert!(valid(
        "terminals.proposeInput",
        json!({"handle": handle, "text": "ls -la", "title": "Draft"})
    ));
    let mut positional = json!([handle, "echo hi", "Check draft"]);
    assert!(validate("terminals.proposeInput", &mut positional));
    assert_eq!(positional[0]["text"], "echo hi");
    assert_eq!(positional[0]["title"], "Check draft");

    // > 4096 UTF-8 bytes or NUL rejected.
    let over = "x".repeat(4097);
    assert!(!valid(
        "terminals.proposeInput",
        json!({"handle": handle, "text": over})
    ));
    assert!(!valid(
        "terminals.proposeInput",
        json!({"handle": handle, "text": "echo\u{0}bad"})
    ));
    assert!(!valid(
        "terminals.proposeInput",
        json!({"handle": "short", "text": "ls"})
    ));
}

#[tokio::test]
async fn selection_drafts_selected_context_and_session_grants_forward_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("main.js"),
        r#"
export default {
  activate(api) {
    const reg = (name, fn) => api.subscriptions.add(
      api.commands.registerCommand(api.pluginId + "." + name, fn)
    );
    reg("features", () => Array.from(api.enabledFeatures));
    reg("share", () => api.terminals.shareSelection("Inspect error"));
    reg("draft", (p) => api.terminals.proposeInput(p.handle, p.text, p.title));
    reg("ctxList", () => api.selectedContext.list());
    reg("ctxRead", (p) => api.selectedContext.read(p));
    reg("listSessions", () => api.terminals.listSessions());
  }
};
"#,
    )
    .unwrap();
    let manifest = json!({
        "manifestVersion": 1,
        "name": "b2",
        "id": "example.b2",
        "version": "1.0.0",
        "publisher": "Example",
        "displayName": "B2",
        "engines": {"api": ">=0.2.0 <0.3.0", "netcatty": ">=0.0.0"},
        "main": {"browser": "main.js"},
        "activationEvents": [
            "onCommand:example.b2.features",
            "onCommand:example.b2.share",
            "onCommand:example.b2.draft",
            "onCommand:example.b2.ctxList",
            "onCommand:example.b2.ctxRead",
            "onCommand:example.b2.listSessions"
        ],
        "features": {
            "required": [
                "views.host-drawn.v2",
                "terminal.session-control",
                "terminal.selection-sharing",
                "terminal.input-drafts",
                "context.selected-read"
            ]
        },
        "permissions": {
            "required": [
                "commands",
                "terminal.metadata",
                "terminal.selection.read",
                "terminal.input.propose",
                "context.selected.list",
                "context.selected.read"
            ]
        },
        "contributes": {
            "commands": [
                {"id": "example.b2.features", "title": "Features"},
                {"id": "example.b2.share", "title": "Share"},
                {"id": "example.b2.draft", "title": "Draft"},
                {"id": "example.b2.ctxList", "title": "CtxList"},
                {"id": "example.b2.ctxRead", "title": "CtxRead"},
                {"id": "example.b2.listSessions", "title": "List"}
            ]
        }
    });
    let host = DefaultPluginHostService::new(dir.path().join("plugins"));
    host.restore_permission_modes(
        [
            ("example.b2:commands", "allow"),
            ("example.b2:terminal.metadata", "ask"),
            ("example.b2:terminal.selection.read", "ask"),
            ("example.b2:terminal.input.propose", "ask"),
            ("example.b2:context.selected.list", "allow"),
            ("example.b2:context.selected.read", "ask"),
        ]
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .into(),
    );
    let mut requests = host.plugin_requests();
    let invoke = |name: &str, params: Option<Json>| {
        host.workers
            .start_command(
                "example.b2",
                dir.path().into(),
                manifest.clone(),
                &format!("example.b2.{name}"),
                params,
                json!({"source":"host","context":{"netcatty.surface":"keybinding"}}),
            )
            .unwrap()
    };

    // Verify all 4 new features are negotiated in `api.enabledFeatures`.
    let feats = invoke("features", None).wait().unwrap();
    let feat_list = feats.as_array().unwrap();
    for expected in [
        "views.host-drawn.v2",
        "terminal.selection-sharing",
        "terminal.input-drafts",
        "context.selected-read",
    ] {
        assert!(feat_list.iter().any(|v| v == expected), "missing {expected}");
    }

    // `terminal.selection.read` is once-only (`allow_session_scope == false`).
    let share_call = invoke("share", None);
    let req = tokio::time::timeout(Duration::from_secs(4), requests.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(req.method, "terminals.shareSelection");
    assert_eq!(req.permission, "terminal.selection.read");
    assert!(req.ask);
    assert!(!req.allow_session_scope);
    let handle = "b".repeat(64);
    req.respond(Ok(Some(json!({"text":"err","handle":handle,"expiresAt":9999999}))));
    let shared = share_call.wait().unwrap();
    assert_eq!(shared["text"], "err");

    // `terminal.input.propose` is once-only (`allow_session_scope == false`).
    let draft_call = invoke(
        "draft",
        Some(json!({"handle": handle, "text": "df -h", "title": "Check disk"})),
    );
    let req = tokio::time::timeout(Duration::from_secs(4), requests.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(req.method, "terminals.proposeInput");
    assert_eq!(req.permission, "terminal.input.propose");
    assert!(!req.allow_session_scope);
    assert_eq!(req.args[0]["text"], "df -h");
    req.respond(Ok(Some(json!(true))));
    assert_eq!(draft_call.wait().unwrap(), json!(true));

    // `context.selected.read` carries `selected:<handle>:<version>` resource and is once-only.
    let ctx_handle = uuid::Uuid::new_v4().to_string();
    let ctx_read = invoke(
        "ctxRead",
        Some(json!({"handle": ctx_handle, "version": "v1"})),
    );
    let req = tokio::time::timeout(Duration::from_secs(4), requests.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(req.method, "selectedContext.read");
    assert_eq!(req.permission, "context.selected.read");
    assert_eq!(req.resource, format!("selected:{ctx_handle}:v1"));
    assert!(!req.allow_session_scope);
    req.respond(Ok(Some(json!({
        "handle": ctx_handle,
        "scope": "tab",
        "title": "Vault",
        "version": "v1",
        "expiresAt": 9999999,
        "text": "Active tab: Vault"
    }))));
    assert_eq!(ctx_read.wait().unwrap()["text"], "Active tab: Vault");

    // Session grant satisfies `ask` mode for `terminal.metadata` and clears on revoke.
    let ask_call = invoke("listSessions", None);
    let req = tokio::time::timeout(Duration::from_secs(4), requests.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(req.ask);
    assert!(req.allow_session_scope);
    assert!(host.grant_session_permission(&req));
    req.respond(Ok(Some(json!({"sessions": []}))));
    assert_eq!(ask_call.wait().unwrap(), json!({"sessions": []}));

    // Grant appears in Settings snapshot and second call arrives with `ask == false`.
    let snap = host.permission_snapshot("example.b2", "1.0.0").unwrap();
    assert_eq!(snap.grants.len(), 1);
    assert_eq!(snap.grants[0].permission, "terminal.metadata");
    let second = invoke("listSessions", None);
    let req2 = tokio::time::timeout(Duration::from_secs(4), requests.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(!req2.ask);
    req2.respond(Ok(Some(json!({"sessions": []}))));
    assert_eq!(second.wait().unwrap(), json!({"sessions": []}));

    // Revoking grants restores `ask == true` on next call.
    host.revoke_grants("example.b2").unwrap();
    assert!(
        host.permission_snapshot("example.b2", "1.0.0")
            .unwrap()
            .grants
            .is_empty()
    );
    let third = invoke("listSessions", None);
    let req3 = tokio::time::timeout(Duration::from_secs(4), requests.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(req3.ask);
    req3.deny();
    assert!(third.wait().is_err());
}
