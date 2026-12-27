//! Reopen the installed package with a fresh worker and the same temporary
//! profile. No manual password entry or new host selection is allowed.
use super::*;
use std::path::Path;

fn read(path: &Path, password: &str) -> Value {
    let raw = std::fs::read_to_string(path).unwrap();
    assert!(
        !raw.contains(password),
        "fixture password persisted in clear text"
    );
    serde_json::from_str(&raw).unwrap()
}

fn saved_token(root: &Path, password: &str) -> String {
    let storage = read(&root.join("storage.json"), password);
    let connections: Vec<Value> = serde_json::from_str(
        storage["netcatty.database.connections.v1"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(connections.len(), 1);
    let entry = &connections[0];
    assert_eq!(entry["hasPassword"], true);
    assert_eq!(entry["sshTunnel"]["enabled"], true);
    entry["sshTunnel"]["hostBindingToken"]
        .as_str()
        .unwrap()
        .to_owned()
}

pub(super) fn run(page: &mut Live<'_>, root: &Path, revoked: bool) {
    let saved = saved_token(root, page.secret);
    let bound = || {
        let bindings = read(&root.join("host-bindings.json"), page.secret);
        use sha2::{Digest, Sha256};
        assert!(!bindings.to_string().contains(&saved));
        let digest = format!("{:x}", Sha256::digest(saved.as_bytes()));
        bindings["entries"].get(&digest).is_some()
    };
    assert_eq!(bound(), !revoked);
    page.text("SSH: Disposable SSH");
    click(page.ui, "plugin-button-Edit");
    page.text("Durable tunnel bound");
    let password = page.secret;
    page.wait("restored password from temporary secret store", |all| {
        all.iter()
            .any(|n| n.props["type"] == "password" && n.props["value"] == password)
    });
    click(page.ui, "plugin-button-Test Connection");
    if revoked {
        page.text("Connection failed");
        assert!(!bound());
    } else {
        page.wait("reconnected with saved tunnel and password", |all| {
            all.iter().any(|n| n.text.ends_with(" ms"))
        });
        click(page.ui, "plugin-button-Revoke Binding");
        page.wait("host and drawer both dropped binding", |all| {
            !all.iter().any(|n| n.text == "Durable tunnel bound") && !bound()
        });
        // Close without saving, deliberately leaving a stale token in the
        // plugin's own settings. Only the host decides whether it is valid.
        click(page.ui, "plugin-button-Close");
        page.wait("drawer dismissed after revocation", |all| {
            !all.iter().any(|n| n.text == "Test Connection")
        });
        assert!(saved_token(root, page.secret) == saved);
    }
}
