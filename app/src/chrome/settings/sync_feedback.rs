//! Only render user-facing classifications of transport failures. Remote
//! response bodies, credential-bearing URLs and parser dumps stay off screen.
use crate::chrome::i18n::Messages;

pub(super) fn name(id: &str, fallback: &str, m: Messages) -> String {
    match id {
        "s3" => m.text("cloudSync.provider.s3").into(),
        "webdav" => m.text("cloudSync.provider.webdav").into(),
        _ => fallback.into(),
    }
}

fn http_code(message: &str) -> Option<u16> {
    [
        "http/1.1 ",
        "http ",
        "status code: ",
        "status code ",
        "status: ",
        "status ",
    ]
    .iter()
    .filter_map(|mark| message.split_once(mark).map(|(_, tail)| tail))
    .filter_map(|tail| {
        tail.split(|c: char| !c.is_ascii_digit())
            .next()?
            .parse()
            .ok()
    })
    .find(|v| (400..=599).contains(v))
}

pub(super) fn save_error(error: &netcatty_domain::DomainError) -> &'static str {
    use netcatty_domain::DomainError;
    match error {
        DomainError::SecretStore(_) | DomainError::DecryptionFailed => "cloudSync.provider.localCredentials",
        DomainError::Storage(_) => "cloudSync.localProfileError",
        DomainError::SyncBlocked(_) => "cloudSync.task.connectionChanged",
        _ => "cloudSync.provider.saveFailed",
    }
}

pub(crate) fn failure(message: &str, m: Messages) -> String {
    use crate::runtime::cloud_connections::plugin::{FAILED, SAVE_FAILED, UNAVAILABLE};
    if message.contains("Cloud uploads paused to protect records not yet verified on this device.") {
        return m.text("profile.partialImport").into();
    }
    if message.starts_with("secret store error:") {
        return m.text("cloudSync.provider.localCredentials").into();
    }
    if message == "storage error: Cannot safely read or update the Netcatty desktop profile." {
        return m.text("cloudSync.localProfileError").into();
    }
    // Locally generated messages may have already gone through i18n.
    for key in [
        "cloudSync.localProfileError",
        "cloudSync.provider.localCredentials",
        "cloudSync.conflict.decryptFailed",
        "cloudSync.revisionHistory.decryptFailed",
        "cloudSync.revisionHistory.revisionNotFound",
        "cloudSync.provider.denied",
        "cloudSync.provider.expired",
        "cloudSync.provider.reconnect",
        "cloudSync.pluginConfig.invalidJson",
        "cloudSync.pluginConfig.schemaInvalid",
        "cloudSync.provider.pluginUnavailable",
        "cloudSync.provider.saveFailed",
        "cloudSync.task.changed",
        "cloudSync.task.unverifiedDrive",
        "cloudSync.webdav.validation.conditionalPut",
        "cloudSync.webdav.restoreHttps",
        "cloudSync.webdav.targetAppeared",
        "cloudSync.task.connectionChanged",
        "cloudSync.provider.vaultUnavailable",
        "cloudSync.unlock.empty",
        "cloudSync.task.busy",
        "sync.autoSync.emptyVaultManual",
    ] {
        if message == key || message == m.text(key) {
            return m.text(key).to_owned();
        }
    }
    for name in ["Google Drive", "Microsoft OneDrive", "GitHub Gist"] {
        if message == m.format("cloudSync.provider.oauthMissing", &[("name", name)]) {
            return message.into();
        }
    }
    let text = message.to_ascii_lowercase();
    let code = http_code(&text);
    let has = |patterns: &[&str]| patterns.iter().any(|needle| text.contains(needle));
    let key = match code {
        _ if message.strip_prefix("sync blocked: ")
            == Some(netcatty_domain::storage::DesktopSync::WEBDAV_HTTP_RESTORE) =>
            "cloudSync.webdav.restoreHttps",
        Some(409 | 412) => "cloudSync.task.changed",
        Some(401) => "cloudSync.task.credentials",
        Some(403) => "cloudSync.task.forbidden",
        Some(404) => "cloudSync.task.missing",
        Some(429) => "cloudSync.task.rateLimit",
        Some(507) => "cloudSync.task.quota",
        Some(500..=599) => "cloudSync.task.service",
        _ if has(&["local vault is empty. use download to restore it."]) => {
            "sync.autoSync.emptyVaultManual"
        }
        _ if has(&["onedrive session expired"]) => "cloudSync.task.sessionExpired",
        _ if has(&["onedrive token refresh failed"]) => "cloudSync.task.refreshFailed",
        _ if message.contains(UNAVAILABLE) => "cloudSync.provider.pluginUnavailable",
        _ if message.contains(SAVE_FAILED) => "cloudSync.provider.saveFailed",
        _ if message.contains(FAILED) => "cloudSync.provider.pluginFailed",
        _ if has(&["webdav conditional put could not be verified"]) => {
            "cloudSync.webdav.validation.conditionalPut"
        }
        _ if has(&["webdav digest challenge", "supported digest challenge"]) => {
            "cloudSync.webdav.validation.digest"
        }
        _ if has(&["certificate", "tls handshake", "unknownissuer"]) => "cloudSync.task.tls",
        _ if has(&[
            "undecryptable",
            "decrypt",
            "invalid password or tampered",
            "crypto error",
        ]) =>
        {
            "cloudSync.conflict.decryptFailed"
        }
        _ if has(&["drive upload stopped: no strong etag"]) => "cloudSync.task.unverifiedDrive",
        _ if has(&[
            "review both copies",
            "snapshot changed",
            "changed since",
            "sync again to review",
        ]) =>
        {
            "cloudSync.task.changed"
        }
        _ if has(&["cloud connection changed", "connection is missing"]) => {
            "cloudSync.task.connectionChanged"
        }
        _ if has(&["credentials are missing", "credentials unavailable"]) => {
            "cloudSync.provider.missingCredentials"
        }
        _ if has(&["vault unavailable", "vault is unavailable"]) => {
            "cloudSync.provider.vaultUnavailable"
        }
        _ if has(&[
            "master key is locked",
            "unlock the vault",
            "unlock master key",
        ]) =>
        {
            "cloudSync.unlock.empty"
        }
        _ if has(&["sync in progress", "already syncing"]) => "cloudSync.task.busy",
        _ if has(&["permission denied", "access denied", "forbidden"]) => {
            "cloudSync.task.forbidden"
        }
        _ if has(&[
            "reauth",
            "unauthoriz",
            "unauthoris",
            "invalid_grant",
            "invalid_token",
            "authentication failed",
            "expired token",
        ]) =>
        {
            "cloudSync.task.credentials"
        }
        _ if has(&[
            "timed out",
            "timeout",
            "dns",
            "network",
            "connect error",
            "connection refused",
            "error sending request",
            "unreachable",
        ]) =>
        {
            "cloudSync.task.network"
        }
        _ if has(&["protocol error:", "error decoding response body"]) => {
            "cloudSync.task.invalidResponse"
        }
        _ => "cloudSync.task.unknown",
    };
    match code {
        Some(code) => format!("{} (HTTP {code})", m.text(key)),
        None => m.text(key).to_owned(),
    }
}

pub(super) fn status(state: &super::SettingsState, m: Messages) -> String {
    let value = state.sync_last_status.as_str();
    match value {
        "Ready" | "Vault unlocked" => m.text("cloudSync.unlock.readyToast").into(),
        "Sync in progress" => m.text("sync.syncing").into(),
        "Master key locked" => m.text("cloudSync.unlock.empty").into(),
        "Restored the selected local backup." => {
            m.text("cloudSync.localBackups.restoreSuccess").into()
        }
        "Could not save the sync connection." => m.text("cloudSync.provider.saveFailed").into(),
        _ if state
            .sync_providers
            .iter()
            .any(|p| p.last_error.as_deref() == Some(value)) =>
        {
            failure(value, m)
        }
        _ => value.into(),
    }
}

pub(super) fn update_mirrors(
    state: &mut super::SettingsState,
    result: &super::sync_overview::MirrorsChecked,
    m: Messages,
) {
    let mut replaces_status = false;
    for provider in state
        .sync_providers
        .iter_mut()
        .filter(|p| p.connected && !p.busy)
    {
        if let Some(error) = result.1.get(&provider.id) {
            replaces_status |= provider.last_error.as_ref().is_some_and(|error| {
                error == &state.sync_last_status || failure(error, m) == state.sync_last_status
            });
            provider.last_error.clone_from(error);
        }
    }
    if replaces_status {
        state.sync_last_status = state
            .sync_providers
            .iter()
            .filter(|p| p.connected)
            .find_map(|p| p.last_error.as_deref())
            .map(|err| failure(err, m))
            .unwrap_or_else(|| "Ready".into());
    }
}

#[cfg(test)]
#[path = "sync_feedback_tests.rs"]
mod tests;
