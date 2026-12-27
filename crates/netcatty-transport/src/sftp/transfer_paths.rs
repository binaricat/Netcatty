//! SFTP paths refer to the endpoint's filesystem, independently of the client's OS.

fn drive(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn unc(path: &str) -> bool {
    let mut parts = path.split(['/', '\\']);
    matches!(
        (parts.next(), parts.next(), parts.next(), parts.next()),
        (Some(""), Some(""), Some(server), Some(share)) if !server.is_empty() && !share.is_empty()
    )
}

fn windows(path: &str) -> bool {
    drive(path) || (!path.starts_with("//") && unc(path))
}

/// A server listing supplies a single filename. Check it before constructing any filesystem request.
pub fn check_entry_name(name: &str) -> Result<(), String> {
    if name.is_empty() || matches!(name, "." | "..") || name.contains(['/', '\0']) {
        return Err(format!("Invalid directory entry {name:?}"));
    }
    Ok(())
}

/// Interpret filenames using the source endpoint's separators.
pub fn file_name(path: &str) -> Option<&str> {
    let name = if windows(path) {
        path.rsplit(['/', '\\']).next()?
    } else {
        path.rsplit('/').next()?
    };
    (!name.is_empty()).then_some(name)
}

/// External programs receive a temporary copy, using tempDirBridge's portable filename.
pub fn external_edit_file_name(remote_path: &str) -> String {
    file_name(remote_path)
        .unwrap_or("remote-file")
        .replace(['<', '>', ':', '"', '/', '\\', '|', '?', '*'], "_")
}

/// Join an entry from a directory listing to a target. Only the tree walker can supply multiple components.
pub fn join_transfer_entry(base: &str, name: &str) -> Result<String, String> {
    check_entry_name(name)?;
    join_transfer_target_path(base, name)
}

pub fn join_transfer_target_path(base: &str, relative: &str) -> Result<String, String> {
    let rest = relative.get(2..).unwrap_or_default();
    if relative.starts_with(['/', '\\']) || (drive(relative) && rest.starts_with(['/', '\\'])) {
        return Err(format!("Invalid relative transfer path {relative:?}"));
    }
    let windows_rules = drive(base) || unc(base);
    for name in relative.split('/') {
        check_entry_name(name)?;
        if windows_rules && (name.contains(['\\', ':']) || name.ends_with(['.', ' '])) {
            return Err(format!("Invalid transfer target filename {name:?}"));
        }
    }
    if windows(base) {
        let base = base.replace('/', "\\");
        Ok(format!(
            "{}\\{}",
            base.trim_end_matches('\\'),
            relative.replace('/', "\\")
        ))
    } else {
        Ok(format!("{}/{}", base.trim_end_matches('/'), relative))
    }
}

pub fn normalize_for_compare(path: &str) -> String {
    if windows(path) {
        let lower = path.replace('/', "\\").to_lowercase();
        let unc_root = unc(&lower) && lower[2..].trim_end_matches('\\').split('\\').count() == 2;
        if unc_root || (drive(&lower) && matches!(lower.get(2..), Some("" | "\\"))) {
            return lower;
        }
        lower.trim_end_matches('\\').to_owned()
    } else if path == "/" {
        path.to_owned()
    } else {
        path.trim_end_matches('/').to_owned()
    }
}

pub fn is_descendant(candidate: &str, parent: &str) -> bool {
    let candidate = normalize_for_compare(candidate);
    let parent = normalize_for_compare(parent);
    if parent.is_empty() || parent == candidate {
        return false;
    }
    let sep = if windows(&parent) { '\\' } else { '/' };
    if parent.ends_with(sep) {
        candidate.starts_with(&parent)
    } else {
        candidate
            .strip_prefix(&parent)
            .is_some_and(|tail| tail.starts_with(sep))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transfer_destination_checks_relative_components_before_io() {
        for base in [
            "/tmp/files",
            r"C:\files",
            r"\\server\share",
            "//server/share",
        ] {
            for path in [
                "",
                ".",
                "..",
                "child/../sibling",
                "/abs",
                r"\name",
                "a//b",
                "a/",
                "a\0b",
                "D:/other",
            ] {
                assert!(
                    join_transfer_target_path(base, path).is_err(),
                    "{base:?} {path:?}"
                );
            }
            assert!(join_transfer_entry(base, "parent/child").is_err());
        }
        for base in [r"c:\folder", r"\\server\share", "//server/share"] {
            for name in [r"a\b", "item:stream", "end.", "end "] {
                assert!(
                    join_transfer_target_path(base, name).is_err(),
                    "{base:?} {name:?}"
                );
            }
        }
    }

    #[test]
    fn joins_preserve_names_and_use_endpoint_separators() {
        assert_eq!(
            join_transfer_target_path("/", r"目录/a\b:1. ").unwrap(),
            r"/目录/a\b:1. "
        );
        assert_eq!(
            join_transfer_target_path(r"C:\", "sub/file").unwrap(),
            r"C:\sub\file"
        );
        assert_eq!(
            join_transfer_target_path(r"\\server\share", "sub/file").unwrap(),
            r"\\server\share\sub\file"
        );
        assert_eq!(
            join_transfer_target_path("//server/share/", "sub/file").unwrap(),
            "//server/share/sub/file"
        );
    }

    #[test]
    fn source_names_preserve_posix_backslashes() {
        assert_eq!(file_name(r"/home/a\b"), Some(r"a\b"));
        assert_eq!(file_name(r"//srv/share\logs"), Some(r"share\logs"));
        assert_eq!(file_name(r"\\srv\share\logs"), Some("logs"));
        assert_eq!(file_name("C:/users/notes"), Some("notes"));
    }

    #[test]
    fn external_editor_names_are_portable_but_download_names_stay_literal() {
        let name = r"a\b:note?.txt";
        assert_eq!(
            join_transfer_entry("/out", name).unwrap(),
            format!("/out/{name}")
        );
        assert_eq!(
            external_edit_file_name(&format!("/home/user/{name}")),
            "a_b_note_.txt"
        );
        assert_eq!(external_edit_file_name(r"C:\work\report.txt"), "report.txt");
    }

    #[test]
    fn comparisons_preserve_posix_and_distinguish_windows_paths() {
        assert!(is_descendant(
            r"\\server\SHARE\GrÜn\file",
            r"\\Server\Share\grün"
        ));
        assert!(is_descendant("C:/Some/File", r"c:\"));
        assert!(!is_descendant("/AB/file", "/ab"));
        assert!(!is_descendant("/abacus", "/ab"));
        assert!(!is_descendant("/ab/", "/ab"));
        assert!(!is_descendant("//server/share/file", "//Server/share"));
    }
}
