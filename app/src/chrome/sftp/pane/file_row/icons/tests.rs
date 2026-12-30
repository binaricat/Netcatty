use super::{IconName, NetcattyTokens, SftpEntryKind, SftpFileEntry, entry_icon, rgb};

fn file(name: &str) -> SftpFileEntry {
    SftpFileEntry {
        name: name.to_owned(),
        kind: SftpEntryKind::File,
        size: 0,
        hidden: false,
        modified_ts: 0,
        modified_label: String::new(),
        mode: 0,
        owner: String::new(),
        group: String::new(),
        symlink_target: None,
        symlink_is_dir: false,
    }
}

#[test]
fn explicit_extension_colors_survive_selection_and_tree_switches() {
    for (name, icon, color) in [
        ("x.PDF", IconName::FileText, 0xfb2c36),
        ("x.xlsX", IconName::FileSpreadsheet, 0x00c950),
        ("slides.odp", IconName::FileType, 0xff6900),
        ("index.cjs", IconName::FileCode, 0xf0b100),
        ("x.cmd", IconName::Terminal, 0x05df72),
        ("x.xhtml", IconName::Globe, 0xff6900),
        ("x.yaml", IconName::Settings, 0xfb64b6),
        (".env", IconName::Lock, 0xf0b100),
        ("test.sqlite", IconName::Database, 0x51a2ff),
        ("x.HEIF", IconName::FileImage, 0xc27aff),
        ("x.mkv", IconName::FilePlay, 0xf6339a),
        ("x.opus", IconName::FileHeadphone, 0x05df72),
        ("x.tar.XZ", IconName::FileArchive, 0xfe9a00),
        ("x.iso", IconName::FileArchive, 0xfe9a00),
        ("x.so", IconName::File, 0x6a7282),
        ("x.apk", IconName::File, 0xff6467),
        ("x.ppk", IconName::Key, 0xfdc700),
    ] {
        for tree in [true, false] {
            for selected in [true, false] {
                assert_eq!(
                    entry_icon(&file(name), tree, false, selected, &NetcattyTokens::snow()),
                    (icon, rgb(color).into()),
                    "{name} tree={tree} selected={selected}"
                );
            }
        }
    }
}

#[test]
fn fallback_inherits_the_row_while_text_files_keep_the_muted_color() {
    for tokens in [NetcattyTokens::snow(), NetcattyTokens::midnight()] {
        for name in ["README", "env", "missing.", "a.rs.unknown"] {
            let entry = file(name);
            for (tree, selected, color) in [
                (false, false, tokens.muted_foreground),
                (true, false, tokens.foreground),
                (true, true, tokens.accent_foreground),
                (false, true, tokens.accent_foreground),
            ] {
                assert_eq!(
                    entry_icon(&entry, tree, false, selected, &tokens),
                    (IconName::FileCode, color)
                );
            }
        }
        assert_eq!(
            entry_icon(&file("x.txt"), false, false, true, &tokens),
            (IconName::FileText, tokens.muted_foreground)
        );
    }
}

#[test]
fn file_links_override_extensions_and_directory_links_follow_folders() {
    let tokens = NetcattyTokens::midnight();
    let mut entry = file("shortcut.pdf");
    entry.kind = SftpEntryKind::Symlink;
    for tree in [true, false] {
        assert_eq!(
            entry_icon(&entry, tree, false, true, &tokens),
            (IconName::ExternalLink, rgb(0x00b8db).into())
        );
    }
    entry.symlink_is_dir = true;
    for kind in [SftpEntryKind::Symlink, SftpEntryKind::Directory] {
        entry.kind = kind;
        assert_eq!(
            entry_icon(&entry, false, false, false, &tokens),
            (IconName::Folder, tokens.primary)
        );
        assert_eq!(
            entry_icon(&entry, false, false, true, &tokens),
            (IconName::Folder, tokens.accent_foreground)
        );
        for (expanded, icon) in [(false, IconName::Folder), (true, IconName::FolderOpen)] {
            assert_eq!(
                entry_icon(&entry, true, expanded, true, &tokens),
                (icon, rgb(0xf0b100).into())
            );
        }
    }
}
