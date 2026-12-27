use super::SettingsRuntime;
use netcatty_domain::models::AppSettings;
use netcatty_domain::session_log::live::LogFormat;
use netcatty_domain::DomainError;
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct SessionLogPreferences {
    pub enabled: bool,
    pub directory: Option<PathBuf>,
    pub format: LogFormat,
    pub timestamps: bool,
}

impl Default for SessionLogPreferences {
    fn default() -> Self {
        Self {
            enabled: false,
            directory: None,
            format: LogFormat::Text,
            timestamps: false,
        }
    }
}

impl SessionLogPreferences {
    pub fn auto_directory(&self) -> Option<&Path> {
        if self.enabled {
            self.directory.as_deref()
        } else {
            None
        }
    }

    fn read(settings: &AppSettings) -> Self {
        let Some(prefs) = settings.extras.get("systemPrefs") else {
            return Self::default();
        };
        Self {
            enabled: prefs
                .get("sessionLogsEnabled")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            directory: prefs
                .get("sessionLogsDir")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(PathBuf::from),
            format: prefs
                .get("sessionLogsFormat")
                .and_then(Value::as_str)
                .map(LogFormat::from_preference)
                .unwrap_or(LogFormat::Text),
            timestamps: prefs
                .get("sessionLogsTimestamps")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        }
    }
}

pub(crate) enum SessionLogChange {
    Enabled(bool),
    Directory(PathBuf),
    Format(LogFormat),
    Timestamps(bool),
}

const APPLICATION_KEY: &str = "netcatty.sessionLogApplication";

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct LogApplication {
    pub path: PathBuf,
    pub name: String,
}

impl SettingsRuntime {
    pub(crate) fn log_application(&self) -> Option<LogApplication> {
        self.local_ui::<LogApplication>(APPLICATION_KEY)
            .filter(|app| !app.path.as_os_str().is_empty())
    }

    pub(crate) fn set_log_application(&mut self, app: Option<&LogApplication>) -> Result<u64, DomainError> {
        self.try_update_envelope(|env| {
            if let Some(app) = app {
                let value = serde_json::to_value(app).map_err(|e| DomainError::Storage(e.to_string()))?;
                env.local_ui.insert(APPLICATION_KEY.into(), value);
            } else {
                env.local_ui.remove(APPLICATION_KEY);
            }
            Ok(())
        })
    }

    pub fn ssh_debug_enabled(&self) -> bool {
        self.settings().extras.get("systemPrefs")
            .and_then(|prefs| prefs.get("sshDebugLogsEnabled"))
            .and_then(serde_json::Value::as_bool) == Some(true)
    }

    pub fn session_log_preferences(&self) -> SessionLogPreferences {
        SessionLogPreferences::read(self.settings())
    }

    pub fn update_session_log_preference(
        &mut self,
        change: SessionLogChange,
    ) -> Result<u64, DomainError> {
        let (key, value) = match change {
            SessionLogChange::Enabled(on) => ("sessionLogsEnabled", Value::Bool(on)),
            SessionLogChange::Directory(path) => {
                let text = path.into_os_string().into_string().map_err(|_| {
                    DomainError::Storage(
                        "The selected directory cannot be stored as a UTF-8 path.".into(),
                    )
                })?;
                ("sessionLogsDir", Value::String(text))
            }
            SessionLogChange::Format(format) => {
                ("sessionLogsFormat", Value::from(format.preference()))
            }
            SessionLogChange::Timestamps(on) => ("sessionLogsTimestamps", Value::Bool(on)),
        };
        self.update_settings(|settings| {
            let prefs = settings
                .extras
                .entry("systemPrefs".to_owned())
                .or_insert(Value::Null);
            if !prefs.is_object() {
                *prefs = Value::Object(Default::default());
            }
            prefs[key] = value;
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn resetting_log_application_removes_the_key_across_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let open = || SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
        let app = LogApplication { path: dir.path().join("Viewer.app"), name: "Viewer".into() };
        open().set_log_application(Some(&app)).unwrap();
        assert_eq!(open().log_application().unwrap().path, app.path);
        open().set_log_application(None).unwrap();
        assert!(open().local_ui::<Value>(APPLICATION_KEY).is_none());
    }

    #[test]
    fn stored_labels_and_invalid_values_preserve_their_original_meanings() {
        let mut settings = AppSettings::default();
        assert_eq!(
            SessionLogPreferences::read(&settings),
            SessionLogPreferences::default()
        );
        for (saved, expected) in [
            ("Plain text (.log)", LogFormat::Text),
            ("ANSI raw (.ans)", LogFormat::Raw),
            ("HTML (.html)", LogFormat::Html),
            ("txt", LogFormat::Text),
            ("raw", LogFormat::Raw),
            ("html", LogFormat::Html),
            ("bogus", LogFormat::Text),
        ] {
            settings.extras.insert(
                "systemPrefs".into(),
                json!({"sessionLogsFormat":saved,"sessionLogsEnabled":true}),
            );
            let prefs = SessionLogPreferences::read(&settings);
            assert_eq!(prefs.format, expected);
            assert_eq!(prefs.auto_directory(), None);
        }
    }

    #[test]
    fn independent_settings_windows_update_only_the_changed_key_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let log_dir = dir.path().join("日志 folder ");
        let open = || SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
        let mut first = open();
        let mut second = open();
        first
            .update_settings(|s| {
                s.extras
                    .insert("systemPrefs".into(), json!({"unknownFutureSetting":7}));
            })
            .unwrap();
        first
            .update_session_log_preference(SessionLogChange::Directory(log_dir.clone()))
            .unwrap();
        second
            .update_session_log_preference(SessionLogChange::Enabled(true))
            .unwrap();
        first
            .update_session_log_preference(SessionLogChange::Format(LogFormat::Raw))
            .unwrap();
        second
            .update_session_log_preference(SessionLogChange::Timestamps(true))
            .unwrap();
        let saved = open();
        let prefs = saved.session_log_preferences();
        assert_eq!(prefs.auto_directory(), Some(log_dir.as_path()));
        assert_eq!(prefs.format, LogFormat::Raw);
        assert!(prefs.timestamps);
        assert_eq!(
            saved.settings().extras["systemPrefs"]["sessionLogsFormat"],
            "raw"
        );
        assert_eq!(
            saved.settings().extras["systemPrefs"]["unknownFutureSetting"],
            7
        );
        first
            .update_session_log_preference(SessionLogChange::Enabled(false))
            .unwrap();
        let disabled = open().session_log_preferences();
        assert_eq!(disabled.auto_directory(), None);
        assert_eq!(disabled.directory, Some(log_dir));
    }
}
