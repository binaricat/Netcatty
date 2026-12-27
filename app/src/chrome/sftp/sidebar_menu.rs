use super::*;
use crate::chrome::i18n::Messages;
use crate::chrome::sftp::state::{parent_posix_path, FileMenuCommand as Cmd};

pub(super) fn render<V: 'static>(
    tokens: &NetcattyTokens,
    state: &SftpWorkspaceState,
    tab: &SftpTabState,
    popover: &SftpPopover,
    editor_label: &str,
    allow_terminal_paths: bool,
    act: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let SftpPopover::ContextMenu {
        entry_name,
        entry_path,
        ..
    } = popover
    else {
        return div().into_any_element();
    };
    let side = SftpPaneSide::Sidebar;
    let tree = tab.view_mode == SftpViewMode::Tree;
    let background = entry_name.is_empty();
    let target = entry_path.clone().unwrap_or_else(|| {
        if background {
            tab.toolbar_display_path().to_owned()
        } else {
            join_posix_path(tab.toolbar_display_path(), entry_name)
        }
    });
    let parent = parent_posix_path(&target);
    let entry = state
        .raw_entries(&tab.fs_key, &parent)
        .iter()
        .find(|e| &e.name == entry_name);
    let dir = entry.is_some_and(|e| e.is_navigable_dir());
    let local = tab.is_local;
    let mut paths = state.action_paths(side);
    // Opening this menu gives the sidebar keyboard focus. Keep hints scoped
    // to the actual selection, even when an unselected row is the action target.
    let selected = !background && paths.contains(&target);
    let only = selected && paths.len() == 1;
    if !selected {
        paths = vec![target.clone()];
    }
    let create_dir = if background || dir {
        target.clone()
    } else {
        parent.clone()
    };
    let mut rows: Vec<(String, IconName, &str, SftpAction)> = vec![];
    let folder_shortcut = !tree || create_dir == tab.current_path;
    let mut separators = Vec::with_capacity(3);
    let cmd = |command| SftpAction::FileMenu {
        side,
        command,
        target: target.clone(),
    };
    if !background {
        rows.push((
            "open".into(),
            if dir { IconName::Folder } else { IconName::ExternalLink },
            "sftp.context.open",
            if tree && dir {
                SftpAction::ToggleTreeDir {
                    side,
                    dir_path: target.clone(),
                }
            } else if tree {
                SftpAction::ActivateTreePath {
                    side,
                    entry_path: target.clone(),
                }
            } else {
                SftpAction::ActivateEntry {
                    side,
                    name: entry_name.clone(),
                }
            },
        ));
        if dir {
            rows.push((
                "navigate".into(),
                IconName::ArrowRight,
                "sftp.context.navigateTo",
                SftpAction::NavigateTo {
                    side,
                    path: target.clone(),
                },
            ));
        }
        if !local {
            rows.push((
                "external-editor".into(),
                IconName::CodeXml,
                "sftp.context.openInExternalEditor",
                cmd(Cmd::ExternalEditor),
            ));
        }
        if !dir {
            rows.push((
                "open-default".into(),
                IconName::AppWindow,
                "sftp.context.openWithDefault",
                cmd(Cmd::OpenDefault),
            ));
            rows.push((
                "open-with".into(),
                IconName::ExternalLink,
                "sftp.context.openWith",
                cmd(Cmd::OpenWith),
            ));
            if !crate::chrome::editor::is_known_binary_file(entry_name) {
                rows.push((
                    "edit".into(),
                    IconName::Pencil,
                    "sftp.context.edit",
                    cmd(Cmd::Edit),
                ));
            }
        }
        if !dir || !local {
            rows.push((
                "download".into(),
                IconName::Download,
                "sftp.context.download",
                SftpAction::RequestDownloadToLocal {
                    side,
                    paths: state.menu_download_paths(side, &target, &paths),
                },
            ));
        }
        if entry.is_some_and(|e| e.is_archive()) {
            rows.push((
                "extract".into(),
                IconName::Archive,
                "sftp.context.extract",
                SftpAction::ExtractArchive {
                    side,
                    archive_name: target.clone(),
                },
            ));
        }
        if !local {
            rows.push((
                "archive".into(),
                IconName::Archive,
                "sftp.archive.action",
                SftpAction::OpenArchiveCreateModal {
                    side,
                    names: paths.clone(),
                },
            ));
        }
        separators.push(rows.len());
        rows.push((
            "to-other".into(),
            IconName::Copy,
            "sftp.context.copyToOtherPane",
            SftpAction::TransferSelectedToOpposite(side),
        ));
        rows.push((
            "duplicate".into(),
            IconName::CopyPlus,
            "sftp.context.duplicate",
            cmd(Cmd::Duplicate),
        ));
        rows.push((
            "copy-path".into(),
            IconName::ClipboardCopy,
            "sftp.context.copyPath",
            cmd(Cmd::CopyPath),
        ));
        if allow_terminal_paths {
            rows.push((
                "insert-path".into(),
                IconName::SquareTerminal,
                "sftp.context.insertPathToTerminal",
                cmd(Cmd::InsertPath),
            ));
            if dir {
                rows.push((
                    "cd".into(),
                    IconName::Terminal,
                    "sftp.context.cdInTerminal",
                    cmd(Cmd::ChangeTerminalDir),
                ));
            }
        }
        separators.push(rows.len());
        if parent_posix_path(&parent) != parent {
            rows.push((
                "move-parent".into(),
                IconName::ArrowUp,
                "sftp.context.moveToParent",
                cmd(Cmd::MoveToParent),
            ));
        }
        if tree {
            rows.push((
                "move".into(),
                IconName::FolderInput,
                "sftp.context.moveTo",
                SftpAction::OpenMoveCopyModal {
                    side,
                    names: paths.clone(),
                    is_copy: false,
                },
            ));
        }
        rows.push((
            "rename".into(),
            IconName::Pencil,
            "common.rename",
            SftpAction::OpenRenameModal {
                side,
                name: target.clone(),
            },
        ));
        if !local {
            rows.push((
                "permissions".into(),
                IconName::Shield,
                "sftp.context.permissions",
                SftpAction::OpenChmodModal {
                    side,
                    name: target.clone(),
                },
            ));
        }
        rows.push((
            "delete".into(),
            IconName::Trash,
            "action.delete",
            SftpAction::OpenDeleteConfirm {
                side,
                targets: paths,
            },
        ));
        separators.push(rows.len());
    }
    rows.push((
        "refresh".into(),
        IconName::RefreshCw,
        if background { "sftp.context.refresh" } else { "common.refresh" },
        SftpAction::RefreshPane(side),
    ));
    for (folder, id, icon, key) in [
        (
            true,
            "new-folder",
            IconName::FolderPlus,
            "sftp.newFolder",
        ),
        (
            false,
            "new-file",
            IconName::FilePlus,
            "sftp.newFile",
        ),
    ] {
        rows.push((
            id.into(),
            icon,
            key,
            SftpAction::OpenNewEntryModal {
                side,
                is_folder: folder,
                tree_directory: (tree && !background).then(|| create_dir.clone()),
            },
        ));
    }
    if let Some(upload) = crate::chrome::sftp::interactions::upload_menu(tab, entry, &target) {
        rows.push((
            "upload-files".into(),
            IconName::Upload,
            upload.files_label,
            SftpAction::RequestUploadFiles {
                side,
                target_dir: upload.target_dir.clone(),
            },
        ));
        rows.push((
            "upload-folder".into(),
            IconName::Upload,
            upload.folder_label,
            SftpAction::RequestUploadFolder {
                side,
                target_dir: upload.target_dir,
            },
        ));
        if let Some(target) = upload.alternative {
            rows.push(("upload-files-target".into(), IconName::Upload, "sftp.context.uploadFilesToNamedDir",
                SftpAction::RequestUploadFiles { side, target_dir: target.path.clone() }));
            rows.push(("upload-folder-target".into(), IconName::Upload, "sftp.context.uploadFolderToNamedDir",
                SftpAction::RequestUploadFolder { side, target_dir: target.path }));
        }
    }
    if background && allow_terminal_paths {
        separators.push(rows.len());
        rows.push((
            "cd".into(),
            IconName::Terminal,
            "sftp.context.cdInTerminal",
            cmd(Cmd::ChangeTerminalDir),
        ));
    }
    let dismiss = act.clone();
    let dismiss_key = act.clone();
    let messages = Messages::current(cx);
    let mut keyboard = super::FileMenuRows::new(state);
    let mut items = Vec::with_capacity(rows.len() + separators.len());
    for (index, (id, icon, key, action)) in rows.into_iter().enumerate() {
        if separators.contains(&index) {
            items.push(keyboard.separator(tokens));
        }
        let label = if key == "sftp.context.openInExternalEditor" {
            let editor = if editor_label.is_empty() { "Zed" } else { editor_label };
            messages.format(key, &[("editor", editor)])
        } else if let (true, SftpAction::RequestUploadFiles { target_dir, .. } | SftpAction::RequestUploadFolder { target_dir, .. }) =
            (key == "sftp.context.uploadFilesToNamedDir" || key == "sftp.context.uploadFolderToNamedDir", &action)
        {
            let name = netcatty_sftp_core::path::path_leaf(target_dir).unwrap_or(target_dir);
            let name = netcatty_sftp_core::upload_target_name(name);
            messages.format(key, &[("name", &name)])
        } else {
            messages.text(key).to_string()
        };
        let hint = match id.as_str() {
            "open" if only && (tree || dir) => Some("sftp-open"),
            "navigate" if only => Some("sftp-navigate-to"),
            "rename" if only => Some("sftp-rename"),
            "delete" if selected => Some("sftp-delete"),
            "refresh" if background || !tree => Some("sftp-refresh"),
            "new-folder" if folder_shortcut => Some("sftp-new-folder"),
            _ => None,
        };
        let row = super::ctx_menu_item(
            &mut keyboard,
            format!("sp-sftp-ctx-{id}"),
            icon,
            label,
            id == "delete",
            tokens,
            action,
            act.clone(),
            cx,
        );
        items.push(row.children(hint.and_then(|id| super::ctx_menu_hint(tokens, id, true, cx)))
            .into_any_element());
    }
    let panel = div()
        .id("terminal-sftp-context-menu")
        .role(Role::Menu)
        .debug_selector(|| "terminal-sftp-context-menu".into())
        .occlude()
        .min_w(px(128.))
        .flex()
        .flex_col()
        .p(px(4.))
        .rounded(px(RADIUS_MD))
        .border_1()
        .border_color(tokens.border)
        .bg(tokens.popover)
        .text_color(tokens.popover_foreground)
        .shadow(to_ui_tokens(tokens).shadow_md())
        .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
        .on_mouse_down_out(cx.listener(move |v, _, w, c| dismiss(v, SftpAction::ClosePopover, w, c)))
        .children(items)
        .map(|panel| {
            let dismiss = cx.listener(move |v, _: &(), w, c| dismiss_key(v, SftpAction::ClosePopover, w, c));
            keyboard.panel(panel, move |w, c| dismiss(&(), w, c))
        });
    super::FileMenuPopup { position: state.file_menu_position, panel }.into_any_element()
}
