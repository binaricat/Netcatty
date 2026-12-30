//! Explorer's two shell verbs and the device-local Electron preference.
use serde::{Deserialize, Serialize};
use std::path::Path;

#[cfg(windows)]
pub(super) const ROOTS: [&str; 2] = [
    r"Software\Classes\Directory\shell\Netcatty",
    r"Software\Classes\Directory\Background\shell\Netcatty",
];
const PREFERENCE: &str = "explorer-context-menu-preferences.json";
const PROBE: &str = "explorer-context-menu-probe.json";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Verb {
    pub label: Option<String>,
    pub icon: Option<String>,
    pub command: Option<String>,
    pub hidden: bool,
}
pub(super) type Pair = [Option<Verb>; 2];

pub(super) trait Registry {
    fn read(&self, machine: bool) -> Result<Pair, String>;
    fn write_user(&mut self, old: &Pair, next: &Pair) -> Result<(), String>;
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct Preference {
    enabled: bool,
    #[serde(default)]
    schema_version: u32,
    #[serde(default)]
    executable_path: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    app_args: Vec<String>,
}

fn desired(exe: &str) -> Result<Pair, String> {
    if exe.is_empty() || exe.contains('"') || exe.contains(char::is_control) {
        return Err("Invalid Netcatty executable path".into());
    }
    Ok(["%1", "%V"].map(|token| {
        Some(Verb {
            label: Some("Open in Netcatty".into()),
            icon: Some(format!("{exe},0")),
            // The trailing dot also covers drive roots whose final slash would escape the quote.
            command: Some(format!(r#""{exe}" -- --open-terminal-path="{token}.""#)),
            hidden: false,
        })
    }))
}

fn active(user: &Pair, machine: &Pair) -> bool {
    user.iter().zip(machine).any(|(u, m)| {
        !u.as_ref().is_some_and(|v| v.hidden)
            && u.as_ref()
                .and_then(|v| v.command.as_ref())
                .or_else(|| m.as_ref().filter(|v| !v.hidden)?.command.as_ref())
                .is_some_and(|command| !command.trim().is_empty())
    })
}

pub(super) fn current(reg: &dyn Registry) -> Result<bool, String> {
    Ok(active(&reg.read(false)?, &reg.read(true)?))
}

/// Never change a different account's menu. A stale machine command is shadowed in HKCU.
pub(super) fn reconcile(
    reg: &mut dyn Registry,
    root: &Path,
    exe: &str,
    choice: Option<bool>,
) -> Result<bool, String> {
    let file = root.join(PREFERENCE);
    let saved = match std::fs::read(&file) {
        Ok(bytes) => Some(serde_json::from_slice::<Preference>(&bytes).map_err(|e| e.to_string())?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.to_string()),
    };
    let user = reg.read(false)?;
    let machine = reg.read(true)?;
    let explicit = choice.or_else(|| saved.as_ref().map(|v| v.enabled));
    if explicit.is_none() && !active(&user, &machine) {
        // Do not turn an empty portable install into an explicit opt-out.
        let probe = root.join(PROBE);
        let contents = br#"{"schemaVersion":3}"#;
        if std::fs::read(&probe).as_deref().ok() != Some(contents) {
            crate::runtime::settings_runtime::write_atomic(&probe, contents)
                .map_err(|e| e.to_string())?;
        }
        return Ok(false);
    }
    let enabled = explicit.unwrap_or(true);
    let next = if enabled {
        let pair = desired(exe)?;
        if machine == pair {
            [None, None]
        } else {
            pair
        }
    } else if machine.iter().any(Option::is_some) {
        user.clone().map(|v| {
            Some(Verb {
                hidden: true,
                ..v.unwrap_or_default()
            })
        })
    } else {
        [None, None]
    };
    let record = Preference {
        enabled,
        schema_version: 3,
        executable_path: exe.into(),
        app_args: vec![],
    };
    let mut apply = || -> Result<(), String> {
        if next != user {
            reg.write_user(&user, &next)?;
            if reg.read(false)? != next {
                return Err("Windows Explorer did not apply both menu entries".into());
            }
        }
        if saved.as_ref() != Some(&record) {
            crate::runtime::settings_runtime::write_atomic(
                &file,
                &serde_json::to_vec_pretty(&record).map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(())
    };
    if let Err(error) = apply() {
        if let Ok(after) = reg.read(false) {
            if after != user {
                reg.write_user(&after, &user)
                    .map_err(|rollback| format!("{error}. Rollback: {rollback}"))?;
            }
        }
        return Err(error);
    }
    Ok(enabled)
}

#[cfg(test)]
#[path = "menu_tests.rs"]
mod tests;
