use super::{
    rdpdr_jail::session::{Access, Session},
    RdpCmd,
};
use parking_lot::Mutex;
use std::sync::Weak;
use tokio::sync::mpsc;

/// A folder picker may outlive the connection. Never look up a replacement by tab ID.
#[derive(Clone)]
pub struct DriveControl {
    pub(super) session: Weak<Mutex<Session>>,
    pub(super) commands: mpsc::Sender<RdpCmd>,
}

impl DriveControl {
    /// Isolated local grants with no network connection. Drop the guard to simulate disconnect.
    #[cfg(feature = "rdp-test")]
    pub fn test_session() -> (Self, impl Sized) {
        let state = std::sync::Arc::new(Mutex::new(Session::default()));
        let (commands, rx) = mpsc::channel(32);
        let control = Self {
            session: std::sync::Arc::downgrade(&state),
            commands,
        };
        (control, (state, rx))
    }

    pub fn folder_count(&self) -> usize {
        self.session
            .upgrade()
            .map_or(0, |s| s.lock().folder_count())
    }

    pub fn folders(&self) -> Vec<super::rdpdr_jail::session::SharedDrive> {
        self.session
            .upgrade()
            .map(|s| s.lock().folders())
            .unwrap_or_default()
    }

    pub fn grant(&self, path: &std::path::Path, read_only: bool) -> Result<u32, &'static str> {
        let state = self.session.upgrade().ok_or("Connection closed")?;
        let mut session = state.lock();
        let access = if read_only {
            Access::ReadOnly
        } else {
            Access::ReadWrite
        };
        if session.contains_path(path) {
            return Err("This folder is already shared");
        }
        let id = session
            .grant(path, access)
            .map_err(|_| "Cannot share this directory")?;
        let name = session
            .drive_name(id)
            .expect("newly granted drive")
            .to_owned();
        if self
            .commands
            .try_send(RdpCmd::Drive(id, Some(name)))
            .is_err()
        {
            session.revoke(id);
            return Err("Drive announcement unavailable");
        }
        Ok(id)
    }

    pub fn set_read_only(&self, id: u32, read_only: bool) -> Result<(), &'static str> {
        let state = self.session.upgrade().ok_or("Connection closed")?;
        let mut session = state.lock();
        // Reserve both messages first. Never keep a writable share live
        // when a requested downgrade cannot be announced.
        let mut slots = match self.commands.try_reserve_many(2) {
            Ok(slots) => slots,
            Err(_) if read_only => {
                let saved = session.remember_folder(id, false);
                session.revoke(id);
                return Err(if saved.is_ok() {
                    "Folder disconnected. Drive announcement unavailable."
                } else {
                    "Folder disconnected. Could not clear the saved folder."
                });
            }
            Err(_) => return Err("Drive announcement unavailable"),
        };
        let mode = if read_only {
            Access::ReadOnly
        } else {
            Access::ReadWrite
        };
        let new_id = match session.change_access(id, mode) {
            Ok(id) => id,
            Err(_) if read_only => {
                // Never retain live write access when persisting a downgrade fails.
                session.revoke(id);
                slots.next().unwrap().send(RdpCmd::Drive(id, None));
                return Err("Folder disconnected. Could not save read-only access.");
            }
            Err(_) => return Err("Cannot change folder access"),
        };
        let name = session
            .drive_name(new_id)
            .expect("newly granted drive")
            .to_owned();
        slots.next().unwrap().send(RdpCmd::Drive(id, None));
        slots
            .next()
            .unwrap()
            .send(RdpCmd::Drive(new_id, Some(name)));
        Ok(())
    }

    pub fn remember(&self, id: u32, enabled: bool) -> Result<(), &'static str> {
        let state = self.session.upgrade().ok_or("Connection closed")?;
        state
            .lock()
            .remember_folder(id, enabled)
            .map_err(|_| "Could not save folder preference")?;
        Ok(())
    }

    pub fn remove(&self, id: u32) -> Result<(), &'static str> {
        let state = self.session.upgrade().ok_or("Connection closed")?;
        let mut session = state.lock();
        let saved = session.remember_folder(id, false);
        session.revoke(id);
        let _ = self.commands.try_send(RdpCmd::Drive(id, None));
        saved.map_err(|_| "Access revoked for this session. Could not clear the saved folder.")
    }

    #[cfg(feature = "rdp-test")]
    pub fn use_test_profile(&self, root: &std::path::Path) {
        use super::rdpdr_jail::session::DriveProfile;
        let cfg = crate::types::RdpConfig {
            username: "fixture".into(),
            ..Default::default()
        };
        let profile = DriveProfile::for_host(root, "fixture", "rdp.invalid", &cfg).unwrap();
        self.session
            .upgrade()
            .unwrap()
            .lock()
            .restore_folders(profile, [7; 32]);
    }
}

#[test]
fn rdpdr_control_is_one_connection_only() {
    use std::sync::Arc;
    let state = Arc::new(Mutex::new(Session::default()));
    let (commands, mut rx) = mpsc::channel(1);
    let control = DriveControl {
        session: Arc::downgrade(&state),
        commands,
    };
    let tmp = tempfile::tempdir().unwrap();
    let id = control.grant(tmp.path(), true).unwrap();
    assert!(control.grant(tmp.path(), false).is_err());
    assert_eq!(control.folders()[0].name, "NCRO");
    assert!(control.set_read_only(id, false).is_err());
    assert!(control.folders()[0].read_only);
    control.remove(id).unwrap();
    assert!(control.folders().is_empty());
    assert!(matches!(rx.try_recv(),Ok(RdpCmd::Drive(i,Some(name))) if i==id && name=="NCRO"));
    drop(state);
    assert!(control.grant(tmp.path(), false).is_err());
}

#[test]
fn rdpdr_control_supports_multiple_folders_of_one_kind_and_rejects_duplicates() {
    use std::sync::Arc;
    let state = Arc::new(Mutex::new(Session::default()));
    let (commands, mut rx) = mpsc::channel(8);
    let control = DriveControl {
        session: Arc::downgrade(&state),
        commands,
    };
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let first = control.grant(a.path(), true).unwrap();
    let second = control.grant(b.path(), true).unwrap();
    assert!(control.grant(a.path(), false).is_err());
    assert!(control.grant(b.path().join(".").as_path(), true).is_err());
    let rows = control.folders();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].path, a.path());
    assert_eq!(rows[1].name, "NCRO2");
    assert_eq!(rows[1].path, b.path());
    assert_eq!(rows[1].id, second);
    assert!(rows.iter().all(|r| r.read_only));
    let name = |cmd| match cmd {
        RdpCmd::Drive(_, Some(name)) => name,
        _ => panic!("expected drive"),
    };
    assert_ne!(name(rx.try_recv().unwrap()), name(rx.try_recv().unwrap()));
    control.remove(first).unwrap();
    assert!(matches!(rx.try_recv(),Ok(RdpCmd::Drive(id,None)) if id==first));
    assert_eq!(control.folder_count(), 1);
    assert_eq!(control.folders()[0].id, second);
    control.remove(second).unwrap();
    assert!(control.folders().is_empty());
}

#[test]
fn rdpdr_permission_change_preserves_order_and_replaces_device() {
    use std::sync::Arc;
    let state = Arc::new(Mutex::new(Session::default()));
    let (commands, mut rx) = mpsc::channel(8);
    let control = DriveControl {
        session: Arc::downgrade(&state),
        commands,
    };
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let first = control.grant(a.path(), true).unwrap();
    let second = control.grant(b.path(), true).unwrap();
    rx.try_recv().unwrap();
    rx.try_recv().unwrap();
    control.set_read_only(first, false).unwrap();
    let rows = control.folders();
    assert_eq!(rows[0].path, a.path());
    assert!(!rows[0].read_only);
    assert_ne!(rows[0].id, first);
    assert_eq!(rows[1].id, second);
    assert!(matches!(rx.try_recv(),Ok(RdpCmd::Drive(id,None)) if id==first));
    assert!(
        matches!(rx.try_recv(),Ok(RdpCmd::Drive(id,Some(name))) if id==rows[0].id && name=="NCRW")
    );
    assert!(control.set_read_only(first, true).is_err());
    control.set_read_only(rows[0].id, true).unwrap();
    assert!(control.folders().iter().all(|r| r.read_only));
}

#[test]
fn rdpdr_failed_persistence_revokes_live_write_access_on_downgrade() {
    use super::rdpdr_jail::session::DriveProfile;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    let target = dir.join("empty");
    std::fs::create_dir(&target).unwrap();
    let cfg = crate::types::RdpConfig {
        username: "fixture".into(),
        ..Default::default()
    };
    let profile = DriveProfile::for_host(&dir, "id", "host", &cfg).unwrap();
    let state = std::sync::Arc::new(Mutex::new(Session::default()));
    state.lock().restore_folders(profile, [2; 32]);
    let (commands, _rx) = mpsc::channel(8);
    let control = DriveControl {
        session: std::sync::Arc::downgrade(&state),
        commands,
    };
    let id = control.grant(&target, false).unwrap();
    control.remember(id, true).unwrap();
    let file = std::fs::read_dir(dir.join("rdp-folder-grants"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    std::fs::write(file, b"{").unwrap();
    assert!(control.set_read_only(id, true).is_err());
    assert!(control.folders().is_empty());
}

#[test]
fn rdpdr_saturated_channel_does_not_keep_writable_mount_after_downgrade() {
    let state = std::sync::Arc::new(Mutex::new(Session::default()));
    let (commands, _rx) = mpsc::channel(2);
    let control = DriveControl {
        session: std::sync::Arc::downgrade(&state),
        commands,
    };
    let tmp = tempfile::tempdir().unwrap();
    let id = control.grant(tmp.path(), false).unwrap();
    assert!(control.set_read_only(id, true).is_err());
    assert!(control.folders().is_empty());
}
