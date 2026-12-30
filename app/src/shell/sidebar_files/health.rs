use super::*;
use crate::chrome::sftp::state::ConnectionStatus;

impl NetcattyShell {
    /// Moving focus during a listing must not start another handshake. A
    /// surviving registry entry alone does not establish which browser owns it.
    pub(super) fn sidebar_channel_ready(&self, id: &str, listing: &Listing) -> bool {
        if !listing.attached || listing.parked {
            return false;
        }
        if listing.key == LOCAL_FS_KEY {
            return true;
        }
        listing.remote_channel.is_some()
            && listing.selected_endpoint.host_id == listing.host_id
            && self.sftp_state.sidebar.tabs.iter().any(|browser| {
                browser.id == id
                    && transfer_target::exact_remote_browser(
                        browser,
                        &listing.host_id,
                        &listing.key,
                    )
            })
            && listing.has_current_channel(&self.sftp_controller)
    }

    /// Invalidate outstanding replies, but keep the last confirmed directory
    /// and the writer's original source. Refresh can explicitly retry an open.
    pub(super) fn detach_sidebar_channel(&mut self, id: &str, cx: &App) {
        self.retain_sidebar_editor(id);
        let Some(tab) = self.sidebar_files.tabs.get_mut(id) else {
            return;
        };
        tab.attached = false;
        tab.request = uuid::Uuid::new_v4();
        tab.pending_follow_probe = None;
        tab.pending_live_target = None;
        tab.follow_loading = false;
        tab.follow_sync_generation = tab.follow_sync_generation.wrapping_add(1);
        let key = tab.key.clone();
        let channel = tab.remote_channel.take();
        if let Some(browser) = self
            .sftp_state
            .sidebar
            .tabs
            .iter_mut()
            .find(|browser| browser.id == id && browser.fs_key == key && !browser.is_local)
        {
            browser.restore_directory();
            browser.loading = false;
            browser.reconnecting = false;
            browser.connection_status = ConnectionStatus::Failed;
        }
        self.retire_sidebar_endpoint(&key, channel, cx);
    }
}
