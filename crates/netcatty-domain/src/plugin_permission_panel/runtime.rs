use super::*;

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Access {
    Deny,
    Ask,
    Allow,
}

/// Support both shorthand permissions and resource-scoped declarations.
/// An invalid or duplicate declaration cannot grant authority.
pub fn declared_permissions(spec: &Value) -> BTreeMap<String, Vec<String>> {
    let mut result = BTreeMap::new();
    for section in ["required", "optional"] {
        for declaration in spec[section].as_array().into_iter().flatten() {
            let Some(name) = declaration
                .as_str()
                .or_else(|| declaration["permission"].as_str())
                .filter(|s| {
                    !s.is_empty()
                        && s.len() <= 128
                        && s.bytes()
                            .all(|c| c.is_ascii_alphanumeric() || b".-_".contains(&c))
                })
            else {
                continue;
            };
            let resources = match declaration.get("resources") {
                None => vec!["*".into()],
                Some(values) => values
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .filter(|s| !s.is_empty() && s.len() <= 1024 && !s.contains('\0'))
                    .map(String::from)
                    .collect(),
            };
            result
                .entry(name.to_owned())
                .and_modify(|v: &mut Vec<String>| v.clear())
                .or_insert(resources);
        }
    }
    result
}

impl PluginPermissionPanel {
    pub fn uninstall(&mut self, id: &str, clear_private: bool) {
        if clear_private {
            self.plugins.remove(id);
        } else if let Some(record) = self.plugins.get_mut(id) {
            record.enabled = false;
            record.revision += 1;
            record.grants.clear();
        }
    }


    pub fn sync_declarations(
        &mut self,
        id: &str,
        version: &str,
        enabled: bool,
        spec: &Value,
        modes: &BTreeMap<String, String>,
    ) {
        let declarations = declared_permissions(spec);
        let changed = self.plugins.get(id).is_some_and(|old| {
            old.active_version != version
                || old.enabled != enabled
                || old.policies.len() != declarations.len()
                || old
                    .policies
                    .iter()
                    .any(|p| declarations.get(&p.permission) != Some(&p.resources))
        });
        let previous = self
            .plugins
            .get(id)
            .map(|r| {
                r.policies
                    .iter()
                    .map(|p| (p.permission.clone(), p.mode.clone()))
                    .collect::<BTreeMap<_, _>>()
            })
            .unwrap_or_default();
        self.sync_package(
            id,
            version,
            enabled,
            &declarations.keys().cloned().collect::<Vec<_>>(),
        );
        let record = self.plugins.get_mut(id).unwrap();
        if changed {
            record.revision += 1;
            record.grants.clear();
        }
        for policy in &mut record.policies {
            policy.resources = declarations[&policy.permission].clone();
            // Electron defaults to allow for declared operations. The actual
            // host selection and sensitive action dialogs are separate gates.
            policy.mode = previous
                .get(&policy.permission)
                .or_else(|| modes.get(&format!("{id}:{}", policy.permission)))
                .cloned()
                .unwrap_or_else(|| "allow".into());
        }
    }

    /// Local network access always requires a decision for this exact destination.
    /// A manifest declaration, wildcard grant or general allow mode is insufficient.
    pub fn local_endpoint_access(
        &self,
        id: &str,
        version: &str,
        permission: &str,
        resource: &str,
    ) -> Access {
        match self.access(id, version, permission, resource) {
            Access::Allow if !self.plugins[id].grants.iter().any(|g| {
                g.permission == permission
                    && g.resource == resource
                    && g.scope == "session"
                    && g.activation_version.as_deref() == Some(version)
            }) => Access::Ask,
            access => access,
        }
    }

    pub fn access(&self, id: &str, version: &str, permission: &str, resource: &str) -> Access {
        let Some(record) = self
            .plugins
            .get(id)
            .filter(|r| r.enabled && r.active_version == version)
        else {
            return Access::Deny;
        };
        let Some(policy) = record.policies.iter().find(|p| {
            p.permission == permission && p.resources.iter().any(|r| r == "*" || r == resource)
        }) else {
            return Access::Deny;
        };
        match policy.mode.as_str() {
            "allow" => Access::Allow,
            "ask" => {
                let remembered = record.grants.iter().any(|grant| {
                    grant.permission == permission
                        && (grant.resource == "*" || grant.resource == resource)
                        && grant.activation_version.as_deref() == Some(version)
                        && matches!(grant.scope.as_str(), "session" | "application" | "always")
                });
                if remembered {
                    Access::Allow
                } else {
                    Access::Ask
                }
            }
            _ => Access::Deny,
        }
    }
}

#[test]
fn session_grants_satisfy_ask_mode_until_revoked_or_version_changes() {
    let spec = json!({"required": ["terminal.metadata", "network"]});
    let mut panel = PluginPermissionPanel::new();
    let modes = BTreeMap::from([
        ("p:terminal.metadata".into(), "ask".into()),
        ("p:network".into(), "ask".into()),
    ]);
    panel.sync_declarations("p", "1.0.0", true, &spec, &modes);
    assert_eq!(panel.access("p", "1.0.0", "terminal.metadata", "*"), Access::Ask);
    assert_eq!(
        panel.access("p", "1.0.0", "network", "https://example.com"),
        Access::Ask
    );

    panel.grant(
        "p",
        "network",
        "https://example.com",
        "session",
        Some("runtime:1".into()),
        Some("1.0.0".into()),
    );
    assert_eq!(
        panel.access("p", "1.0.0", "network", "https://example.com"),
        Access::Allow
    );
    assert_eq!(
        panel.access("p", "1.0.0", "network", "https://other.example"),
        Access::Ask
    );

    // Deny always overrides remembered grants.
    let rev = panel.snapshot("p", Some("1.0.0")).unwrap().policy_revision;
    panel.set_mode("p", "network", "deny", &rev).unwrap();
    assert_eq!(
        panel.access("p", "1.0.0", "network", "https://example.com"),
        Access::Deny
    );

    // Restoring ask + revoking clears grants.
    let rev = panel.snapshot("p", Some("1.0.0")).unwrap().policy_revision;
    panel.set_mode("p", "network", "ask", &rev).unwrap();
    assert_eq!(
        panel.access("p", "1.0.0", "network", "https://example.com"),
        Access::Allow
    );
    panel.revoke("p").unwrap();
    assert_eq!(
        panel.access("p", "1.0.0", "network", "https://example.com"),
        Access::Ask
    );

    // Upgrading version clears grants and rejects stale activation versions.
    panel.grant(
        "p",
        "terminal.metadata",
        "*",
        "session",
        Some("runtime:1".into()),
        Some("1.0.0".into()),
    );
    assert_eq!(
        panel.access("p", "1.0.0", "terminal.metadata", "*"),
        Access::Allow
    );
    panel.sync_declarations("p", "2.0.0", true, &spec, &modes);
    assert_eq!(
        panel.access("p", "2.0.0", "terminal.metadata", "*"),
        Access::Ask
    );
}

#[test]
fn declarations_preserve_modes_and_deny_stale_or_undeclared_access() {
    let spec = json!({"required":["views"],"optional":["storage",{"permission":"vault.hostExec","resources":["selected"]},"ambiguous","ambiguous"]});
    let mut panel = PluginPermissionPanel::new();
    let modes = BTreeMap::from([("p:storage".into(), "deny".into())]);
    panel.sync_declarations("p", "1", true, &spec, &modes);
    assert_eq!(panel.access("p", "1", "storage", "*"), Access::Deny);
    assert_eq!(panel.access("p", "1", "vault.hostExec", "*"), Access::Deny);
    assert_eq!(
        panel.access("p", "1", "vault.hostExec", "selected"),
        Access::Allow
    );
    assert_eq!(panel.access("p", "1", "ambiguous", "*"), Access::Deny);
    assert_eq!(panel.access("p", "1", "clipboard.write", "*"), Access::Deny);
    panel.set_mode("p", "storage", "ask", "1").unwrap();
    panel.sync_declarations("p", "2", true, &spec, &modes);
    assert_eq!(panel.access("p", "2", "storage", "*"), Access::Ask);
    assert_eq!(panel.access("p", "1", "views", "*"), Access::Deny);
    panel.sync_declarations("p", "2", false, &spec, &modes);
    assert_eq!(panel.access("p", "2", "views", "*"), Access::Deny);
}

#[test]
fn local_endpoint_needs_an_exact_current_session_grant_even_in_allow_mode() {
    let mut panel = PluginPermissionPanel::new();
    let spec = json!({"required":["network", "network.stream"]});
    for id in ["first", "other"] {
        panel.sync_declarations(id, "1", true, &spec, &BTreeMap::new());
    }
    for (name, resource) in [
        ("network", "http://127.0.0.1:8080"),
        ("network.stream", "tcp://127.0.0.1:8080"),
    ] {
        let access = |panel: &PluginPermissionPanel| {
            panel.local_endpoint_access("first", "1", name, resource)
        };
        assert_eq!(panel.access("first", "1", name, resource), Access::Allow);
        assert_eq!(access(&panel), Access::Ask);
        for (id, target, version) in [
            ("first", "*", "1"),
            ("other", resource, "1"),
            ("first", resource, "0"),
        ] {
            panel.grant(id, name, target, "session", None, Some(version.into()));
            assert_eq!(access(&panel), Access::Ask);
        }
        panel.grant("first", name, resource, "session", None, Some("1".into()));
        assert_eq!(access(&panel), Access::Allow);
        assert_eq!(
            panel.local_endpoint_access("first", "1", name, &format!("{resource}1")),
            Access::Ask
        );
        panel.revoke("first").unwrap();
        assert_eq!(access(&panel), Access::Ask);
    }
}

#[test]
fn network_session_limit_preserves_other_permissions_and_refreshes_repeated_targets() {
    let mut panel = PluginPermissionPanel::new();
    let spec = json!({"required":["network", "network.stream", "storage"]});
    panel.sync_declarations("p", "1", true, &spec, &BTreeMap::new());
    panel.grant("p", "storage", "*", "session", None, Some("1".into()));
    let endpoint = |n: usize| format!("http://127.0.0.1:{}", 8000 + n);
    for n in (0..256).chain([0, 256]) {
        panel.grant("p", "network", &endpoint(n), "session", None, Some("1".into()));
    }
    let grants = panel.snapshot("p", Some("1")).unwrap().grants;
    assert_eq!(grants.len(), 257);
    assert!(grants.iter().any(|g| g.permission == "storage"));
    let access = |n| panel.local_endpoint_access("p", "1", "network", &endpoint(n));
    assert_eq!(access(0), Access::Allow);
    assert_eq!(access(1), Access::Ask);
    assert_eq!(access(256), Access::Allow);
}
