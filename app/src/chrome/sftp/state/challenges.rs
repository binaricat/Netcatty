//! A connection may change sides while its SSH handshake is waiting for input.
//! The UUID identifies an attempt, not the host, the original pane, or a
//! particular round of authentication.
use super::*;
use crate::chrome::sftp::credentials;
use netcatty_transport::types::HostKeyDecision;
use uuid::Uuid;

#[derive(Clone, Debug)]
pub(in crate::chrome::sftp) struct Challenge<T> {
    pub(in crate::chrome::sftp) modal: SftpModalState,
    pub(in crate::chrome::sftp) reply: T,
    pub(in crate::chrome::sftp) connection: Option<Uuid>,
}

impl SftpWorkspaceState {
    pub fn request_host_key(
        &mut self,
        modal: SftpModalState,
        reply: async_channel::Sender<HostKeyDecision>,
    ) {
        self.request_connection_host_key(None, modal, reply);
    }

    pub(crate) fn request_connection_host_key(
        &mut self,
        connection: Option<Uuid>,
        modal: SftpModalState,
        reply: async_channel::Sender<HostKeyDecision>,
    ) {
        self.host_key_prompts.push_back(Challenge {
            modal,
            reply,
            connection,
        });
        self.sync_connection_challenges();
    }

    pub(crate) fn sync_connection_challenges(&mut self) {
        if self.host_key_prompts.is_empty() && self.credential_prompts.is_empty() {
            return;
        }
        let panes = [&self.left, &self.right];
        let current = |connection: Option<Uuid>, modal: &mut SftpModalState| {
            // Host probes, port forwards and standalone transport calls do not
            // belong to a dual-pane tab. Their reply channel controls lifetime.
            let Some(request) = connection else {
                return true;
            };
            let (side, host) = match modal {
                SftpModalState::Credentials { side, host_id, .. }
                | SftpModalState::HostKeyVerification { side, host_id, .. } => (side, host_id),
                _ => return false,
            };
            for pane in panes {
                if pane.tabs.iter().any(|tab| {
                    tab.connect_request == Some(request)
                        && tab.connection_status == ConnectionStatus::Connecting
                        && tab.host_id.as_deref() == Some(host.as_str())
                        && tab
                            .connect_cancel
                            .as_ref()
                            .is_some_and(|c| !c.is_cancelled())
                }) {
                    *side = pane.side;
                    return true;
                }
            }
            false
        };
        self.host_key_prompts.retain_mut(|pending| {
            if pending.reply.is_closed() {
                return false;
            }
            if current(pending.connection, &mut pending.modal) {
                return true;
            }
            let _ = pending.reply.try_send(HostKeyDecision::Reject);
            false
        });
        self.credential_prompts.retain_mut(|pending| {
            if credentials::closed(&pending.reply) {
                return false;
            }
            if current(pending.connection, &mut pending.modal) {
                return true;
            }
            credentials::answer(pending.reply.clone(), credentials::Answers(None));
            false
        });
    }
}
