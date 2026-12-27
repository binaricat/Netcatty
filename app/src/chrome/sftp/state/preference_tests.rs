use super::*;

#[test]
fn sftp_hidden_files_default_only_applies_to_new_tabs() {
    for (side, default) in [(SftpPaneSide::Left, true), (SftpPaneSide::Right, false)] {
        let mut state = SftpWorkspaceState::with_hidden_files(default);
        state.apply(SftpAction::OpenLocalTab(side));
        let tab_id = state.pane(side).active_tab_id.clone();
        assert_eq!(state.pane(side).active_tab().unwrap().show_hidden, default);

        state.apply(SftpAction::ToggleHiddenFiles(side));
        state.apply(SftpAction::DisconnectTab {
            side,
            tab_id: tab_id.clone(),
        });
        let empty = state.pane(side).active_tab().unwrap();
        assert!(empty.is_disconnected_placeholder());
        assert_eq!(empty.show_hidden, !default);
        state.apply(SftpAction::SwitchTabTarget {
            side,
            tab_id: tab_id.clone(),
            target: SftpSwitchTarget::Local,
        });
        let restored = state.pane(side).active_tab().unwrap();
        assert_eq!(restored.id, tab_id);
        assert_eq!(restored.show_hidden, !default);

        state.apply(SftpAction::AddEmptyTab(side));
        assert_eq!(state.pane(side).active_tab().unwrap().show_hidden, default);
        state.apply(SftpAction::SelectTab { side, tab_id });
        assert_eq!(state.pane(side).active_tab().unwrap().show_hidden, !default);
    }
}
