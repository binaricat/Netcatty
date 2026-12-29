//! Per-launch projection of the installed origin. A write owns a changed
//! collection (including an empty one), never the rest of the source.
use super::*;
use std::sync::OnceLock;

struct Mount {
    local: PathBuf,
    base: Value,
    settings: Box<SettingsDiskEnvelope>,
    partial: bool,
}

static LIVE: OnceLock<Mount> = OnceLock::new();
const SELECTED: &str = "desktop-selected";
const CHANGES: &str = "desktop-overrides.json";

fn active(local: &Path) -> Option<&'static Mount> {
    LIVE.get().filter(|mount| mount.local == local)
}

pub(super) fn selected(local: &Path) -> bool {
    local.join(SELECTED).try_exists().unwrap_or(true)
}

pub(super) fn incomplete(local: &Path) -> bool {
    active(local).map_or_else(|| selected(local), |mount| mount.partial)
}

impl FileVaultStore {
    pub fn mounted_settings(local: &Path) -> Option<SettingsDiskEnvelope> {
        active(local).map(|mount| (*mount.settings).clone())
    }

    pub(in crate::storage) fn mounted(&self) -> bool {
        active(&self.root_dir).is_some()
    }

    pub(super) fn mount(
        &self,
        root: &Path,
        base: Value,
        settings: Box<SettingsDiskEnvelope>,
        partial: bool,
        passphrases: Option<zeroize::Zeroizing<String>>,
    ) -> Result<(), DomainError> {
        if !selected(&self.root_dir) {
            if let Some(value) = passphrases {
                let device = self.device.clone().ok_or_else(invalid)?;
                let slot = crate::default_key_passphrases::SECRET_SLOT;
                let secrets = ProfileSecrets::new(device, "vault");
                if secrets.get_secret(slot)?.is_none() {
                    secrets.set_secret(slot, &value)?;
                }
            }
            if root.join(indexed_db::PATH).try_exists().unwrap_or(true) {
                self.defer_history(root, &base)?;
            }
            Self::write_atomic(&self.root_dir.join(SELECTED), b"electron\n")?;
            browser::seed_icons(root, &self.root_dir);
        }
        LIVE.set(Mount {
            local: self.root_dir.clone(),
            base,
            settings,
            partial,
        })
        .map_err(|_| invalid())
    }

    fn changes(&self) -> Result<Value, DomainError> {
        let mut changes: Value = match fs::read(self.root_dir.join(CHANGES)) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| invalid())?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(json!({"payload":{}})),
            _ => return Err(invalid()),
        };
        if !changes["payload"].is_object() {
            return Err(invalid());
        }
        self.device
            .as_ref()
            .ok_or_else(invalid)?
            .fields(&mut changes, false)?;
        Ok(changes)
    }

    pub(in crate::storage) fn mounted_doc(&self) -> Result<Option<Value>, DomainError> {
        let Some(mount) = active(&self.root_dir) else {
            if selected(&self.root_dir) {
                return Err(invalid());
            }
            return Ok(None);
        };
        let mut doc = mount.base.clone();
        let mut edits = self.changes()?;
        let payload = edits.as_object_mut().unwrap().remove("payload").unwrap();
        apply(&mut doc["payload"], payload)?;
        apply(&mut doc, edits)?;
        Ok(Some(doc))
    }

    pub(in crate::storage) fn write_mounted(&self, mut doc: Value) -> Result<(), DomainError> {
        let mount = active(&self.root_dir).ok_or_else(invalid)?;
        let old = self.changes()?;
        let payload = doc
            .as_object_mut()
            .ok_or_else(invalid)?
            .remove("payload")
            .ok_or_else(invalid)?;
        let mut edits = delta(&mount.base, &old, doc)?;
        edits["payload"] = delta(&mount.base["payload"], &old["payload"], payload)?;
        self.device
            .as_ref()
            .ok_or_else(invalid)?
            .fields(&mut edits, true)?;
        Self::write_atomic(
            &self.root_dir.join(CHANGES),
            &serde_json::to_vec(&edits).map_err(|_| invalid())?,
        )
    }
}

fn apply(target: &mut Value, edits: Value) -> Result<(), DomainError> {
    let map = target.as_object_mut().ok_or_else(invalid)?;
    for (key, value) in edits.as_object().ok_or_else(invalid)? {
        if value.is_null() {
            map.remove(key);
        } else {
            map.insert(key.clone(), value.clone());
        }
    }
    Ok(())
}

fn delta(base: &Value, old: &Value, mut next: Value) -> Result<Value, DomainError> {
    let fields = next.as_object_mut().ok_or_else(invalid)?;
    for key in base
        .as_object()
        .ok_or_else(invalid)?
        .keys()
        .chain(old.as_object().ok_or_else(invalid)?.keys())
    {
        fields.entry(key.clone()).or_insert(Value::Null);
    }
    fields.retain(|key, value| old.get(key).is_some() || base.get(key) != Some(value));
    Ok(next)
}
