use super::*;
use crate::chrome::sftp::state::MutationSession;
use netcatty_transport::traits::SftpSession;

pub(in crate::shell) use crate::runtime::sftp_runtime::mutation_session_lost as session_lost;

impl NetcattyShell {
    pub(in crate::shell) fn dismiss_disconnected_mutation(&mut self, cx: &mut Context<Self>) {
        self.sftp_state.active_modal = None;
        let message = crate::chrome::i18n::Messages::current(cx).text("sftp.error.sessionLost");
        toast_error(message.to_owned(), None);
        cx.notify();
    }

    pub(super) fn bind_mutation_session(&mut self) {
        let (binding, key) = match self.sftp_state.active_modal.as_mut() {
            Some(SftpModalState::DeleteConfirm {
                session, fs_key, ..
            }) => (session, &*fs_key),
            Some(
                SftpModalState::NewEntry {
                    session, mutation, ..
                }
                | SftpModalState::Rename {
                    session, mutation, ..
                },
            ) => (session, &mutation.fs_key),
            _ => return,
        };
        if binding.is_none() {
            *binding = self
                .sftp_controller
                .session(key)
                .ok()
                .map(|live| MutationSession(Arc::downgrade(&live)));
        }
    }

    pub(in crate::shell) fn mutation_session(
        &mut self,
        side: SftpPaneSide,
        tab_id: &str,
        key: &str,
        session: Option<MutationSession>,
    ) -> Option<Arc<dyn SftpSession>> {
        let bound = session?.0.upgrade()?;
        if self
            .sftp_controller
            .session(key)
            .is_ok_and(|live| Arc::ptr_eq(&live, &bound))
            && self
                .sftp_state
                .request_tab_mut(side, tab_id)
                .is_some_and(|t| t.fs_key == key)
        {
            Some(bound)
        } else {
            None
        }
    }
}
