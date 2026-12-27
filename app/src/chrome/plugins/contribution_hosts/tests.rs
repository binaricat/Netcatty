use super::*;
use std::prelude::v1::test;

#[test]
fn auth_url_safety_host_draft_diff_managed_guard_and_agent_targets() {
    assert!(is_safe_plugin_authentication_url(
        "https://auth.example.com/login"
    ));
    assert!(is_safe_plugin_authentication_url("http://[::1]/cb"));
    assert!(is_safe_plugin_authentication_url("http://127.0.0.2/cb"));
    for rejected in [
        "http://localhost.example.org",
        "http://127.0.0.1.example.org",
        "https://name@auth.example.org",
        "https://",
    ] {
        assert!(!is_safe_plugin_authentication_url(rejected));
    }
    assert!(is_safe_plugin_authentication_url(
        "http://127.0.0.1:8080/cb"
    ));
    assert!(!is_safe_plugin_authentication_url(
        "http://evil.example/login"
    ));
    assert!(!is_safe_plugin_authentication_url("javascript:alert(1)"));
    assert!(!is_safe_plugin_authentication_url("file:///etc/passwd"));

    assert_eq!(clamp_plugin_ai_sidebar_width(100.0), 320.0);
    assert_eq!(clamp_plugin_ai_sidebar_width(900.0), 680.0);
    assert_eq!(clamp_plugin_ai_sidebar_width(f32::NAN), 400.0);

    let before = PluginHostDraftFields {
        label: "Web01".into(),
        hostname: "10.0.0.1".into(),
        username: "root".into(),
        port: 22,
        group: "Prod".into(),
        tags: vec!["web".into()],
    };
    let mut after = before.clone();
    after.port = 2222;
    after.tags = vec!["web".into(), "eu".into()];
    let diff = plugin_host_field_diff(Some(&before), &after);
    assert_eq!(diff.len(), 2);
    assert_eq!(diff[0].field, "port");
    assert_eq!(diff[1].field, "tags");

    assert!(plugin_host_draft_touches_managed_source(
        "SSH Config/Prod",
        &["SSH Config".to_string()]
    ));
    assert!(!plugin_host_draft_touches_managed_source(
        "Manual",
        &["SSH Config".to_string()]
    ));

    let mut connected = HashSet::new();
    connected.insert("s1".to_string());
    connected.insert("s2".to_string());
    assert_eq!(
        validate_plugin_agent_targets(&["s1".into(), "s1".into(), "s2".into()], &connected)
            .unwrap(),
        vec!["s1".to_string(), "s2".to_string()]
    );
    assert!(validate_plugin_agent_targets(&["disconnected".into()], &connected).is_err());
}
