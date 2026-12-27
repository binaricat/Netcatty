use super::*;
use crate::plugin_host::{qjs::CommandPending, DefaultPluginHostService, PluginRequest};
use std::time::Duration;

const ID: &str = "example.snippets";

fn valid(op: &str, input: Json) -> bool {
    validate(op, &mut json!([input]))
}

#[test]
fn shared_contract_bounds_and_control_characters_are_checked() {
    let save = "snippets.save";
    assert!(valid(
        save,
        json!({"label":"x","command":"x".repeat(65536),"tags":["hello","世界"]})
    ));
    assert!(valid(
        save,
        json!({"label":"a","command":"line 1\nline 2\t"})
    ));
    assert!(valid(
        "snippets.list",
        json!({"query":"🔍".repeat(256),"package":"tools","tag":"remote"})
    ));
    for input in [
        json!({"label":"x","command":"x".repeat(65537)}),
        json!({"label":"x","command":"echo\0text"}),
        json!({"label":"x\n","command":"pwd"}),
        json!({"label":"x","command":"pwd","tags":["dup","dup"]}),
        json!({"label":"x","command":"pwd","tags":(0..65).map(|n|n.to_string()).collect::<Vec<_>>()}),
        json!({"label":"x","command":"pwd","hostIds":["private"]}),
        json!({"label":"x","command":"pwd","shortcut":"a".repeat(65)}),
    ] {
        assert!(!valid(save, input));
    }
    for op in ["snippets.get", "snippets.delete"] {
        assert!(valid(op, json!({"id":"a".repeat(128)})));
        for id in ["".to_owned(), "a\u{7f}".to_owned(), "a".repeat(129)] {
            assert!(!valid(op, json!({"id":id})));
        }
    }
    assert!(!valid("snippets.list", json!({"query":"🔍".repeat(257)})));
    assert!(!valid("snippets.list", json!({"id":"unused"})));
    let mut no_args = json!([]);
    assert!(validate("snippets.list", &mut no_args));
    assert_eq!(no_args, json!([{}]));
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
        host.restore_permission_modes(
            ["snippets.read", "snippets.write"]
                .map(|p| (format!("{ID}:{p}"), mode.to_owned()))
                .into(),
        );
        let requests = host.plugin_requests();
        let manifest = serde_json::from_str(include_str!("fixture/netcatty.plugin.json")).unwrap();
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
async fn read_and_write_round_trip_with_ask_and_optional_features() {
    for mode in ["allow", "ask"] {
        let mut h = Harness::new(mode);
        if mode == "allow" {
            h.host.set_tokio_handle(tokio::runtime::Handle::current());
            h.manifest["features"] = json!({"optional":["vault.snippets"]});
        }
        let snippet = json!({"id":"x","label":"示例","command":"pwd"});
        for (name, params, permission, response) in [
            ("list", None, "snippets.read", json!({"snippets":[snippet]})),
            (
                "get",
                Some(json!({"id":"x"})),
                "snippets.read",
                json!({"found":true,"snippet":snippet}),
            ),
            (
                "save",
                Some(snippet.clone()),
                "snippets.write",
                json!({"snippet":snippet}),
            ),
            (
                "delete",
                Some(json!({"id":"x"})),
                "snippets.write",
                json!({"deleted":true}),
            ),
        ] {
            let call = h.invoke(name, params.clone());
            let req = h.receive().await;
            assert_eq!(req.plugin_id, ID);
            assert_eq!(req.method, format!("snippets.{name}"));
            assert_eq!(req.permission, permission);
            assert_eq!(req.ask, mode == "ask");
            assert_eq!(req.args, json!([params.unwrap_or(json!({}))]));
            req.respond(Ok(Some(response.clone())));
            assert_eq!(call.wait().unwrap(), response);
        }
    }
}

#[tokio::test]
async fn unsupported_denied_and_malformed_calls_never_reach_the_shell() {
    for issue in ["deny", "feature", "permission", "malformed"] {
        let mut h = Harness::new(if issue == "deny" { "deny" } else { "ask" });
        let mut args = json!({"id":"snippet"});
        match issue {
            "feature" => h.manifest["features"] = json!({}),
            "permission" => {
                h.manifest["permissions"]["required"] = json!(["commands", "snippets.read"])
            }
            "malformed" => args["scope"] = json!("*"),
            _ => {}
        }
        let call = h.invoke("delete", Some(args));
        let result = tokio::task::spawn_blocking(move || call.wait());
        tokio::select! {
            r=result=>assert!(r.unwrap().is_err()),
            _=h.requests.recv()=>panic!("unexpected prompt or operation for {issue}")
        }
    }
}

#[tokio::test]
async fn late_approval_is_cancelled_and_a_write_grant_never_returns_after_revocation() {
    let mut h = Harness::new("ask");
    let call = h.invoke("delete", Some(json!({"id":"sample"})));
    let req = h.receive().await;
    assert!(req.ask);
    let rev = h
        .host
        .permission_snapshot(ID, "1.0.0")
        .unwrap()
        .policy_revision;
    h.host
        .set_permission_mode(ID, "snippets.write", "deny", &rev)
        .unwrap();
    assert!(req.cancellation.is_cancelled());
    req.respond(Ok(Some(json!({"deleted":true}))));
    assert!(call.wait().is_err());
    let next = h.invoke("delete", Some(json!({"id":"sample"})));
    assert!(next.wait().is_err());
    assert!(h.requests.is_empty());
    let list = h.invoke("list", None);
    h.receive().await.deny();
    assert!(list.wait().is_err());
}

#[tokio::test]
async fn one_hundred_operations_release_their_workers_and_pending_requests() {
    let mut h = Harness::new("allow");
    for n in 0..100 {
        let call = h.invoke("list", None);
        let req = h.receive().await;
        let weak = h.host.workers.workers.lock()[ID].clone();
        let token = req.cancellation.clone();
        if n % 2 == 0 {
            req.respond(Ok(Some(json!({"snippets":[]}))));
            assert_eq!(call.wait().unwrap(), json!({"snippets":[]}));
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

#[tokio::test]
async fn large_list_is_consumed_in_the_worker_and_oversize_is_rejected_without_partial_results() {
    let mut h = Harness::new("allow");
    // Only the count leaves the plugin. Command return values have a separate limit.
    std::fs::write(
        h.dir.path().join("main.js"),
        r#"export default {activate(api) {
            api.commands.registerCommand(api.pluginId+".list", async () => {
                const result = await api.snippets.list();
                return result.snippets.length;
            });
        }}"#,
    )
    .unwrap();
    let entry = json!({"id":"s","label":"x","command":"a".repeat(65536)});
    for (count, allowed) in [(20, true), (128, false), (1, true)] {
        let call = h.invoke("list", None);
        let req = h.receive().await;
        let payload = json!({"snippets":vec![entry.clone();count]});
        assert_eq!(payload.to_string().len() <= SNIPPETS_REPLY_LIMIT, allowed);
        req.respond(Ok(Some(payload)));
        let result = call.wait();
        if allowed {
            assert_eq!(result.unwrap(), json!(count));
        } else {
            assert!(result.is_err());
        }
    }
}

#[tokio::test]
async fn outstanding_list_budget_recovers_on_reply() {
    let mut h = Harness::new("allow");
    let mut held = Vec::new();
    for _ in 0..4 {
        held.push((h.invoke("list", None), h.receive().await));
    }
    assert!(h.invoke("list", None).wait().is_err());
    assert!(h.requests.is_empty());
    let (first, req) = held.pop().unwrap();
    req.respond(Ok(Some(json!({"snippets":[]}))));
    first.wait().unwrap();
    held.push((h.invoke("list", None), h.receive().await));
    for (call, req) in held {
        req.respond(Ok(Some(json!({"snippets":[]}))));
        call.wait().unwrap();
    }
    assert!(h.requests.is_empty());
}
