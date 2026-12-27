//! Electron useUpdateCheck stores a millisecond timestamp and a serialized
//! ReleaseInfo. Never promote cached URLs or assets into install candidates.
use super::*;
use netcatty_domain::release_check::{self, ReleaseInfo};
use serde_json::{Value, json};

const CHECKED: &str = "netcatty_update_last_check_v1";
const RELEASE: &str = "netcatty_update_latest_release_v1";
const DISMISSED: &str = "netcatty_update_dismissed_version_v1";

pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

impl SettingsRuntime {
    pub(crate) fn automatic_updates(&self) -> bool {
        self.settings()
            .extras
            .get("systemPrefs")
            .and_then(|p| p["autoUpdateEnabled"].as_bool())
            .or_else(
                || match self.local_ui::<Value>("netcatty_auto_update_enabled_v1")? {
                    Value::Bool(b) => Some(b),
                    Value::String(s) => s.parse().ok(),
                    _ => None,
                },
            )
            .unwrap_or(true)
    }
    pub(crate) fn last_release_check(&self) -> Option<u64> {
        let time = self.local_ui::<Value>(CHECKED)?;
        let checked = time.as_u64().or_else(|| time.as_str()?.parse().ok())?;
        (checked > 0).then_some(checked)
    }
    pub(crate) fn cached_release(&self, now: u64) -> Option<(ReleaseInfo, bool)> {
        let checked = self.last_release_check()?;
        if checked > now {
            return None;
        }
        let mut row = self.local_ui::<Value>(RELEASE)?;
        if let Some(raw) = row.as_str() {
            row = serde_json::from_str(raw).ok()?;
        }
        let release = release_check::cached_announcement(&row)?;
        Some((release, now - checked < 3_600_000))
    }
    pub(crate) fn dismissed_release(&self, version: &str) -> bool {
        self.local_ui::<String>(DISMISSED).as_deref() == Some(version)
    }
    pub(crate) fn dismiss_release(&mut self, version: &str) -> Result<(), DomainError> {
        self.update_local_ui::<String>(DISMISSED, |v| *v = version.into())
            .map(drop)
    }
    pub(crate) fn record_release(
        &mut self,
        release: &ReleaseInfo,
        now: u64,
    ) -> Result<(), DomainError> {
        let row = release_check::announcement_record(release);
        self.update_envelope(|disk| {
            disk.local_ui.insert(CHECKED.into(), json!(now));
            disk.local_ui
                .insert(RELEASE.into(), Value::String(row.to_string()));
        })
        .map(drop)
    }
}

#[cfg(test)]
#[path = "release_cache_tests.rs"]
mod tests;
