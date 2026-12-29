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
        let path = root.join("known_remote_desktop_certs.json");
        #[cfg(any(windows, target_os = "linux"))]
        Self::seed_missing(&path, || {
            netcatty_domain::FileVaultStore::installed_remote_certs(root)
        });
        Self::from_disk(path)
    }

    #[cfg(any(windows, target_os = "linux"))]
    fn seed_missing(path: &Path, source: impl FnOnce() -> Option<String>) {
        use std::io::Write;
        // Removing even the last pin persists {}. Never merge across that boundary.
        if !matches!(path.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
            return;
        }
        let Some(raw) = source() else { return };
        let Some(mut records) = Self::parse_json(&raw) else {
            return;
        };
        records.retain(|key, pin| {
            parse_remote_desktop_cert_key(key).is_some_and(|(protocol, host, port)| {
                get_remote_desktop_cert_key(protocol, &host, port) == *key
            }) && pin.trusted_at > 0
                && pin.fingerprint_sha256.split(':').count() == 32
        });
        let store = Self {
            records,
            ..Self::in_memory()
        };
        let Some(root) = path.parent() else { return };
        let Ok(mut file) = tempfile::NamedTempFile::new_in(root) else {
            return;
        };
        if file.write_all(store.serialize_json().as_bytes()).is_ok()
            && file.as_file().sync_all().is_ok()
        {
            let _ = file.persist_noclobber(path);
        }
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

#[cfg(any(windows, target_os = "linux"))]
#[test]
fn installed_pins_apply_only_to_the_original_peer_and_never_return_after_removal() {
    use CertProtocol::{Rdp, Vnc};
    use KnownRemoteDesktopCertStore as Store;
    use RemoteDesktopCertVerificationResult::{Changed, FirstSeen, Trusted};
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("known_remote_desktop_certs.json");
    let fp = "ab".repeat(32);
    let source = || {
        Some(
            serde_json::json!({
                "rdp:::1:3389": {"fingerprintSha256":fp, "trustedAt":1},
                "vnc:::1:3389": {"fingerprintSha256":"cd".repeat(32), "trustedAt":2},
                "rdp:other:3389": {"fingerprintSha256":fp},
                "rdp:short:3389": {"fingerprintSha256":"AB", "trustedAt":3}
            })
            .to_string(),
        )
    };
    Store::seed_missing(&path, source);
    let mut pins = Store::from_disk(path.clone());
    assert_eq!(pins.list().len(), 2);
    assert!(matches!(pins.verify(Rdp, "::1", 3389, &fp), Trusted { .. }));
    assert!(matches!(pins.verify(Vnc, "::1", 3389, &fp), Changed { .. }));
    assert_eq!(pins.verify(Rdp, "::1", 3390, &fp), FirstSeen);
    assert_eq!(pins.verify(Rdp, "other", 3389, &fp), FirstSeen);
    assert!(pins.remove(Rdp, "::1", 3389));
    Store::seed_missing(&path, source);
    let mut pins = Store::from_disk(path.clone());
    assert_eq!(pins.verify(Rdp, "::1", 3389, &fp), FirstSeen);
    assert_eq!(pins.clear_all(), 1);
    Store::seed_missing(&path, source);
    assert!(Store::from_disk(path).list().is_empty());
}
