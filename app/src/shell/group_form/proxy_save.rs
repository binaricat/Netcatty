//! GroupDetailsPanel.handleSave and HostDetailsPanel.helpers.prepareProxyConfigForSave.
use super::*;
use crate::chrome::vault::proxies::{
    has_incomplete_proxy_identity, has_unreadable_proxy_credential, ProxyIdentityOption,
};

const UNREADABLE: &str = "hostDetails.proxyPanel.unreadableIdentity";
const INCOMPLETE: &str = "hostDetails.proxyPanel.incompleteIdentity";
const MISSING: &str = "hostDetails.proxyPanel.missingIdentity";
const PROFILE: &str = "hostDetails.proxyPanel.missingSaved";
const REQUIRED: &str = "hostDetails.proxyPanel.error.required";
const PORT: &str = "proxyProfiles.error.port";

pub(super) fn apply(
    owner: gpui_kit::WindowId,
    draft: &HostAsideInteractiveState,
    group: &mut GroupConfig,
    vault: &VaultRuntime,
    cx: &App,
) -> Result<(), &'static str> {
    let value = |key| UiInputRegistry::value(owner, key, cx);
    let host = value(KEY_SUB_PROXY_HOST);
    let username = value(KEY_SUB_PROXY_USER);
    let password = value(KEY_SUB_PROXY_PASS);
    let command = value(KEY_SUB_PROXY_CMD);
    let custom = [&host, &username, &password, &command]
        .iter()
        .any(|s| !s.trim().is_empty())
        || draft.proxy_identity_id.is_some();
    let prior = group.proxy_config.take();
    group.direct_proxy = (draft.proxy_kind == "None").then_some(true);
    group.proxy_profile_id = None;
    match draft.proxy_kind {
        "None" => {}
        "Profile" if !custom => group.proxy_profile_id = draft.proxy_profile_id.clone(),
        "Inherit" if !custom => {}
        kind => {
            let kind = match kind {
                "ProxyCommand" => ProxyType::Command,
                "SOCKS5" => ProxyType::Socks5,
                _ => ProxyType::Http,
            };
            let port = if kind == ProxyType::Command {
                0
            } else {
                value(KEY_SUB_PROXY_PORT)
                    .trim()
                    .parse::<u16>()
                    .unwrap_or_default()
            };
            group.proxy_config = Some(ProxyConfig {
                kind,
                host,
                port,
                command: (!command.is_empty()).then_some(command),
                username: (!username.is_empty()).then_some(username),
                password: (!password.is_empty()).then_some(password),
                identity_id: draft.proxy_identity_id.clone(),
                extras: prior.map(|p| p.extras).unwrap_or_default(),
            });
        }
    }
    prepare(group, vault)
}

pub(super) fn prepare(group: &mut GroupConfig, vault: &VaultRuntime) -> Result<(), &'static str> {
    if group.direct_proxy == Some(true) {
        group.proxy_config = None;
        group.proxy_profile_id = None;
        return Ok(());
    }
    let payload = vault.payload();
    let saved = group
        .proxy_profile_id
        .as_deref()
        .filter(|id| !id.is_empty())
        .map(|id| {
            payload
                .proxy_profiles
                .iter()
                .find(|p| p.id == id)
                .ok_or(PROFILE)
        })
        .transpose()?;
    if let Some(manual) = &mut group.proxy_config {
        if manual.kind == ProxyType::Command {
            let command = manual.command.as_deref().unwrap_or_default().trim();
            if command.is_empty() {
                group.proxy_config = None;
            } else {
                manual.command = Some(command.to_owned());
                manual.host.clear();
                manual.port = 0;
                manual.identity_id = None;
                manual.username = None;
                manual.password = None;
            }
        } else {
            manual.host = manual.host.trim().to_owned();
            let empty = |s: &Option<String>| s.as_deref().is_none_or(|v| v.trim().is_empty());
            if manual.host.is_empty() {
                if !empty(&manual.username) || !empty(&manual.password) {
                    return Err(REQUIRED);
                }
                group.proxy_config = None;
            } else if manual.port == 0 {
                return Err(PORT);
            } else if !empty(&manual.identity_id) {
                manual.username = None;
                manual.password = None;
            } else {
                manual.username = manual
                    .username
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
            }
        }
    }
    let Some(proxy) = saved.map(|p| &p.config).or(group.proxy_config.as_ref()) else {
        return Ok(());
    };
    // Resolve only the selected secret. Never include the value in diagnostics.
    if let Some(id) = proxy
        .identity_id
        .as_deref()
        .filter(|id| !id.trim().is_empty())
    {
        let identity = payload
            .identities
            .iter()
            .find(|i| i.id == id)
            .ok_or(MISSING)?;
        let credentials = [ProxyIdentityOption {
            id: identity.id.clone(),
            label: identity.label.clone(),
            username: identity.username.clone(),
            password: vault.identity_password(identity).map_err(|_| UNREADABLE)?,
        }];
        if has_incomplete_proxy_identity(Some(id), &credentials) {
            return Err(INCOMPLETE);
        }
        if has_unreadable_proxy_credential(Some(id), None, None, &credentials) {
            return Err(UNREADABLE);
        }
    } else if let Some(username) = proxy.username.as_deref().filter(|s| !s.trim().is_empty()) {
        let password = match saved {
            Some(profile) => vault
                .proxy_profile_password(profile)
                .map_err(|_| UNREADABLE)?,
            None => proxy.password.clone(),
        };
        if has_unreadable_proxy_credential(None, Some(username), password.as_deref(), &[]) {
            return Err(UNREADABLE);
        }
    }
    Ok(())
}

#[cfg(all(test, feature = "ui-tests"))]
#[path = "proxy_save_tests.rs"]
mod tests;
