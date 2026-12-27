use super::local::*;
use netcatty_domain::storage::{Device, MemorySecretStore, ProfileSecrets};
use std::sync::Arc;

#[::core::prelude::v1::test]
fn claude_config_roundtrip_is_local_encrypted_and_bound_to_one_binary() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    std::fs::write(root.join("fake cli"), "fixture").unwrap();
    let executable = root
        .join("fake cli")
        .canonicalize()
        .unwrap()
        .display()
        .to_string();
    let protected = ProfileSecrets::new(
        Device::new(root.to_owned(), Arc::new(MemorySecretStore::default())),
        "managed-claude",
    );
    let saved = Saved {
        config: "~".into(),
        settings: "~/settings.json".into(),
        env: "ANTHROPIC_AUTH_TOKEN=fixture-secret".into(),
        executable: executable.clone(),
        revision: uuid::Uuid::new_v4(),
    };
    saved.write(&protected).unwrap();
    let read = Saved::read(&protected).unwrap();
    assert_eq!(read.env, saved.env);
    for file in std::fs::read_dir(root.join("credentials")).unwrap() {
        let bytes = std::fs::read(file.unwrap().path()).unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains("fixture-secret"));
    }
    Saved::default().write(&protected).unwrap();
    assert!(!Saved::read(&protected).unwrap().active());
    saved.write(store(root).as_ref()).unwrap();
    let launch = |agent: &str, command: &str| for_launch(Some(root), agent, command);
    assert!(launch("discovered_claude", &executable).is_err());
    let settings = root.join("settings.json");
    std::fs::write(&settings, r#"{"model":"sonnet"}"#).unwrap();
    assert_eq!(
        launch("discovered_claude", &executable).unwrap().1,
        Some(saved.revision)
    );
    assert!(launch("claude", "/changed").is_err());
    assert_eq!(launch("other", &executable).unwrap().1, None);
    std::fs::write(settings, r#"{"hooks":{}}"#).unwrap();
    assert!(launch("claude", &executable).is_err());
}
