//! Credential transitions for a prospective Catty host update.
//! Apply identity choice before resolving inheritance and the remaining edits.
use super::*;

fn policy(h: &mut Host, method: HostAuthMethod) {
    h.auth_method = Some(method);
    h.auth_policy_version = Some(1);
}

fn identity_policy(h: &mut Host, method: IdentityAuthMethod) {
    policy(
        h,
        match method {
            IdentityAuthMethod::Password => HostAuthMethod::Password,
            IdentityAuthMethod::Key => HostAuthMethod::Key,
            IdentityAuthMethod::Certificate => HostAuthMethod::Certificate,
        },
    );
}

fn password(h: &mut Host, next: Option<String>) {
    // The runtime seals a new value on commit. Never keep a stale sealed
    // credential, including when the user explicitly removes the password.
    h.extras.remove("gpuiHostPassword");
    h.password = next;
}

pub(super) fn select_identity(p: &SyncPayload, h: &mut Host, args: &Value) -> Result<(), String> {
    let Some(v) = args.get("identityId") else {
        return Ok(());
    };
    let id = v.as_str().ok_or("identityId must be a string.")?.trim();
    if !id.is_empty() {
        let identity = p
            .identities
            .iter()
            .find(|i| i.id == id)
            .ok_or_else(|| format!("Identity \"{id}\" was not found."))?;
        h.username.clone_from(&identity.username);
        identity_policy(h, identity.auth_method);
        password(h, None);
        h.identity_file_id = None;
        h.identity_file_paths = None;
        h.use_ssh_agent = Some(false);
    } else if h.identity_id.as_deref().is_some_and(|id| !id.is_empty()) {
        policy(h, HostAuthMethod::Auto);
        h.identity_file_id = None;
        h.identity_file_paths = None;
        h.use_ssh_agent = None;
    }
    // An empty string explicitly suppresses a group identity.
    h.identity_id = Some(id.to_owned());
    Ok(())
}

pub(super) fn patch_auth(
    p: &SyncPayload,
    h: &mut Host,
    args: &Value,
) -> Result<Option<String>, String> {
    let username = args.get("username");
    let path = args.get("keyPath").or_else(|| args.get("keypath"));
    let save = args.get("savePassword");
    if username.is_none() && path.is_none() && save.is_none() && args.get("password").is_none() {
        return Ok(None);
    }
    let mut copy_password = None;
    let mut prior_identity = None;
    if let Some(value) = save {
        let enabled = flag(value).ok_or("savePassword must be true or false.")?;
        prior_identity = resolve_effective_host(h, &p.group_configs, None)
            .host
            .identity_id;
        h.save_password = Some(enabled);
        if !enabled {
            password(h, None);
        }
    }
    let current = resolve_effective_host(h, &p.group_configs, None).host;
    let selected_id = current
        .identity_id
        .as_deref()
        .or(prior_identity.as_deref())
        .filter(|id| !id.is_empty());
    let selected = selected_id.and_then(|id| p.identities.iter().find(|i| i.id == id));

    if let Some(value) = username {
        let raw = value.as_str().ok_or("username must be a string.")?;
        safe(raw, "username")?;
        h.username = raw.trim().to_owned();
        if selected_id.is_some() {
            h.identity_id = Some(String::new());
        }
        if let Some(identity) = selected {
            if identity.auth_method == IdentityAuthMethod::Password {
                if current.save_password != Some(false) {
                    password(h, identity.password.clone());
                    if args.get("password").is_none() {
                        copy_password = Some(identity.id.clone());
                    }
                }
                policy(h, HostAuthMethod::Password);
            } else if let Some(key) = identity.key_id.as_ref().filter(|key| !key.is_empty()) {
                h.identity_file_id = Some(key.clone());
                identity_policy(h, identity.auth_method);
                h.use_ssh_agent = Some(false);
            }
        }
    } else if save.is_some() && h.save_password == Some(false) {
        if let Some(identity) = selected {
            if identity.auth_method == IdentityAuthMethod::Password {
                h.identity_id = Some(String::new());
                h.username.clone_from(&identity.username);
            } else {
                h.identity_id = Some(identity.id.clone());
            }
            identity_policy(h, identity.auth_method);
        }
    }

    if let Some(value) = args.get("password") {
        let raw = value.as_str().ok_or("password must be a string.")?;
        if !raw.is_empty() && current.save_password == Some(false) {
            return Err("This host is configured not to save passwords. Enable password saving before updating it.".into());
        }
        password(h, (!raw.is_empty()).then(|| raw.to_owned()));
        if raw.is_empty() {
            h.save_password = Some(false);
        }
        if !raw.is_empty()
            && path
                .and_then(Value::as_str)
                .is_some_and(|s| s.trim().is_empty())
        {
            if let Some(identity) = selected.filter(|_| username.is_none()) {
                h.username.clone_from(&identity.username);
            }
            policy(h, HostAuthMethod::Password);
            h.identity_id = Some(String::new());
            h.identity_file_id = None;
            h.identity_file_paths = None;
            h.use_ssh_agent = Some(false);
        } else if let Some(identity) = selected {
            if identity.auth_method == IdentityAuthMethod::Password {
                h.identity_id = Some(String::new());
                if username.is_none() {
                    h.username.clone_from(&identity.username);
                }
                policy(h, HostAuthMethod::Password);
            } else if username.is_none() {
                h.identity_id = Some(identity.id.clone());
                identity_policy(h, identity.auth_method);
            }
        }
    }

    if let Some(value) = path {
        let key = value.as_str().ok_or("keyPath must be a string.")?.trim();
        safe(key, "keyPath")?;
        if !key.is_empty() {
            h.identity_file_paths = Some(vec![key.to_owned()]);
            h.identity_file_id = None;
            h.identity_id = Some(String::new());
            policy(h, HostAuthMethod::Key);
            h.use_ssh_agent = Some(false);
        } else {
            h.identity_file_paths = Some(Vec::new());
            if [
                &h.identity_id,
                &h.identity_file_id,
                &current.identity_id,
                &current.identity_file_id,
            ]
            .iter()
            .all(|id| id.as_deref().is_none_or(str::is_empty))
                && h.auth_method != Some(HostAuthMethod::Password)
                && current.auth_method == Some(HostAuthMethod::Key)
            {
                policy(h, HostAuthMethod::Auto);
                h.use_ssh_agent = None;
            }
        }
    }
    Ok(copy_password)
}
