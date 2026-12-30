mod breadcrumb;
pub use breadcrumb::{breadcrumb_segments, BreadcrumbPath};
mod windows;
pub use windows::{absolute_entry, pane_path, pane_root, path_leaf, path_separator, windows_path};

/// Build the absolute address used for filesystem requests and listing cache keys.
/// The filesystem must evaluate parent components after traversing any preceding symlink.
pub fn absolute_sftp_path(path: &str) -> String {
    if let Some(path) = windows::normalize(path) { return path; }
    // A POSIX pane preserves exactly two initial slashes (Electron utils.ts).
    // Never promote a pasted path to a network share on a Windows local pane.
    let mut absolute = String::new();
    if !cfg!(windows) && path.starts_with("//") && !path.starts_with("///") {
        absolute.push('/');
    }
    for component in path.split('/').filter(|component| !matches!(*component, "" | ".")) {
        absolute.push('/');
        absolute.push_str(component);
    }
    if absolute.is_empty() { absolute.push('/'); }
    absolute
}

/// Comparison only, after resolving filesystem aliases. Never pass this
/// shortened spelling to a filesystem operation or use it as a cache key.
pub fn resolved_paste_key(path: &str) -> String {
    let path = absolute_sftp_path(path);
    let sep = path_separator(&path);
    let mut root = pane_root(&path);
    let mut parts = Vec::new();
    for part in path[root.len()..].split(sep) {
        match part {
            "" | "." => {}
            ".." => { parts.pop(); }
            _ => parts.push(part),
        }
    }
    if !root.ends_with(sep) {
        root.push(sep);
    }
    root.push_str(&parts.join(&sep.to_string()));
    if sep == '\\' { root.to_lowercase() } else { root }
}

/// Join an entry name using the base directory’s endpoint syntax.
pub fn join_posix_path(base: &str, name: &str) -> String {
    let clean_base = absolute_sftp_path(base);
    if windows_path(&clean_base) {
        let base = clean_base.trim_end_matches('\\');
        let tail = name.trim_start_matches(['/', '\\']);
        return absolute_sftp_path(&format!(r"{base}\{tail}"));
    }
    let clean_name = name.trim_start_matches('/');
    if clean_base == "/" {
        absolute_sftp_path(&format!("/{clean_name}"))
    } else {
        absolute_sftp_path(&format!("{clean_base}/{clean_name}"))
    }
}

/// Return the parent, stopping at a POSIX, drive or share root.
pub fn parent_posix_path(path: &str) -> String {
    let normalized = absolute_sftp_path(path);
    if windows_path(&normalized) {
        let root = pane_root(&normalized);
        return match normalized.rsplit_once('\\') {
            Some((parent, _)) if parent.len() > root.len() => parent.to_owned(),
            _ => root,
        };
    }
    if normalized == "/" {
        return "/".to_string();
    }
    match normalized.rfind('/') {
        Some(0) | None => "/".to_string(),
        Some(idx) => normalized[..idx].to_string(),
    }
}

fn split_extension(name: &str, directory: bool) -> (&str, &str) {
    let extension = name.rfind('.').filter(|&i| i > 0 && !directory);
    name.split_at(extension.unwrap_or(name.len()))
}

pub fn compute_conflict_rename(name: &str, existing: &[String]) -> String {
    if !existing.iter().any(|e| e == name) {
        return name.to_string();
    }
    let (stem, ext) = split_extension(name, false);
    for n in 1..=999 {
        let candidate = format!("{stem} ({n}){ext}");
        if !existing.contains(&candidate) {
            return candidate;
        }
    }
    format!("{stem}-copy{ext}")
}

/// Electron transferConflictOps.ts preserves the last extension only on files.
pub fn duplicate_transfer_candidate(name: &str, directory: bool, index: u64) -> String {
    let (base, extension) = split_extension(name, directory);
    if index == 1 {
        format!("{base} (copy){extension}")
    } else {
        format!("{base} (copy {index}){extension}")
    }
}

pub fn duplicate_transfer_name(name: &str, directory: bool, existing: &[String]) -> String {
    for index in 1u64.. {
        let candidate = duplicate_transfer_candidate(name, directory, index);
        if !existing.contains(&candidate) {
            return candidate;
        }
    }
    unreachable!()
}

/// A shared download directory cannot distinguish these basenames reliably
/// on a case-insensitive or Unicode-normalizing local filesystem. Match the
/// Electron picker rule without rewriting the original remote paths.
pub fn download_names_collide(paths: &[String]) -> bool {
    let nfc = icu_normalizer::ComposingNormalizer::new_nfc();
    let mut names = std::collections::HashSet::new();
    paths.iter().any(|path| {
        let name = path_leaf(path).unwrap_or_default();
        !names.insert(nfc.normalize(name).to_lowercase())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paste_comparison_collapses_aliases_without_changing_transfer_addresses() {
        for (path, key) in [
            ("//home//user/docs/../.", "/home/user"),
            ("/a/../../b", "/b"),
            (r"/A/B\C", r"/A/B\C"),
            (r"C:/Users//me/./docs/sub/../docs", r"c:\users\me\docs\docs"),
            (r"C:\..\..", r"c:\"),
            (r"\\Server\Share\docs\..", r"\\server\share\"),
            (r"\\server\share\..\docs", r"\\server\share\docs"),
        ] {
            assert_eq!(resolved_paste_key(path), key);
        }
        assert_ne!(resolved_paste_key(r"\\server\share\docs"), resolved_paste_key(r"\\server\sharedocs"));
        assert_eq!(absolute_sftp_path("/link/../docs"), "/link/../docs");
    }

    #[cfg(not(windows))]
    #[test]
    fn posix_double_slash_stays_in_breadcrumbs_parent_and_cache_keys() {
        let path = "//srv/share/logs";
        assert_eq!(absolute_sftp_path(path), path);
        assert_eq!(parent_posix_path(path), "//srv/share");
        assert_eq!(parent_posix_path("//srv"), "/");
        assert_eq!(parent_posix_path("//"), "/");
        assert_eq!(join_posix_path("//srv/share", "logs"), path);
        assert_eq!(breadcrumb_segments(path)[1].1, "//srv");
        assert_eq!(breadcrumb_segments(path)[2].1, "//srv/share");
        assert_eq!(breadcrumb_segments(path)[3].1, path);
        assert_eq!(absolute_sftp_path("///srv/share"), "/srv/share");
        assert_eq!(absolute_sftp_path(r"//srv/share\logs "), r"//srv/share\logs ");
        assert_eq!(absolute_sftp_path("//srv/share/link/../a"), "//srv/share/link/../a");
    }

    #[test]
    fn conflict_numbers_only_taken_names_and_preserves_the_last_extension() {
        assert_eq!(compute_conflict_rename("a.tar.gz", &[]), "a.tar.gz");
        let taken = ["a.tar.gz".into(), "a.tar (1).gz".into()];
        assert_eq!(compute_conflict_rename("a.tar.gz", &taken), "a.tar (2).gz");
        assert_eq!(compute_conflict_rename(".env", &[".env".into()]), ".env (1)");
        let mut full = vec!["a.txt".into()];
        full.extend((1..=999).map(|n| format!("a ({n}).txt")));
        assert_eq!(compute_conflict_rename("a.txt", &full), "a-copy.txt");
    }

    #[test]
    fn duplicate_always_marks_copies_and_keeps_dotted_directories_whole() {
        assert_eq!(duplicate_transfer_name(".env", false, &[]), ".env (copy)");
        assert_eq!(duplicate_transfer_name("目录.v1", true, &[]), "目录.v1 (copy)");
        let taken = ["目录 (copy).v1".into()];
        assert_eq!(duplicate_transfer_name("目录.v1", false, &taken), "目录 (copy 2).v1");
    }

    #[test]
    fn download_collisions_ignore_parent_case_and_canonical_spelling() {
        let collides = |a: &str, b: &str| download_names_collide(&[a.to_owned(), b.to_owned()]);
        assert!(collides("/dir/a", "/other/a"));
        assert!(collides("/dir/README", "/dir/readme"));
        assert!(collides("/dir/CafÉ", "/other/cafe\u{301}"));
        assert!(!collides("/dir/a", "/other/ａ"));
        assert!(!collides("/dir/foo.txt", "/dir/foo.md"));
        assert!(!collides("/dir/file", "/dir/file "));
    }
}
