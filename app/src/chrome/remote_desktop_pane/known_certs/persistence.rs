//! Certificate trust follows the active desktop profile, never a cloud snapshot.
use super::*;
#[cfg(target_os = "macos")]
use netcatty_domain::storage::FileVaultStore;

pub(super) enum Backing {
    Memory,
    File(PathBuf),
    #[cfg(target_os = "macos")]
    Desktop {
        root: PathBuf,
        raw: Option<String>,
    },
    Unavailable,
}

impl KnownRemoteDesktopCertStore {
    pub(crate) fn for_profile(root: &Path) -> Self {
        #[cfg(target_os = "macos")]
        if let Some(result) = FileVaultStore::desktop_remote_certs(root) {
            return Self::load(match result {
                Ok(raw) => Backing::Desktop {
                    root: root.into(),
                    raw,
                },
                Err(_) => Backing::Unavailable,
            });
        }
        Self::from_disk(root.join("known_remote_desktop_certs.json"))
    }

    pub(super) fn load(backing: Backing) -> Self {
        let raw = match &backing {
            Backing::File(path) => match std::fs::read_to_string(path) {
                Ok(text) => Some(text),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some("{}".into()),
                Err(_) => None,
            },
            #[cfg(target_os = "macos")]
            Backing::Desktop { raw, .. } => Some(raw.clone().unwrap_or_else(|| "{}".into())),
            Backing::Memory => Some("{}".into()),
            Backing::Unavailable => None,
        };
        let Some(records) = raw.as_deref().and_then(Self::parse_json) else {
            // Corrupt or unreadable trust must never enable automatic acceptance
            // or allow a new pin to overwrite the original data.
            return Self {
                backing: Backing::Unavailable,
                ..Self::in_memory()
            };
        };
        Self {
            backing,
            records,
            ..Self::in_memory()
        }
    }
}

impl Backing {
    pub(super) fn save(&mut self, next: String) -> Result<(), String> {
        match self {
            Self::Memory => Ok(()),
            Self::Unavailable => Err("Cannot read the desktop certificate store.".into()),
            Self::File(path) => {
                crate::runtime::settings_runtime::write_atomic(path, next.as_bytes())
                    .map_err(|e| e.to_string())
            }
            #[cfg(target_os = "macos")]
            Self::Desktop { root, raw } => {
                let next = merge_metadata(raw.as_deref().unwrap_or("{}"), &next)?;
                FileVaultStore::save_desktop_remote_certs(root, raw.as_deref(), next.clone())
                    .map_err(|e| e.to_string())?;
                *raw = Some(next);
                Ok(())
            }
        }
    }
}

// Preserve opaque fields on surviving Electron records. Never merge old pins
// back into the new key set after a revoke or Clear All.
#[cfg(target_os = "macos")]
fn merge_metadata(previous: &str, next: &str) -> Result<String, String> {
    use serde_json::{Map, Value};
    let parse = |s: &str| serde_json::from_str::<Map<String, Value>>(s).map_err(|e| e.to_string());
    let old = parse(previous)?;
    let mut merged = parse(next)?;
    for (key, value) in &mut merged {
        if let (Some(before), Some(after)) = (
            old.get(key).and_then(Value::as_object),
            value.as_object_mut(),
        ) {
            for (field, val) in before {
                if !matches!(
                    field.as_str(),
                    "fingerprintSha256"
                        | "subject"
                        | "issuer"
                        | "validFrom"
                        | "validTo"
                        | "trustedAt"
                        | "lastSeenAt"
                ) {
                    after.insert(field.clone(), val.clone());
                }
            }
        }
    }
    Ok(Value::Object(merged).to_string())
}
