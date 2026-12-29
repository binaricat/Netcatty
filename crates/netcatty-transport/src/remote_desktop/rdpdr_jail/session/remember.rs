//! Device-local, explicit grants. Only a matching TLS peer and the same
//! directory handle identity may re-open a saved share. No vault/sync fields.
use super::{Access, Denied, PathJailError, Session};
#[cfg(unix)]
use super::RestrictedShare;
use crate::types::RdpConfig;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

#[cfg(unix)]
impl RestrictedShare {
    fn directory_identity(&self) -> Result<[u64; 2], PathJailError> {
        let stat = rustix::fs::fstat(self.root.as_ref().ok_or(Denied)?).map_err(|_| Denied)?;
        if stat.st_ino == 0 {
            return Err(Denied);
        }
        Ok([stat.st_dev as u64, stat.st_ino as u64])
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriveProfile(PathBuf);
impl DriveProfile {
    pub fn for_host(root: &Path, id: &str, host: &str, cfg: &RdpConfig) -> Option<Self> {
        if id.trim().is_empty() || cfg.accept_invalid_certs || cfg.username.is_empty() {
            return None;
        }
        let binding = serde_json::to_vec(&(
            id,
            host,
            &cfg.hostname,
            cfg.port,
            &cfg.username,
            &cfg.domain,
        ))
        .ok()?;
        let key = format!("{:x}", Sha256::digest(binding));
        Some(Self(root.join("rdp-folder-grants").join(key)))
    }

    pub fn has_saved(&self) -> bool {
        self.0.is_file()
    }
}

#[derive(Debug)]
pub(super) struct Memory {
    profile: DriveProfile,
    peer: [u8; 32],
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Folder {
    path: PathBuf,
    identity: [u64; 2],
    read_only: bool,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    scope: String,
    peer: [u8; 32],
    folders: Vec<Folder>,
}

// A single GPUI process may have several windows connected to this host.
// Merge only the affected directory, never the window's entire stale list.
static EDIT: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
const LIMIT: u64 = 1024 * 1024;

fn local_entry(meta: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        !meta.is_symlink() && meta.mode() & 0o022 == 0
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 == 0
    }
}

impl Memory {
    fn scope(&self) -> Result<&str, PathJailError> {
        self.profile
            .0
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or(Denied)
    }

    fn read(&self) -> Result<Vec<Folder>, PathJailError> {
        let path = &self.profile.0;
        match fs::symlink_metadata(path.parent().ok_or(Denied)?) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Ok(meta) if meta.is_dir() && local_entry(&meta) => (),
            _ => return Err(Denied),
        }
        match fs::symlink_metadata(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Ok(meta) if meta.is_file() && local_entry(&meta) && meta.len() <= LIMIT => (),
            _ => return Err(Denied),
        }
        let mut data = Vec::new();
        fs::File::open(path)
            .map_err(|_| Denied)?
            .take(LIMIT + 1)
            .read_to_end(&mut data)
            .map_err(|_| Denied)?;
        if data.len() as u64 > LIMIT {
            return Err(Denied);
        }
        let saved: Saved = serde_json::from_slice(&data).map_err(|_| Denied)?;
        Ok(if saved.peer == self.peer && saved.scope == self.scope()? {
            saved.folders
        } else {
            Vec::new()
        })
    }

    fn update(
        &self,
        drive: &super::Drive,
        access: Option<bool>,
        explicit: bool,
    ) -> Result<bool, PathJailError> {
        let _lock = EDIT.lock();
        let mut folders = self.read()?;
        let identity = drive.share.directory_identity()?;
        let i = folders.iter().position(|f| f.path == drive.local_path);
        // A stale session must not recreate a grant removed in another window
        // or change permissions on a replacement selected at the same path.
        if !explicit && i.is_none_or(|i| folders[i].identity != identity) {
            return Ok(false);
        }
        match (i, access) {
            (Some(i), None) => {
                folders.remove(i);
            }
            (None, None) => return Ok(false),
            (i, Some(read_only)) => {
                let folder = Folder {
                    path: drive.local_path.clone(),
                    identity,
                    read_only,
                };
                if let Some(i) = i {
                    folders[i] = folder;
                } else {
                    folders.push(folder);
                }
            }
        }
        let path = &self.profile.0;
        if folders.is_empty() {
            fs::remove_file(path).map_err(|_| Denied)?;
            return Ok(false);
        }
        let dir = path.parent().ok_or(Denied)?;
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.recursive(true).create(dir).map_err(|_| Denied)?;
        if !dir
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir() && local_entry(&m))
        {
            return Err(Denied);
        }
        let bytes = serde_json::to_vec(&Saved {
            scope: self.scope()?.to_owned(),
            peer: self.peer,
            folders,
        })
        .map_err(|_| Denied)?;
        if bytes.len() as u64 > LIMIT {
            return Err(Denied);
        }
        let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|_| Denied)?;
        file.write_all(&bytes).map_err(|_| Denied)?;
        file.as_file().sync_all().map_err(|_| Denied)?;
        file.persist(path).map_err(|_| Denied)?;
        Ok(access.is_some())
    }
}

impl Session {
    pub(crate) fn restore_folders(
        &mut self,
        profile: DriveProfile,
        peer: [u8; 32],
    ) -> Vec<(u32, String)> {
        let memory = Memory { profile, peer };
        let folders = memory.read().unwrap_or_default();
        self.memory = Some(memory);
        let mut announce = Vec::new();
        for f in folders {
            if self.contains_path(&f.path) {
                continue;
            }
            let access = if f.read_only {
                Access::ReadOnly
            } else {
                Access::ReadWrite
            };
            let Ok(id) = self.grant(&f.path, access) else {
                continue;
            };
            let drive = self.drives.get_mut(&id).unwrap();
            // Check the opened handle before the device ID is ever announced.
            if drive.share.directory_identity().ok() != Some(f.identity) {
                self.revoke(id);
                continue;
            }
            drive.remembered = true;
            announce.push((id, drive.name.clone()));
        }
        announce
    }
    pub(crate) fn remember_folder(&mut self, id: u32, remember: bool) -> Result<(), PathJailError> {
        let drive = self.drives.get_mut(&id).ok_or(Denied)?;
        if drive.remembered != remember {
            drive.remembered = self.memory.as_ref().ok_or(Denied)?.update(
                drive,
                remember.then_some(drive.share.read_only),
                remember,
            )?;
        }
        Ok(())
    }
    pub(super) fn update_remembered_access(
        &self,
        id: u32,
        read_only: bool,
    ) -> Result<bool, PathJailError> {
        let drive = self.drives.get(&id).ok_or(Denied)?;
        if !drive.remembered {
            return Ok(false);
        }
        self.memory
            .as_ref()
            .ok_or(Denied)?
            .update(drive, Some(read_only), false)
    }
}

#[cfg(test)]
mod tests;
