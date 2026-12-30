//! Saved host login precedence shared by the editor and all ordinary SSH connections.
use crate::models::{Host, HostAuthMethod as Method, Identity, IdentityAuthMethod, SshKey};

fn has_id(id: Option<&str>) -> bool {
    id.is_some_and(|value| !value.is_empty())
}
fn has_paths(host: &Host) -> bool {
    host.identity_file_paths
        .as_ref()
        .is_some_and(|paths| !paths.is_empty())
}

pub fn has_direct_password(host: &Host) -> bool {
    has_id(host.password.as_deref())
        || host
            .extras
            .get("gpuiHostPassword")
            .and_then(|v| v.as_bool())
            == Some(true)
}

/// Interpret the placeholder password mode written by early Electron releases.
/// Apply this to the stored record before resolving group defaults.
pub fn migrate_saved_method(host: &mut Host) {
    if host.auth_policy_version == Some(1) {
        return;
    }
    let has_key = has_id(host.identity_file_id.as_deref());
    let has_password = has_direct_password(host);
    if host.auth_method == Some(Method::Password)
        && (host.use_ssh_agent == Some(true)
            || has_key
            || has_paths(host)
            || (host.save_password != Some(false) && !has_password))
    {
        host.auth_method = None;
    } else if host.auth_method.is_none() && host.use_ssh_agent != Some(true) {
        if has_paths(host) {
            host.auth_method = Some(Method::Key);
        } else if !has_key && has_password {
            host.auth_method = Some(Method::Password);
        }
    }
    host.auth_policy_version = Some(1);
}

/// The host editor displays the saved choice without turning an inherited choice into an override.
pub fn visible_method(host: &Host) -> Method {
    host.auth_method.unwrap_or_else(|| {
        if host.use_ssh_agent == Some(true) {
            Method::Auto
        } else if has_id(host.identity_file_id.as_deref()) || has_paths(host) {
            Method::Key
        } else if has_direct_password(host) && host.auth_policy_version != Some(1) {
            Method::Password
        } else {
            Method::Auto
        }
    })
}

pub fn is_agent_none(value: Option<&str>) -> bool {
    value.is_some_and(|s| {
        s.trim()
            .trim_matches(['"', '\''])
            .trim()
            .eq_ignore_ascii_case("none")
    })
}

fn enabling_directives(host: &Host) -> bool {
    host.identity_agent
        .as_deref()
        .is_some_and(|s| !s.is_empty())
        || host
            .effective_add_keys_to_agent()
            .is_some_and(|s| !s.trim().is_empty() && !s.trim().eq_ignore_ascii_case("no"))
        || host.effective_use_keychain() == Some(true)
}

pub fn set_agent_enabled(host: &mut Host, method: Method, enabled: bool) {
    if enabled && is_agent_none(host.identity_agent.as_deref()) {
        host.identity_agent = None;
    }
    host.use_ssh_agent = if enabled && method == Method::Auto && !enabling_directives(host) {
        None
    } else {
        Some(enabled)
    };
}

pub fn select_method(host: &mut Host, previous: Method, method: Method) {
    host.auth_method = Some(method);
    host.auth_policy_version = Some(1);
    if previous == method {
        return;
    }
    host.identity_id = Some(String::new());
    host.identity_file_id = None;
    host.identity_file_paths = None;
    if method == Method::Auto {
        if is_agent_none(host.identity_agent.as_deref()) {
            host.identity_agent = None;
        }
        host.identities_only = None;
        host.use_ssh_agent = enabling_directives(host).then_some(true);
    } else {
        host.use_ssh_agent = Some(false);
    }
}

pub struct HostLogin<'a> {
    pub method: Method,
    pub username: &'a str,
    pub key: Option<&'a SshKey>,
    pub key_id: Option<&'a str>,
    pub identity: Option<&'a Identity>,
}

pub fn resolve<'a>(
    host: &'a Host,
    keys: &'a [SshKey],
    identities: &'a [Identity],
    password_present: bool,
) -> HostLogin<'a> {
    let identity = host
        .identity_id
        .as_deref()
        .filter(|id| !id.is_empty())
        .and_then(|id| identities.iter().find(|i| i.id == id));
    let username = identity
        .map(|i| i.username.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| host.username.trim());
    let selected = identity
        .map(|i| match i.auth_method {
            IdentityAuthMethod::Password => Method::Password,
            IdentityAuthMethod::Key => Method::Key,
            IdentityAuthMethod::Certificate => Method::Certificate,
        })
        .or(host.auth_method)
        .or_else(|| {
            if host.use_ssh_agent == Some(true) {
                Some(Method::Auto)
            } else if has_paths(host) {
                Some(Method::Key)
            } else if host.auth_policy_version == Some(1)
                && !has_id(host.identity_file_id.as_deref())
            {
                Some(Method::Auto)
            } else {
                None
            }
        });
    let key_id = if selected == Some(Method::Password) {
        None
    } else {
        identity
            .and_then(|i| i.key_id.as_deref())
            .filter(|id| !id.is_empty())
            .or(host.identity_file_id.as_deref().filter(|id| !id.is_empty()))
    };
    let key = key_id.and_then(|id| keys.iter().find(|k| k.id == id));
    let method = selected.unwrap_or_else(|| {
        if key_id.is_some() {
            if key.is_some_and(|k| has_id(k.certificate.as_deref())) {
                Method::Certificate
            } else {
                Method::Key
            }
        } else if password_present {
            Method::Password
        } else {
            Method::Auto
        }
    });
    HostLogin {
        method,
        username,
        key,
        key_id,
        identity,
    }
}

/// Saving the old configuration must not change its effective login when the password is discarded.
pub fn method_for_persistence(
    host: &Host,
    keys: &[SshKey],
    identities: &[Identity],
    groups: &[crate::models::GroupConfig],
) -> Option<Method> {
    if host.auth_method.is_some() || host.save_password != Some(false) {
        return host.auth_method;
    }
    let method = |candidate: &Host| {
        let effective = crate::host_tree::resolve_effective_host(candidate, groups, None).host;
        resolve(
            &effective,
            keys,
            identities,
            has_direct_password(&effective),
        )
        .method
    };
    let before = method(host);
    let mut discarded = host.clone();
    discarded.password = None;
    discarded.extras.remove("gpuiHostPassword");
    (before != method(&discarded)).then_some(before)
}

pub fn has_required_credential(host: &Host, keys: &[SshKey], identities: &[Identity]) -> bool {
    if host.protocol.as_ref().is_some_and(|p| p.as_str() != "ssh") {
        return true;
    }
    let login = resolve(host, keys, identities, has_direct_password(host));
    if has_id(host.identity_id.as_deref()) && login.identity.is_none() {
        return false;
    }
    match login.method {
        Method::Key => {
            login.key.is_some()
                || host
                    .identity_file_paths
                    .iter()
                    .flatten()
                    .any(|p| !p.trim().is_empty())
        }
        Method::Certificate => login.key.is_some_and(|k| {
            k.certificate
                .as_deref()
                .is_some_and(|c| !c.trim().is_empty())
        }),
        Method::Auto | Method::Password => true,
    }
}

pub fn is_hardware_key(key: &SshKey) -> bool {
    use crate::models::KeyType;
    use base64::{engine::general_purpose::STANDARD, Engine};
    if matches!(key.key_type, KeyType::Ed25519Sk | KeyType::EcdsaSk) {
        return true;
    }
    let hardware = |name: &str| {
        matches!(
            name,
            "sk-ssh-ed25519@openssh.com"
                | "sk-ecdsa-sha2-nistp256@openssh.com"
                | "sk-ssh-ed25519-cert-v01@openssh.com"
                | "sk-ecdsa-sha2-nistp256-cert-v01@openssh.com"
                | "sk-ssh-ed25519-cert-v00@openssh.com"
                | "sk-ecdsa-sha2-nistp256-cert-v00@openssh.com"
        )
    };
    if key
        .public_key
        .as_deref()
        .and_then(|s| {
            s.lines()
                .map(str::trim)
                .find(|s| !s.is_empty() && !s.starts_with('#'))
        })
        .and_then(|s| s.split_whitespace().next())
        .is_some_and(hardware)
    {
        return true;
    }
    let markers = [
        "sk-ssh-ed25519@openssh.com",
        "sk-ecdsa-sha2-nistp256@openssh.com",
    ];
    let body = key
        .private_key
        .split_once("-----BEGIN OPENSSH PRIVATE KEY-----")
        .and_then(|(_, body)| body.split_once("-----END OPENSSH PRIVATE KEY-----"))
        .map(|(b, _)| b);
    let decoded = body.and_then(|s| {
        STANDARD
            .decode(s.split_whitespace().collect::<String>())
            .ok()
    });
    let bytes = decoded
        .as_deref()
        .unwrap_or_else(|| key.private_key.as_bytes());
    markers
        .iter()
        .any(|s| bytes.windows(s.len()).any(|part| part == s.as_bytes()))
}

pub struct AgentSelection {
    pub identity_agent: Option<String>,
    pub enabled: bool,
    pub restricted: bool,
    pub public_keys: Vec<String>,
}

pub fn agent_selection(host: &Host, login: &HostLogin<'_>) -> AgentSelection {
    use crate::models::KeySource;
    let key = login.key;
    let hardware = key.is_some_and(is_hardware_key);
    let public = key
        .and_then(|k| k.public_key.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let certificate = key
        .and_then(|k| k.certificate.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let reference = key
        .filter(|k| k.source == KeySource::Reference)
        .and_then(|k| k.file_path.as_deref())
        .is_some_and(|s| !s.trim().is_empty());
    let file = host
        .identity_file_paths
        .iter()
        .flatten()
        .any(|s| !s.trim().is_empty());
    let selector = reference || file || public.is_some();
    let disabled = is_agent_none(host.identity_agent.as_deref());
    let (enabled, restricted) = match login.method {
        Method::Password => (false, false),
        _ if hardware => (
            selector || key.is_some_and(|k| !k.private_key.trim().is_empty()),
            public.is_some() || reference,
        ),
        Method::Certificate => (false, false),
        _ if certificate.is_some() || disabled => (false, false),
        Method::Key => (host.use_ssh_agent == Some(true) && selector, true),
        Method::Auto => (
            host.use_ssh_agent != Some(false),
            host.identities_only == Some(true),
        ),
    };
    let mut public_keys: Vec<_> = public.into_iter().map(str::to_owned).collect();
    if let Some(c) = certificate.filter(|c| Some(*c) != public) {
        public_keys.push(c.to_owned());
    }
    // An automatic login can have an explicit socket but no saved toggle.
    // Forwarding is independent of login and ignores IdentityAgent none.
    let identity_agent = host.identity_agent.clone().filter(|value| {
        !value.trim().is_empty()
            && (enabled || (host.agent_forwarding == Some(true) && !disabled))
    });
    AgentSelection {
        identity_agent,
        enabled,
        restricted: enabled && restricted,
        public_keys,
    }
}

#[cfg(test)]
mod tests;
