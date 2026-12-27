use super::*;
use crate::chrome::sftp::state::SftpTabState;

impl NetcattyShell {
    pub(in crate::shell) fn sidebar_encoding_busy(&self, tab: &SftpTabState, cx: &App) -> bool {
        let Some(listing) = self.sidebar_files.tabs.get(&tab.id) else {
            return true;
        };
        // File pickers and preflight own paths even before a transfer appears
        // in the queue. Never reinterpret a pending operation's filenames.
        !listing.attached
            || self.sidebar_files.active.as_ref() != Some(&tab.id)
            || self.sidebar_terminal_id(cx).as_ref() != Some(&tab.id)
            || tab.fs_key != listing.key
            || tab.current_path != listing.folder
            || Arc::strong_count(&listing.operations) > 1
            || self.sidebar_follow_busy(&tab.id)
            || !self
                .workspace_controller
                .sessions
                .get_script_output_buffer(&tab.id)
                .is_some_and(|live| Weak::ptr_eq(&listing.attempt, &Arc::downgrade(&live)))
    }

    pub(in crate::shell) fn sidebar_encoding_changed(&mut self) {
        let Some(tab) = self.sftp_state.sidebar.active_tab() else {
            return;
        };
        let Some(listing) = self.sidebar_files.tabs.get_mut(&tab.id) else {
            return;
        };
        // Switching codecs publishes a new wrapper over this same channel.
        if let Ok(channel) = self.sftp_controller.session(&listing.key) {
            listing.remote_channel = Some(Arc::downgrade(&channel));
        }
        // The transport already translated these paths through their original
        // wire bytes. Retire stale rows even when the subsequent relist fails.
        listing.home_dir = Some(tab.home_path.clone());
        listing.apply_entries(&tab.current_path, &Arc::default(), tab.show_hidden);
        self.display_sidebar_file_state();
    }
}
