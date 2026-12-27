use super::*;
use serde_json::json;

fn script(id: &str, trigger: &str) -> Snippet {
    serde_json::from_value(json!({
        "id":id,"label":id,"command":"fixture", "kind":"script","trigger":trigger,
        "targets":["a","peer"],"extrasFlag":"preserved"
    }))
    .unwrap()
}

fn host(id: &str, ids: &[&str]) -> Host {
    Host {
        id: id.to_owned(),
        connect_script_ids: Some(ids.iter().map(|x| x.to_string()).collect()),
        ..Default::default()
    }
}

#[test]
fn promote_manual_and_output_entries_and_append_only_to_explicit_peer_queues() {
    let mut h = host("a", &["old"]);
    let mut scripts = vec![
        script("old", "manual"),
        script("new", "onOutput"),
        script("all", "onConnect"),
    ];
    scripts[2].targets_all_hosts = Some(true);
    scripts[2].targets = None;
    scripts[1].targets = Some(vec!["peer".into(), "implicit".into()]);
    let mut peers = vec![
        host("peer", &["keep"]),
        Host {
            id: "implicit".into(),
            ..Default::default()
        },
    ];
    let saved = QueueBaseline::capture(&h, &scripts);
    h.connect_script_ids = Some(vec!["new".into(), "old".into(), "new".into()]);
    saved.sync(&mut h, &mut scripts, &mut peers);
    assert_eq!(h.connect_script_ids.unwrap(), ["new", "old"]);
    assert!(scripts
        .iter()
        .all(|s| s.trigger == Some(ScriptTrigger::OnConnect)));
    assert_eq!(
        scripts[1].targets.as_deref().unwrap(),
        ["peer", "implicit", "a"]
    );
    assert_eq!(scripts[1].extras["extrasFlag"], "preserved");
    assert_eq!(
        peers[0].connect_script_ids.as_deref().unwrap(),
        ["keep", "new", "old"]
    );
    assert!(peers[1].connect_script_ids.is_none());
    assert_eq!(scripts[2].targets_all_hosts, Some(true));
}

#[test]
fn concurrent_demotions_target_removal_and_manual_trigger_edits_do_not_relink() {
    let mut h = host("a", &["demoted", "removed", "edited"]);
    let mut scripts = [
        script("demoted", "onConnect"),
        script("removed", "manual"),
        script("edited", "manual"),
    ];
    let saved = QueueBaseline::capture(&h, &scripts);
    scripts[0].trigger = Some(ScriptTrigger::Manual);
    scripts[1].targets = Some(vec!["peer".into()]);
    scripts[2].trigger = Some(ScriptTrigger::OnOutput);
    let before = scripts.clone();
    saved.sync(&mut h, &mut scripts, &mut []);
    assert_eq!(before, scripts);
    assert!(h.connect_script_ids.is_none());
}

#[test]
fn clearing_legacy_queue_unlinks_only_current_host_and_empty_catalog_does_not_wipe_ids() {
    let mut h = Host {
        id: "a".into(),
        login_script_id: Some("old".into()),
        ..Default::default()
    };
    let mut scripts = [script("old", "onConnect")];
    QueueBaseline::capture(&h, &[]).sync(&mut h, &mut [], &mut []);
    assert_eq!(h.login_script_id.as_deref(), Some("old"));
    let saved = QueueBaseline::capture(&h, &scripts);
    h.connect_script_ids = Some(vec![]);
    saved.sync(&mut h, &mut scripts, &mut []);
    assert!(h.login_script_id.is_none() && h.connect_script_ids.is_none());
    assert_eq!(scripts[0].targets.as_deref().unwrap(), ["peer"]);
}

#[test]
fn queued_global_does_not_lose_its_scope_on_save() {
    let mut h = host("a", &["global"]);
    let mut scripts = [script("global", "manual")];
    scripts[0].targets_all_hosts = Some(true);
    scripts[0].targets = None;
    QueueBaseline::capture(&h, &scripts).sync(&mut h, &mut scripts, &mut []);
    assert_eq!(scripts[0].trigger, Some(ScriptTrigger::OnConnect));
    assert_eq!(scripts[0].targets_all_hosts, Some(true));
    assert!(scripts[0].targets.is_none());
}
