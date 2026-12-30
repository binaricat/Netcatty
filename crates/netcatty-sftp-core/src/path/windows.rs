//! Pane path syntax follows the endpoint, not the Rust build host.
//! A POSIX filename may contain a literal backslash.
fn drive(path: &str) -> bool {
    let b = path.as_bytes();
    b.len() >= 2
        && b[0].is_ascii_alphabetic()
        && b[1] == b':'
        && (b.len() == 2 || matches!(b[2], b'/' | b'\\'))
}
fn unc_parts(path: &str) -> Option<(&str, &str)> {
    let mut parts = path.strip_prefix(r"\\")?.split(['/', '\\']);
    let (host, share) = (parts.next()?, parts.next()?);
    let valid = |name: &str| !matches!(name, "" | "." | ".." | "?") && !name.contains([':', '\0']);
    (valid(host) && valid(share)).then_some((host, share))
}

pub fn windows_path(path: &str) -> bool {
    drive(path) || unc_parts(path).is_some()
}

/// Only promote an ambiguous //share when the pane already has Windows syntax.
pub fn pane_path(input: &str, current: &str, home: &str) -> String {
    if input.starts_with("//") && (windows_path(current) || windows_path(home)) {
        let unc = input.replace('/', r"\");
        if unc_parts(&unc).is_some() {
            return super::absolute_sftp_path(&unc);
        }
    }
    super::absolute_sftp_path(input)
}

/// A name from a POSIX listing must not become an absolute Windows path.
pub fn absolute_entry(base: &str, value: &str) -> bool {
    value.starts_with('/') || (windows_path(base) && windows_path(value))
}

pub fn path_separator(path: &str) -> char {
    if windows_path(path) {
        '\\'
    } else {
        '/'
    }
}

pub fn path_leaf(path: &str) -> Option<&str> {
    if windows_path(path) {
        if path.trim_end_matches(['/', '\\']).len() <= pane_root(path).trim_end_matches('\\').len()
        {
            return None;
        }
        path.rsplit(['/', '\\']).next()
    } else {
        path.rsplit('/').next()
    }
}

pub fn pane_root(path: &str) -> String {
    if drive(path) {
        let drive = &path[..2];
        format!("{drive}\\")
    } else if let Some((host, share)) = unc_parts(path) {
        format!(r"\\{host}\{share}")
    } else {
        "/".into()
    }
}

pub(super) fn normalize(path: &str) -> Option<String> {
    if !windows_path(path) {
        return None;
    }
    let mut root = pane_root(path);
    let drive = drive(path);
    let prefix = if drive { 2 } else { root.len() };
    for part in path[prefix..]
        .split(['/', '\\'])
        .filter(|part| !matches!(*part, "" | "."))
    {
        if !root.ends_with('\\') {
            root.push('\\');
        }
        root.push_str(part);
    }
    if drive && root.len() == 3 {
        root.make_ascii_uppercase();
    }
    Some(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::path::{
        absolute_sftp_path, breadcrumb_segments, download_names_collide, join_posix_path,
        parent_posix_path,
    };

    #[test]
    fn drive_letter_and_share_roots_stay_atomic() {
        assert_eq!(absolute_sftp_path("c:/"), r"C:\");
        assert_eq!(absolute_sftp_path("D:"), r"D:\");
        assert_eq!(pane_root("D:/Users"), r"D:\");
        for root in [
            r"C:\",
            r"\\wsl.localhost\Ubuntu-22.04",
            r"\\wsl$\Ubuntu-22.04",
            r"\\主机\共享",
        ] {
            assert_eq!(parent_posix_path(root), root);
            assert_eq!(path_leaf(root), None);
            let folder = join_posix_path(root, "Alice");
            assert_eq!(parent_posix_path(&folder), root);
            let file = join_posix_path(&folder, "文档.txt");
            assert_eq!(path_leaf(&file), Some("文档.txt"));
            let parts = breadcrumb_segments(&file);
            assert_eq!(
                parts,
                vec![
                    (root.trim_end_matches('\\').to_string(), root.to_owned()),
                    ("Alice".to_owned(), folder),
                    ("文档.txt".to_owned(), file)
                ]
            );
        }
        assert!(download_names_collide(&[
            r"C:\工作\Report.TXT".into(),
            r"\\local\share\report.txt".into()
        ]));
    }

    #[test]
    fn only_windows_panes_interpret_ambiguous_share_prefixes() {
        let share = "//server/share/logs ";
        for (current, home) in [
            (r"D:\Users", ""),
            ("/tmp", r"\\host\share"),
            ("E:/work", "/home/me"),
        ] {
            assert_eq!(pane_path(share, current, home), r"\\server\share\logs ");
        }
        #[cfg(not(windows))]
        assert_eq!(pane_path(share, "/srv", "/home"), share);
        assert_eq!(path_leaf(r"/srv/a\b"), Some(r"a\b"));
        assert_eq!(parent_posix_path(r"/srv/a\b"), "/srv");
        assert!(!absolute_entry("/srv", r"C:\work"));
        assert!(absolute_entry("D:/", r"C:\work"));
        assert_eq!(join_posix_path("/srv", r"C:\work"), r"/srv/C:\work");
        assert_eq!(absolute_sftp_path("/C:/Users"), "/C:/Users");
        assert!(!windows_path(r"\\?\C:\etc"));
        assert!(!windows_path(r"\\.\pipe"));
        assert!(!windows_path(r"\\host"));
    }
}
