//! Keep the first interactive file browser render off the panel's opening frame.
use super::*;
use std::cell::Cell;
use std::rc::Rc;

#[derive(Default)]
pub(super) struct FilePanelMounts(HashMap<String, Rc<Cell<bool>>>);

impl NetcattyShell {
    pub(super) fn sync_file_panel_mounts(&mut self, cx: &App) {
        let panel = &self.side_panel_state;
        let workspace = &self.workspace_controller;
        let files = &mut self.sidebar_files;
        // The portal belongs to the outer tab, even when focus moves between
        // splits or a file operation keeps a closed browser alive.
        files.mounts.0.retain(|owner, _| {
            panel.tab_open_tools.contains_key(owner)
                || files.tabs.keys().any(|id| {
                    workspace.workspace_for_session(id, cx).unwrap_or(id) == owner
                })
        });
        if panel.open && panel.has_tool(SidePanelTool::Sftp) {
            files.mounts.0.entry(panel.active_tab_id.clone()).or_default();
        }
    }

    pub(super) fn file_panel_placeholder(
        &self,
        tokens: &crate::theme::NetcattyTokens,
    ) -> Option<AnyElement> {
        let painted = self.sidebar_files.mounts.0.get(&self.side_panel_state.active_tab_id)?;
        if painted.get() {
            return None;
        }
        let painted = Rc::clone(painted);
        Some(div()
            .debug_selector(|| "sp-sftp-loading".into())
            .relative()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(tokens.background)
            .text_size(px(12.))
            .text_color(tokens.muted_foreground)
            .child("Loading…")
            // Mark this mount only after painting, never during layout. Closing
            // it drops this handle, so a pending frame cannot arm a new mount.
            .child(gpui_kit::canvas(|_, _, _| (), move |_, _, window, _| {
                if !painted.replace(true) {
                    window.request_animation_frame();
                }
            }).absolute().inset_0())
            .into_any_element())
    }
}
