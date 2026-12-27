use super::*;
use netcatty_domain::models::KeywordHighlightRule;
use netcatty_terminal::view::HostHighlightEdit::*;
use serde_json::json;

#[::core::prelude::v1::test]
fn host_highlights_merge_peer_edits_and_reopen() {
    let root = tempfile::tempdir().unwrap();
    let open = || VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    let mut first = open();
    first
        .upsert_host(Host {
            id: "server".into(),
            hostname: "example.invalid".into(),
            label: "Original".into(),
            username: "demo".into(),
            ..Default::default()
        })
        .unwrap();
    let mut peer = open();
    let mut host = first.find_domain_host("server").unwrap().clone();
    host.label = "Renamed".into();
    host.extras.insert("peerSetting".into(), json!("preserved"));
    first.upsert_host(host).unwrap();
    let rule = |id: &str| {
        Add(KeywordHighlightRule {
            id: id.into(),
            label: id.into(),
            patterns: vec![id.into()],
            color: "#111111".into(),
            enabled: true,
            customized: None,
        })
    };
    first.edit_host_highlights("server", rule("alpha")).unwrap();
    peer.edit_host_highlights("server", rule("beta")).unwrap();
    first
        .edit_host_highlights("server", Toggle("beta".into()))
        .unwrap();
    peer.edit_host_highlights("server", Color("alpha".into(), "#ff0000".into()))
        .unwrap();
    let reopened = open();
    let saved = reopened.find_domain_host("server").unwrap();
    assert_eq!(saved.label, "Renamed");
    assert_eq!(saved.extras["peerSetting"], "preserved");
    assert_eq!(saved.extras["keywordHighlightEnabled"], true);
    let rules = &saved.extras["keywordHighlightRules"];
    assert_eq!(rules[0]["color"], "#ff0000");
    assert_eq!(rules[1]["enabled"], false);
    assert_eq!(
        rules,
        &peer.find_domain_host("server").unwrap().extras["keywordHighlightRules"]
    );
    peer.edit_host_highlights("server", ToggleEnabled).unwrap();
    first
        .edit_host_highlights("server", Delete("beta".into()))
        .unwrap();
    peer.edit_host_highlights("server", Toggle("beta".into()))
        .unwrap();
    let reopened = open();
    let saved = reopened.find_domain_host("server").unwrap();
    assert_eq!(saved.extras["keywordHighlightEnabled"], false);
    assert_eq!(saved.extras["keywordHighlightRules"], json!([rules[0]]));
    peer.edit_host_highlights("server", rule("gamma")).unwrap();
    assert_eq!(
        peer.find_domain_host("server").unwrap().extras["keywordHighlightEnabled"],
        true
    );
    first.edit_host_highlights("server", Clear).unwrap();
    peer.edit_host_highlights("server", Color("gamma".into(), "#dddddd".into()))
        .unwrap();
    let reopened = open();
    let saved = reopened.find_domain_host("server").unwrap();
    assert_eq!(saved.extras["keywordHighlightEnabled"], false);
    assert_eq!(saved.extras["keywordHighlightRules"], json!([]));
}
