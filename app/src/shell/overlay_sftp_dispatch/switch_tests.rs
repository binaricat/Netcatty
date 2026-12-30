use super::*;
use crate::chrome::sftp::state::{
    SftpPaneSide::{Left, Right},
    SftpSwitchTarget,
};
use crate::shell::ui_test_support::{offline_window, wait};
use netcatty_transport::scp_protocol::{ArchiveCreateOptions, ArchiveCreateResult};
use netcatty_transport::traits::SftpSession;
use netcatty_transport::types::{SftpEntry, TransportError};
use tokio_util::sync::CancellationToken;

struct ClosingSession {
    started: async_channel::Sender<()>,
    release: async_channel::Receiver<()>,
}

#[async_trait::async_trait]
impl SftpSession for ClosingSession {
    async fn close(&self) -> Result<(), TransportError> {
        self.started.send(()).await.unwrap();
        self.release.recv().await.unwrap();
        Ok(())
    }
    async fn list(&self, _: &str) -> Result<Vec<SftpEntry>, TransportError> {
        unreachable!()
    }
    async fn rename(&self, _: &str, _: &str) -> Result<(), TransportError> {
        unreachable!()
    }
    async fn home_dir(&self) -> Result<String, TransportError> {
        unreachable!()
    }
    async fn realpath(&self, _: &str) -> Result<String, TransportError> {
        unreachable!()
    }
    async fn stat(&self, _: &str) -> Result<SftpEntry, TransportError> {
        unreachable!()
    }
    async fn lstat(&self, _: &str) -> Result<SftpEntry, TransportError> {
        unreachable!()
    }
    async fn read_stream(
        &self,
        _: &str,
        _: u64,
        _: async_channel::Sender<bytes::Bytes>,
        _: CancellationToken,
    ) -> Result<u64, TransportError> {
        unreachable!()
    }
    async fn write_stream(
        &self,
        _: &str,
        _: u64,
        _: async_channel::Receiver<bytes::Bytes>,
        _: CancellationToken,
    ) -> Result<u64, TransportError> {
        unreachable!()
    }
    async fn create_empty_file(&self, _: &str, _: bool) -> Result<(), TransportError> {
        unreachable!()
    }
    async fn mkdir(&self, _: &str) -> Result<(), TransportError> {
        unreachable!()
    }
    async fn delete(&self, _: &str, _: bool) -> Result<(), TransportError> {
        unreachable!()
    }
    async fn chmod(&self, _: &str, _: u32) -> Result<(), TransportError> {
        unreachable!()
    }
    async fn create_archive_checked(
        &self,
        _: &ArchiveCreateOptions,
    ) -> Result<ArchiveCreateResult, TransportError> {
        unreachable!()
    }
    async fn extract_archive(&self, _: &str, _: &str) -> Result<(), TransportError> {
        unreachable!()
    }
}

#[::core::prelude::v1::test]
fn switch_after_editor_confirmation_follows_moved_tab_and_waits_for_disconnect() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    let (started, closing) = async_channel::bounded(1);
    let (release, gate) = async_channel::bounded(1);
    let key = "host:switch-owner#test";
    let id = ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.sftp_state.connect_initial_local_if_empty();
            s.sftp_local_loaded = true;
            s.sftp_state.apply(SftpAction::OpenLocalTab(Left));
            let tab = s.sftp_state.left.active_tab_mut().unwrap();
            tab.is_local = false;
            tab.fs_key = key.into();
            let id = tab.id.clone();
            s.sftp_controller.register_session(
                key,
                "original",
                Arc::new(ClosingSession {
                    started,
                    release: gate,
                }),
            );
            s.editor_close_owner = Some(PendingSftpOwnerAction::SwitchTabTarget {
                side: Left,
                tab_id: id.clone(),
                target: SftpSwitchTarget::Local,
            });
            s.sftp_state.apply(SftpAction::MoveTabToOtherSide {
                side: Left,
                tab_id: id.clone(),
            });
            let before = s.sftp_state.left.active_tab().unwrap().listing_request;
            s.continue_editor_owner_close(cx);
            assert!(s.sftp_controller.session(key).is_err());
            assert_eq!(
                s.sftp_state.left.active_tab().unwrap().listing_request,
                before
            );
            id
        })
    });
    wait(&mut ui, "old session closing", |_| {
        closing.try_recv().is_ok()
    });
    ui.read(|cx| {
        let tab = shell.read(cx).sftp_state.right.active_tab().unwrap();
        assert_eq!(tab.id, id);
        assert!(tab.is_local && tab.loading);
    });
    release.try_send(()).unwrap();
    wait(&mut ui, "local listing after disconnect", |ui| {
        ui.read(|cx| {
            let tab = shell.read(cx).sftp_state.right.active_tab().unwrap();
            tab.id == id && tab.is_local && !tab.loading && tab.error.is_none()
        })
    });
}

#[::core::prelude::v1::test]
fn switch_for_closed_owner_never_refreshes_the_surviving_tab() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.sftp_state.connect_initial_local_if_empty();
            s.sftp_local_loaded = true;
            s.sftp_state.apply(SftpAction::OpenLocalTab(Left));
            let id = s.sftp_state.left.active_tab_id.clone();
            s.sftp_state.apply(SftpAction::CloseTab {
                side: Left,
                tab_id: id.clone(),
            });
            s.sftp_state.focused_side = Right;
            let before = s.sftp_state.left.active_tab().unwrap().listing_request;
            s.handle_sftp_action(
                SftpAction::SwitchTabTarget {
                    side: Left,
                    tab_id: id,
                    target: SftpSwitchTarget::Local,
                },
                cx,
            );
            assert_eq!(
                s.sftp_state.left.active_tab().unwrap().listing_request,
                before
            );
            assert_eq!(s.sftp_state.focused_side, Right);
        })
    });
}
