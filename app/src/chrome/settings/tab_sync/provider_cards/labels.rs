use super::{CloudProviderState, SettingsWindowView};
use netcatty_ui::i18n::Messages;

pub(super) fn connection_blocked(view: &SettingsWindowView, p: &CloudProviderState) -> bool {
    blocked(&view.state, view.migration.initialized, p)
}

fn blocked(
    state: &crate::chrome::settings::SettingsState,
    initialized: bool,
    p: &CloudProviderState,
) -> bool {
    state.sync_github_device_flow.is_some()
        || state.sync_browser_oauth.is_some()
        || state.sync_providers.iter().any(|other| {
            (!other.connected && other.busy) || (!initialized && other.connected && !p.connected)
        })
}

pub(super) fn provider_name(p: &CloudProviderState, labels: Messages) -> String {
    crate::chrome::settings::sync_feedback::name(&p.id, &p.name, labels)
}

pub(super) fn provider_subtitle(
    p: &CloudProviderState,
    available: bool,
    last: Option<u64>,
    error: Option<&str>,
    labels: Messages,
) -> String {
    if let Some(text) = error {
        return text.into();
    }
    if !available {
        return labels.text("cloudSync.provider.pluginUnavailable").into();
    }
    if p.connected {
        let time = last_sync(last, chrono::Utc::now().timestamp_millis(), labels);
        return match p.account.as_deref().filter(|s| !s.is_empty()) {
            Some(account) => format!("{account} · {time}"),
            None => time,
        };
    }
    if p.id == "webdav"
        && !p.busy
        && !p.creds.webdav_url.is_empty()
        && p.creds.webdav_password.is_empty()
        && p.creds.webdav_token.is_empty()
    {
        return labels.text("cloudSync.task.credentials").into();
    }
    labels
        .text(if p.busy {
            "cloudSync.provider.connecting"
        } else {
            "cloudSync.provider.notConnected"
        })
        .into()
}

fn last_sync(last: Option<u64>, now: i64, labels: Messages) -> String {
    let Some(last) = last.and_then(|n| i64::try_from(n).ok()).filter(|n| *n > 0) else {
        return labels.text("cloudSync.lastSync.never").into();
    };
    match now.saturating_sub(last) {
        ..=59_999 => labels.text("cloudSync.lastSync.justNow").into(),
        age @ 60_000..=3_599_999 => labels.format(
            "cloudSync.lastSync.minutesAgo",
            &[("minutes", &(age / 60_000).to_string())],
        ),
        _ => crate::chrome::settings::sync_dialogs::format_sync_timestamp_ms(Some(last), &labels),
    }
}

pub(super) fn provider_error(id: &str, name: &str, error: &str, labels: Messages) -> String {
    use crate::runtime::cloud_connections::plugin::{FAILED, SAVE_FAILED, UNAVAILABLE};
    let key = match error {
        "GitHub Personal Access Token is required"
        | "OneDrive OAuth access token is required"
        | "Google Drive OAuth access token is required" => {
            return labels.format("cloudSync.provider.tokenRequired", &[("name", name)])
        }
        "WebDAV Server URL is required" => "cloudSync.webdav.validation.endpoint",
        "WebDAV username and password are required" => "cloudSync.webdav.validation.credentials",
        "WebDAV token is required" => "cloudSync.webdav.validation.token",
        "S3 Region is required" | "S3 Endpoint and Bucket are required"
        | "S3 Access Key ID and Secret Access Key are required" => {
            "cloudSync.s3.validation.required"
        }
        "Master Key is locked" => "cloudSync.unlock.empty",
        "Saved credentials are missing" => "cloudSync.provider.missingCredentials",
        UNAVAILABLE => "cloudSync.provider.pluginUnavailable",
        FAILED => "cloudSync.provider.pluginFailed",
        SAVE_FAILED => "cloudSync.provider.saveFailed",
        _ if id == "onedrive" => {
            return crate::chrome::settings::sync_feedback::failure(
                &netcatty_domain::models::clean_onedrive_error_message(error),
                labels,
            )
        }
        _ => return crate::chrome::settings::sync_feedback::failure(error, labels),
    };
    labels.text(key).into()
}

#[cfg(test)]
#[path = "label_tests.rs"]
mod tests;
