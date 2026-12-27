use super::*;
use crate::chrome::sftp::state::{BookmarkMenu, SftpPopover};

fn remote(state: &mut SftpWorkspaceState, id: Option<&str>) {
    let tab = state.left.active_tab_mut().unwrap();
    tab.is_local = false;
    tab.host_id = id.map(str::to_owned);
    state.refresh_bookmarks();
}

#[::core::prelude::v1::test]
fn bookmark_unsaved_endpoint_has_no_host_list_but_can_toggle_global() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            remote(&mut s.sftp_state, Some("transient-id"));
            s.handle_sftp_action(SftpAction::ToggleCurrentBookmark(Left), cx);
            assert!(s.sftp_state.left.bookmarks.is_empty());
            s.handle_sftp_action(SftpAction::AddGlobalBookmark(Left), cx);
            remote(&mut s.sftp_state, None);
            assert!(s.sftp_state.left.bookmarks[0].global);
            s.handle_sftp_action(SftpAction::ToggleCurrentBookmark(Left), cx);
            assert!(s.sftp_state.global_bookmarks.is_empty());
        })
    });
    let (_app2, fresh, ui2) = fixture(root.path(), false);
    ui2.read(|cx| assert!(fresh.read(cx).sftp_state.left.bookmarks.is_empty()));
}

#[::core::prelude::v1::test]
fn bookmark_host_scope_merges_after_global_and_persists_only_its_own_edits() {
    use netcatty_domain::models::{Host, SftpBookmark};
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source").to_string_lossy().into_owned();
    let item = |id: &str, path: &str| SftpBookmark {
        id: id.into(),
        label: id.into(),
        path: path.into(),
        global: None,
    };
    let mut vault =
        crate::runtime::vault_runtime::VaultRuntime::open_in_dir(root.path().join("profile"), true)
            .unwrap();
    for (id, list) in [
        (
            "first",
            vec![
                item("one", &source),
                item("two", "/srv"),
                item("three", &source),
                item("four", "/tmp"),
            ],
        ),
        ("second", vec![item("one", "/other")]),
    ] {
        vault
            .upsert_host(Host {
                id: id.into(),
                hostname: format!("{id}.test"),
                label: id.into(),
                username: "ops".into(),
                sftp_bookmarks: Some(list),
                ..Default::default()
            })
            .unwrap();
    }
    drop(vault);
    let labels = |state: &SftpWorkspaceState| {
        state
            .left
            .bookmarks
            .iter()
            .map(|b| b.label.clone())
            .collect::<Vec<_>>()
    };
    let (_app, shell, mut ui) = fixture(root.path(), false);
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.handle_sftp_action(SftpAction::ToggleCurrentBookmark(Left), cx);
            s.handle_sftp_action(SftpAction::AddGlobalBookmark(Left), cx);
            remote(&mut s.sftp_state, Some("first"));
            assert_eq!(
                labels(&s.sftp_state),
                ["source", "one", "two", "three", "four"]
            );
            s.handle_sftp_action(SftpAction::ToggleCurrentBookmark(Left), cx);
            assert_eq!(labels(&s.sftp_state), ["source", "two", "four"]);
            assert!(s.sftp_state.left.bookmarks[0].global);
            let edit = uuid::Uuid::new_v4();
            s.sftp_state
                .apply(SftpAction::TogglePopover(SftpPopover::Bookmarks(Left)));
            s.sftp_state
                .apply(SftpAction::BookmarkMenu(BookmarkMenu::Rename {
                    global: false,
                    id: "two".into(),
                    draft: "two".into(),
                    edit,
                }));
            s.handle_sftp_action(
                SftpAction::RenameBookmark {
                    side: Left,
                    global: false,
                    bookmark_id: "two".into(),
                    label: "  数据  ".into(),
                    edit,
                },
                cx,
            );
            s.handle_sftp_action(
                SftpAction::ReorderBookmark {
                    side: Left,
                    global: false,
                    from_id: "four".into(),
                    to_id: "two".into(),
                },
                cx,
            );
            assert_eq!(labels(&s.sftp_state), ["source", "four", "数据"]);
        })
    });
    let (_app2, fresh, mut ui2) = fixture(root.path(), false);
    ui2.update(|_, cx| {
        fresh.update(cx, |s, _| {
            let state = &mut s.sftp_state;
            assert_eq!(labels(state), ["source", "source"]);
            assert!(state.left.bookmarks[0].global && !state.left.bookmarks[1].global);
            remote(state, Some("second"));
            assert_eq!(labels(state), ["source", "one"]);
            remote(state, Some("first"));
            assert_eq!(labels(state), ["source", "four", "数据"]);
            assert_eq!(state.right.bookmarks.len(), 2);
        })
    });
}
