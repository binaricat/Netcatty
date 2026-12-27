//! One non-persistent grant table per connection. Only local code can grant or revoke.
use super::{OpenMode, PathJailError, RestrictedShare};
use ironrdp_rdpdr::pdu::efs::ServerDriveIoRequest;
use std::collections::{HashMap, HashSet};
use std::fs::File;
#[cfg(unix)]
use std::os::unix::fs::FileExt;
#[cfg(windows)]
use std::os::windows::fs::FileExt;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

use PathJailError::Denied;

mod channel;
mod metadata;
mod open;
mod remember;
pub(crate) use channel::{Backend, DriveChannel};
pub use remember::DriveProfile;

#[derive(Clone, Copy)]
pub enum Access {
    ReadOnly,
    ReadWrite,
}

impl Access {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::ReadOnly => "NCRO",
            Self::ReadWrite => "NCRW",
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Completion {
    Opened(u32),
    Read(Vec<u8>),
    Written(usize),
    Closed,
}

#[derive(Debug)]
struct Drive {
    remembered: bool,
    order: u32,
    name: String,
    local_path: std::path::PathBuf,
    share: RestrictedShare,
    files: HashMap<u32, File>,
    file_paths: HashMap<u32, String>,
    delete_on_close: HashSet<u32>,
    #[cfg(unix)]
    directories: HashMap<u32, rustix::fs::Dir>,
    #[cfg(windows)]
    directories: HashMap<u32, std::fs::ReadDir>,
    dir_patterns: HashMap<u32, String>,
}

#[derive(Default, Debug)]
pub struct Session {
    memory: Option<remember::Memory>,
    drives: HashMap<u32, Drive>,
}

// Never recycle a device or file identifier on reconnect or regrant.
fn next_id() -> Result<u32, PathJailError> {
    static NEXT: AtomicU32 = AtomicU32::new(10);
    NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
        .map_err(|_| Denied)
}

/// Local presentation only. Never persisted or sent to the peer.
pub struct SharedDrive {
    pub remembered: Option<bool>,
    pub id: u32,
    pub name: String,
    pub path: std::path::PathBuf,
    pub read_only: bool,
}

impl Session {
    pub(crate) fn folder_count(&self) -> usize {
        self.drives.len()
    }

    pub(crate) fn contains_path(&self, selected: &Path) -> bool {
        self.drives
            .values()
            .any(|drive| drive.local_path == selected)
    }

    pub(crate) fn drive_name(&self, id: u32) -> Option<&str> {
        self.drives.get(&id).map(|drive| drive.name.as_str())
    }

    pub(crate) fn folders(&self) -> Vec<SharedDrive> {
        let mut rows: Vec<_> = self
            .drives
            .iter()
            .map(|(&id, d)| SharedDrive {
                remembered: self.memory.as_ref().map(|_| d.remembered),
                id,
                name: d.name.clone(),
                path: d.local_path.clone(),
                read_only: d.share.read_only,
            })
            .collect();
        rows.sort_unstable_by_key(|row| self.drives[&row.id].order);
        rows
    }

    // RDPDR's preferred DOS name has eight bytes including the terminator.
    // Keep the local path out of the device announcement and volume label.
    fn next_name(&self, access: Access) -> Result<String, PathJailError> {
        let prefix = access.name();
        let used: HashSet<_> = self.drives.values().map(|d| d.name.as_str()).collect();
        if !used.contains(prefix) {
            return Ok(prefix.into());
        }
        (2..=999)
            .map(|i| format!("{prefix}{i}"))
            .find(|name| !used.contains(name.as_str()))
            .ok_or(Denied)
    }

    pub fn grant(&mut self, selected: &Path, access: Access) -> Result<u32, PathJailError> {
        let share = RestrictedShare::new(selected, matches!(access, Access::ReadOnly))?;
        let id = next_id()?;
        let name = self.next_name(access)?;
        self.install(id, id, name, selected.to_owned(), share);
        Ok(id)
    }

    // Keep the originally opened directory, even if its path has since
    // been renamed or replaced. Drop outstanding file handles and pending
    // operations before allowing the server to use the new access mode.
    pub(crate) fn change_access(
        &mut self,
        device: u32,
        access: Access,
    ) -> Result<u32, PathJailError> {
        let id = next_id()?;
        let name = self.next_name(access)?;
        let remembered =
            self.update_remembered_access(device, matches!(access, Access::ReadOnly))?;
        let mut old = self.drives.remove(&device).ok_or(Denied)?;
        old.share.read_only = matches!(access, Access::ReadOnly);
        self.install(id, old.order, name, old.local_path, old.share);
        self.drives.get_mut(&id).unwrap().remembered = remembered;
        Ok(id)
    }

    fn install(
        &mut self,
        id: u32,
        order: u32,
        name: String,
        local_path: std::path::PathBuf,
        share: RestrictedShare,
    ) {
        self.drives.insert(
            id,
            Drive {
                remembered: false,
                order,
                name,
                local_path,
                share,
                files: HashMap::new(),
                file_paths: HashMap::new(),
                delete_on_close: HashSet::new(),
                directories: HashMap::new(),
                dir_patterns: HashMap::new(),
            },
        );
    }

    pub fn revoke(&mut self, device: u32) {
        // Drop all handles locally before any asynchronous device-removal announcement.
        self.drives.remove(&device);
    }

    fn drive(&mut self, id: u32) -> Result<&mut Drive, PathJailError> {
        self.drives.get_mut(&id).ok_or(Denied)
    }

    pub fn dispatch(&mut self, request: ServerDriveIoRequest) -> Result<Completion, PathJailError> {
        use ServerDriveIoRequest::*;
        const MAX_IO: usize = 1024 * 1024;
        match request {
            ServerCreateDriveRequest(req) => self
                .open_request(&req)
                .map(|(id, _)| Completion::Opened(id)),
            DeviceReadRequest(req) if req.length as usize <= MAX_IO => {
                let h = req.device_io_request;
                let file = self
                    .drive(h.device_id)?
                    .files
                    .get(&h.file_id)
                    .ok_or(Denied)?;
                let mut data = vec![0; req.length as usize];
                #[cfg(windows)]
                let n = file.seek_read(&mut data, req.offset).map_err(|_| Denied)?;
                #[cfg(unix)]
                let n = file.read_at(&mut data, req.offset).map_err(|_| Denied)?;
                data.truncate(n);
                Ok(Completion::Read(data))
            }
            DeviceWriteRequest(req) if req.write_data.len() <= MAX_IO => {
                let h = req.device_io_request;
                let drive = self.drive(h.device_id)?;
                if drive.share.read_only {
                    return Err(Denied);
                }
                let file = drive.files.get(&h.file_id).ok_or(Denied)?;
                #[cfg(windows)]
                let result = file.seek_write(&req.write_data, req.offset);
                #[cfg(unix)]
                let result = file.write_at(&req.write_data, req.offset);
                result.map(Completion::Written).map_err(|_| Denied)
            }
            DeviceCloseRequest(req) => {
                let h = req.device_io_request;
                let drive = self.drive(h.device_id)?;
                drive.directories.remove(&h.file_id);
                drive.dir_patterns.remove(&h.file_id);
                drive.files.remove(&h.file_id).ok_or(Denied)?;
                let path = drive.file_paths.remove(&h.file_id);
                if drive.delete_on_close.remove(&h.file_id) && !drive.share.read_only {
                    if let Some(rel) = path.filter(|p| !p.is_empty()) {
                        let _ = drive.share.unlink_entry(&rel);
                    }
                }
                Ok(Completion::Closed)
            }
            _ => Err(Denied),
        }
    }
}

#[cfg(test)]
mod tests;
