//! Projection of Electron domain/groupConfig.ts. Keys here use the stored Serde wire names.
use super::*;
use serde_json::{Map, Value};

type Fields = Map<String, Value>;
const SEALED_SSH: &str = "gpuiSealedGroupPassword";
const SEALED_TELNET: &str = "gpuiSealedGroupTelnetPassword";
const SSH: &[&str] = &[
    "username",
    "password",
    "savePassword",
    "authMethod",
    "identityId",
    "identityFileId",
    "identityFilePaths",
];
const SSH_TRANSPORT: &[&str] = &[
    "agentForwarding",
    "x11Forwarding",
    "legacyAlgorithms",
    "skipEcdsaHostKey",
    "algorithms",
    "hostChain",
    "moshEnabled",
    "moshServerPath",
    "etEnabled",
    "etPort",
    "backspaceBehavior",
];
const COMMON: &[&str] = &[
    "port",
    "protocol",
    "deviceType",
    "startupCommand",
    "startupCommandRunMode",
    "environmentVariables",
    "charset",
    "telnetEnabled",
    "telnetPort",
    "telnetIdentityId",
    "telnetUsername",
    "telnetPassword",
    "theme",
    "themeOverride",
    "fontFamily",
    "fontFamilyOverride",
    "fontSize",
    "fontSizeOverride",
    "fontWeight",
    "fontWeightOverride",
];
const APPEARANCE: [(&str, &str); 4] = [
    ("theme", "themeOverride"),
    ("fontFamily", "fontFamilyOverride"),
    ("fontSize", "fontSizeOverride"),
    ("fontWeight", "fontWeightOverride"),
];

fn filled(map: &Fields, key: &str) -> bool {
    map.get(key)
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty())
}
fn has_host_password(fields: &Fields) -> bool {
    fields.contains_key("password") || fields.get("gpuiHostPassword") == Some(&Value::Bool(true))
}
fn clear(map: &mut Fields, keys: &[&str]) {
    for key in keys {
        map.remove(*key);
    }
}
fn merge_desktop(mut base: Fields, part: &Fields) -> Fields {
    if part.get("useHostCredentials") == Some(&Value::Bool(true)) {
        clear(&mut base, &["identityId", "username"]);
    } else if let Some(id) = part.get("identityId") {
        base.remove("username");
        if id != "" {
            base.remove("useHostCredentials");
        }
    } else if part.contains_key("username") {
        base.remove("identityId");
        if !part.contains_key("useHostCredentials") {
            base.remove("useHostCredentials");
        }
    }
    base.extend(part.clone());
    base
}
pub(super) fn merge_layers(ancestors: &[&GroupConfig]) -> Fields {
    let mut defaults = Fields::new();
    for group in ancestors {
        let mut serialized = serde_json::to_value(group).expect("GroupConfig is serializable");
        let fields = serialized
            .as_object_mut()
            .expect("GroupConfig is an object");
        fields.remove("path");
        fields.remove("notes");
        fields.remove("singleChannelSsh"); // Session state is never inherited.
        // A layer replaces the entire route, including when its profile ID is
        // explicitly empty. A false direct flag by itself leaves the parent intact.
        if group.direct_proxy == Some(true) {
            clear(fields, &["proxyProfileId", "proxyConfig"]);
            clear(&mut defaults, &["proxyProfileId", "proxyConfig"]);
        } else {
            fields.remove("directProxy");
            if group.proxy_profile_id.is_some() || group.proxy_config.is_some() {
                clear(&mut defaults, &["proxyProfileId", "proxyConfig", "directProxy"]);
                if group.proxy_profile_id.as_deref().is_some_and(|id| !id.is_empty()) {
                    fields.remove("proxyConfig");
                }
            }
        }
        // Resolve a sole password for this connection without changing the group.
        if group.auth_method.is_none()
            && (group.password.as_deref().is_some_and(|p| !p.is_empty())
                || fields.get(SEALED_SSH).is_some_and(Value::is_string))
            && !filled(fields, "identityId")
            && !filled(fields, "identityFileId")
            && group.identity_file_paths.as_ref().is_none_or(Vec::is_empty)
        {
            fields.insert("authMethod".into(), Value::String("password".into()));
        }
        // Editor and deep-link previews see sealed groups before connection-time
        // decryption. Treat both representations as the same credential slot.
        for (identity, bundle, password, sealed) in [
            ("identityId", SSH, "password", SEALED_SSH),
            (
                "telnetIdentityId",
                &["telnetUsername", "telnetPassword", "telnetIdentityId"][..],
                "telnetPassword",
                SEALED_TELNET,
            ),
        ] {
            let sealed_password = fields.get(sealed).is_some_and(Value::is_string);
            if fields.contains_key(identity) {
                clear(&mut defaults, bundle);
                defaults.remove(sealed);
            } else if sealed_password || bundle.iter().any(|k| fields.contains_key(*k)) {
                if filled(&defaults, identity) {
                    clear(&mut defaults, bundle);
                    defaults.remove(sealed);
                }
                defaults.remove(identity);
            }
            if sealed_password {
                defaults.remove(password);
                fields.remove(password);
            } else if fields.contains_key(password) {
                defaults.remove(sealed);
            }
        }
        for (field, flag) in APPEARANCE {
            if fields.get(flag) == Some(&Value::Bool(false)) {
                fields.remove(field);
                fields.remove(flag);
                defaults.remove(flag);
            }
        }
        for key in ["rdpConfig", "vncConfig"] {
            if let Some(Value::Object(part)) = fields.remove(key) {
                let parent = defaults
                    .remove(key)
                    .and_then(|v| v.as_object().cloned())
                    .unwrap_or_default();
                defaults.insert(key.into(), Value::Object(merge_desktop(parent, &part)));
            }
        }
        defaults.append(fields);
    }
    defaults
}
fn apply_desktop(fields: &mut Fields, defaults: &Fields, key: &str, standalone: bool) {
    let Some(group) = defaults.get(key).and_then(Value::as_object) else {
        return;
    };
    let mut current = fields
        .get(key)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if !standalone && current.get("enabled") != Some(&Value::Bool(true)) {
        return;
    }
    let explicit = current.contains_key("identityId")
        || filled(&current, "username")
        || (standalone && (fields.contains_key("identityId") || filled(fields, "username")));
    let own_login =
        explicit || (!standalone && current.get("useHostCredentials") == Some(&Value::Bool(true)));
    for (k, v) in group {
        if current.contains_key(k) || matches!(k.as_str(), "enabled" | "defaultConnect") {
            continue;
        }
        if standalone
            && matches!(
                k.as_str(),
                "tunnelViaHostSsh" | "tunnelTargetHost" | "useHostCredentials"
            )
        {
            continue;
        }
        if k == "port" && standalone {
            if fields.contains_key("port") {
                continue;
            }
            fields.insert("port".into(), v.clone());
        }
        if matches!(k.as_str(), "identityId" | "username") && (v == "" || own_login) {
            continue;
        }
        if k == "identityId"
            && standalone
            && (has_host_password(fields)
                || fields.get("savePassword") == Some(&Value::Bool(false)))
        {
            continue;
        }
        if k == "useHostCredentials" && explicit {
            continue;
        }
        current.insert(k.clone(), v.clone());
    }
    if !current.is_empty() {
        fields.insert(key.into(), Value::Object(current));
    }
}
// Keep group proxy credentials in the route selection, separate from host login data.
pub(super) fn proxy_override(host: &Host, defaults: &Fields) -> FieldOverride<ProxySelection> {
    match host.proxy_override_state() {
        FieldOverride::Inherit => {}
        explicit => return explicit,
    }
    if defaults.get("directProxy") == Some(&Value::Bool(true)) && host.direct_proxy.is_none() {
        return FieldOverride::Direct;
    }
    if let Some(id) = defaults.get("proxyProfileId").and_then(Value::as_str).filter(|id| !id.is_empty()) {
        return FieldOverride::Override(ProxySelection::Profile(id.to_owned()));
    }
    // An explicit empty host profile may inherit a named profile but never
    // the group's inline credentials (domain/groupConfig.ts applyGroupDefaults).
    if host.proxy_profile_id.is_none() {
        if let Some(config) = defaults.get("proxyConfig") {
            let proxy = serde_json::from_value(config.clone()).expect("serialized group proxy");
            return FieldOverride::Override(ProxySelection::Inline(proxy));
        }
    }
    FieldOverride::Inherit
}

pub(super) fn apply(host: &Host, defaults: &Fields) -> Host {
    if defaults.is_empty() {
        return host.clone();
    }
    let mut value = serde_json::to_value(host).expect("Host is serializable");
    let fields = value.as_object_mut().expect("Host is an object");
    let protocol = fields
        .get("protocol")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let local = protocol == "local";
    let serial = protocol == "serial";
    let desktop = matches!(protocol.as_str(), "rdp" | "vnc");
    let username = host.username.trim();
    let explicit = (!username.is_empty() && username != "root")
        || has_host_password(fields)
        || host.save_password == Some(false)
        || (host.auth_policy_version == Some(1) && host.auth_method.is_some())
        || host
            .identity_file_id
            .as_ref()
            .is_some_and(|s| !s.is_empty())
        || host
            .identity_file_paths
            .as_ref()
            .is_some_and(|s| !s.is_empty());
    let skip_ssh = filled(fields, "identityId")
        || (filled(defaults, "identityId")
            && (host.identity_id.as_deref() == Some("") || explicit));
    let manual_telnet = !filled(fields, "telnetIdentityId")
        && (host.telnet_username.is_some()
            || host.telnet_password.is_some()
            || fields.get("gpuiTelnetPassword")==Some(&Value::Bool(true))
            || (protocol == "telnet"
                && ((!username.is_empty() && username != "root")
                    || has_host_password(fields)
                    || host.save_password == Some(false))));
    let effective_protocol = fields
        .get("protocol")
        .or_else(|| defaults.get("protocol"))
        .and_then(Value::as_str);
    let x11_enabled = effective_protocol.is_none_or(|p| p == "ssh")
        && ["moshEnabled", "etEnabled"]
            .iter()
            .all(|k| fields.get(*k).or_else(|| defaults.get(*k)) != Some(&Value::Bool(true)));
    for &key in SSH.iter().chain(SSH_TRANSPORT).chain(COMMON) {
        if desktop && key != "hostChain" {
            continue;
        }
        if SSH.contains(&key) && (skip_ssh || serial || local) {
            continue;
        }
        if local && (SSH_TRANSPORT.contains(&key) || matches!(key, "startupCommand" | "deviceType"))
        {
            continue;
        }
        if key == "x11Forwarding" && !x11_enabled {
            continue;
        }
        // An empty editor string can inherit the group's password. A
        // separate local password reference still counts as a filled field.
        if key == "password"
            && (fields.get("gpuiHostPassword") == Some(&Value::Bool(true))
                || fields.get("savePassword") == Some(&Value::Bool(false)))
        {
            continue;
        }
        if key=="telnetPassword" && fields.get("gpuiTelnetPassword")==Some(&Value::Bool(true)){continue;}
        if key == "telnetIdentityId" && manual_telnet {
            continue;
        }
        let editable = fields.get(key).is_none_or(|v| {
            v.is_null()
                || (v == ""
                    && !matches!(
                        key,
                        "identityId" | "telnetIdentityId" | "telnetUsername" | "telnetPassword"
                    ))
        });
        if let Some(v) = defaults.get(key).filter(|_| editable) {
            fields.insert(key.into(), v.clone());
        }
    }
    if !local && !serial && !protocol.starts_with("plugin:") {
        apply_desktop(fields, defaults, "rdpConfig", protocol == "rdp");
        apply_desktop(fields, defaults, "vncConfig", protocol == "vnc");
    }
    serde_json::from_value(value).expect("merged host fields retain their declared types")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn effective(h: Value, groups: &[Value]) -> Host {
        let mut base = serde_json::to_value(Host::default()).unwrap();
        base.as_object_mut()
            .unwrap()
            .extend(h.as_object().unwrap().clone());
        let host = serde_json::from_value(base).unwrap();
        let groups = groups
            .iter()
            .map(|v| serde_json::from_value(v.clone()).unwrap())
            .collect::<Vec<_>>();
        resolve_effective_host(&host, &groups, None).host
    }
    #[test]
    fn sealed_group_telnet_password_detaches_parent_identity_before_deep_link_matching() {
        use crate::deep_link::{parse_telnet_deep_link, telnet::unique_match};
        let identity = serde_json::from_value(json!({
            "id":"p","label":"Parent","username":"parent","authMethod":"password","created":1
        })).unwrap();
        let identities = [identity];
        let parent = json!({"path":"A","telnetIdentityId":"p","identityId":"ssh"});
        for child in [
            json!({"path":"A/B","gpuiSealedGroupTelnetPassword":"sealed-fixture"}),
            json!({"path":"A/B","telnetPassword":"synthetic"}),
        ] {
            let sealed = child.get(SEALED_TELNET).is_some();
            let host = effective(
                json!({"hostname":"box","group":"A/B","protocol":"telnet","username":"root"}),
                &[parent.clone(), child],
            );
            assert_eq!(host.identity_id.as_deref(), Some("ssh"));
            assert!(host.telnet_identity_id.is_none());
            assert!(!host.extras.contains_key(SEALED_TELNET));
            assert_eq!(host.telnet_password.is_none(), sealed);
            let root = parse_telnet_deep_link("telnet://root@box").unwrap();
            let stale = parse_telnet_deep_link("telnet://parent@box").unwrap();
            assert!(unique_match([host.clone()], &identities, &root).is_some());
            assert!(unique_match([host], &identities, &stale).is_none());
        }
    }

    #[test]
    fn sealed_group_passwords_are_replaced_per_protocol_without_stale_fallback() {
        let groups: Vec<GroupConfig> = serde_json::from_value(json!([
            {"path":"A","password":"older-ssh","telnetPassword":"older-telnet"},
            {"path":"A/B","gpuiSealedGroupPassword":"ssh-fixture","gpuiSealedGroupTelnetPassword":"telnet-fixture"},
            {"path":"A/B/C","identityId":"replacement"},
            {"path":"A/B/C/D","telnetIdentityId":""},
            {"path":"A/B/E","password":"new-ssh","telnetPassword":"new-telnet"}
        ])).unwrap();
        let sealed = inherited_group_config("A/B", &groups);
        assert!(sealed.password.is_none() && sealed.telnet_password.is_none());
        assert!(sealed.extras.contains_key(SEALED_SSH));
        assert!(sealed.extras.contains_key(SEALED_TELNET));
        let ssh = inherited_group_config("A/B/C", &groups);
        assert!(!ssh.extras.contains_key(SEALED_SSH));
        assert!(ssh.extras.contains_key(SEALED_TELNET));
        let detached = inherited_group_config("A/B/C/D", &groups);
        assert_eq!(detached.telnet_identity_id.as_deref(), Some(""));
        assert!(!detached.extras.contains_key(SEALED_TELNET));
        let replaced = inherited_group_config("A/B/E", &groups);
        assert_eq!(replaced.password.as_deref(), Some("new-ssh"));
        assert_eq!(replaced.telnet_password.as_deref(), Some("new-telnet"));
        assert!(!replaced.extras.contains_key(SEALED_SSH));
        assert!(!replaced.extras.contains_key(SEALED_TELNET));
    }

    #[test]
    fn empty_ssh_draft_password_inherits_manual_but_not_identity_or_opted_out_password() {
        let manual = json!({"path":"Team","password":"group-only"});
        let host = json!({"group":"Team","password":""});
        let resolved = effective(host.clone(), std::slice::from_ref(&manual));
        assert!(resolved.password.as_deref() == Some("group-only"));
        let identity = json!({"path":"Team","identityId":"inherited-user"});
        assert!(effective(host, &[identity]).identity_id.is_none());
        for extra in ["savePassword", "gpuiHostPassword"] {
            let mut protected = json!({"group":"Team","password":""});
            protected[extra] = json!(extra == "gpuiHostPassword");
            let result = effective(protected, std::slice::from_ref(&manual));
            assert!(result.password.as_deref() == Some(""));
        }
    }

    #[test]
    fn nested_credentials_and_protocol_exclusions_match_reference() {
        let parent = json!({"path":"Outer","username":"operator","password":"remote","identityFilePaths":["p"],"startupCommand":"remote command","deviceType":"network","charset":"GBK","fontSize":17,"fontWeight":600,"x11Forwarding":true,"loginScriptId":"remote-only","vncConfig":{"quality":4,"port":5901,"identityId":"id1","viewOnly":true}});
        let child = json!({"path":"Outer/Inner","identityId":"bundle","theme":"ocean","vncConfig":{"username":"desktop","quality":7}});
        let layers = [parent, child];
        let ssh = effective(
            json!({"group":"Outer/Inner","protocol":"ssh","username":""}),
            &layers,
        );
        assert_eq!(ssh.identity_id.as_deref(), Some("bundle"));
        assert!(ssh.password.is_none());
        assert!(ssh.identity_file_paths.is_none());
        assert_eq!(ssh.font_weight, Some(600));
        assert_eq!(ssh.device_type.as_deref(), Some("network"));
        assert_eq!(ssh.charset.as_deref(), Some("GBK"));
        assert_eq!(ssh.x11_forwarding, Some(true));
        assert!(ssh.login_script_id.is_none());
        let secured = effective(
            json!({"group":"Outer/Inner","username":"","gpuiHostPassword":true,"protocol":"ssh"}),
            &layers,
        );
        assert!(secured.identity_id.is_none());
        assert!(secured.password.is_none());
        let named = effective(
            json!({"group":"Outer/Inner","protocol":"ssh","username":"own"}),
            &layers,
        );
        assert!(named.identity_id.is_none());
        let local = effective(json!({"group":"Outer","protocol":"local"}), &layers);
        assert!(local.password.is_none());
        assert!(local.startup_command.is_none());
        assert!(local.device_type.is_none());
        assert!(local.x11_forwarding.is_none());
        assert_eq!(local.font_size, Some(17.0));
        let serial = effective(json!({"group":"Outer","protocol":"serial"}), &layers);
        assert!(serial.password.is_none());
        assert!(serial.identity_file_paths.is_none());
        let roaming = effective(
            json!({"group":"Outer","protocol":"ssh","moshEnabled":true}),
            &layers,
        );
        assert!(roaming.x11_forwarding.is_none());
        let vnc = effective(
            json!({"group":"Outer/Inner","protocol":"vnc","username":""}),
            &layers,
        );
        let c = vnc.vnc_config.unwrap();
        assert_eq!(vnc.port, Some(5901));
        assert_eq!(c.username.as_deref(), Some("desktop"));
        assert!(c.identity_id.is_none());
        assert_eq!(c.quality, Some(7));
        assert_eq!(c.view_only, Some(true));
        assert!(vnc.device_type.is_none());
        assert!(vnc.font_size.is_none());
    }
}
