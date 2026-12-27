//! Remote POSIX archive source selection (Electron domain/sftpArchiveCreation.ts).

use std::collections::HashSet;

/// Official `normalizeSourcePath` (`domain/sftpArchiveCreation.ts:23-32`):
/// enforces POSIX absolute paths starting with `/`, rejects `\`, NUL `\0`, `\r`, `\n`,
/// root `/`, and any `.` or `..` segments.
pub fn normalize_archive_source_path(value: &str) -> Result<String, &'static str> {
    if !value.starts_with('/')
        || value.contains('\\')
        || value.contains('\0')
        || value.contains('\r')
        || value.contains('\n')
    {
        return Err("sftp.archive.invalidSelection");
    }
    let parts: Vec<&str> = value.split('/').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() || parts.iter().any(|&p| p == "." || p == "..") {
        return Err("sftp.archive.invalidSelection");
    }
    Ok(format!("/{}", parts.join("/")))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedArchiveSelection {
    pub directory: String,
    pub paths: Vec<String>,
    pub default_name: String,
}

pub fn prepare_sftp_archive_selection(
    source_paths: &[String],
) -> Result<PreparedArchiveSelection, &'static str> {
    if source_paths.is_empty() {
        return Err("sftp.archive.invalidSelection");
    }
    // Validate every raw path before dropping descendants, even if its parent
    // is also selected. A tree selection can list children before their parent.
    let normalized = source_paths
        .iter()
        .map(|raw| normalize_archive_source_path(raw))
        .collect::<Result<Vec<_>, _>>()?;
    let mut selected = HashSet::with_capacity(normalized.len());
    let mut roots = Vec::with_capacity(normalized.len());
    for path in &normalized {
        if selected.insert(path.as_str()) {
            roots.push(path.as_str());
        }
    }
    // Check only slash-delimited ancestors, without comparing or formatting
    // every pair of paths. Retain the order of first selection.
    roots.retain(|path| {
        !path
            .match_indices('/')
            .skip(1)
            .any(|(end, _)| selected.contains(&path[..end]))
    });

    // The empty prefix means that only the filesystem root is shared.
    let (mut common, first_name) = roots[0].rsplit_once('/').unwrap();
    for path in &roots[1..] {
        while !path
            .strip_prefix(common)
            .is_some_and(|rest| rest.starts_with('/'))
        {
            common = common.rsplit_once('/').unwrap().0;
        }
    }
    let base = if roots.len() == 1 {
        first_name
    } else if common.is_empty() {
        "archive"
    } else {
        common.rsplit_once('/').unwrap().1
    };
    let mut default_name = base.to_owned();
    let lower = default_name.to_ascii_lowercase();
    if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") || lower.ends_with(".zip") {
        default_name.push_str("-archive");
    }

    Ok(PreparedArchiveSelection {
        directory: if common.is_empty() {
            "/".into()
        } else {
            common.into()
        },
        paths: roots
            .iter()
            .map(|path| path[common.len() + 1..].to_owned())
            .collect(),
        default_name,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selection(paths: &[&str]) -> PreparedArchiveSelection {
        prepare_sftp_archive_selection(&paths.iter().map(|p| p.to_string()).collect::<Vec<_>>())
            .unwrap()
    }

    #[test]
    fn archive_roots_use_first_selection_order_and_whole_components() {
        let s = selection(&[
            "/srv//site/log/",
            "/opt/log",
            "/srv/site",
            "/opt/logs",
            "/opt//log/",
        ]);
        assert_eq!(s.directory, "/");
        assert_eq!(s.paths, ["opt/log", "srv/site", "opt/logs"]);
        assert_eq!(s.default_name, "archive");

        let s = selection(&["/中文/21/x", "/中文/2/y", "/中文//2/y"]);
        assert_eq!(s.directory, "/中文");
        assert_eq!(s.paths, ["21/x", "2/y"]);
        assert_eq!(s.default_name, "中文");
        let s = selection(&["/a.TGZ/log", "/a.TGZ/"]);
        assert_eq!(s.paths, ["a.TGZ"]);
        assert_eq!(s.default_name, "a.TGZ-archive");
        assert_eq!(
            selection(&["/srv.ZIP/a", "/srv.ZIP/b"]).default_name,
            "srv.ZIP-archive"
        );
    }

    #[test]
    fn archive_validates_even_covered_descendants() {
        for bad in ["/a/../b", "/a/.", "/a/child\n", "/a/child\0"] {
            assert_eq!(
                prepare_sftp_archive_selection(&["/a".into(), bad.into()]),
                Err("sftp.archive.invalidSelection")
            );
        }
    }

    #[test]
    fn archive_large_flat_selection_preserves_all_siblings() {
        let sources: Vec<_> = (0..10_000).map(|n| format!("/srv/files/{n}")).collect();
        let s = prepare_sftp_archive_selection(&sources).unwrap();
        assert_eq!(s.directory, "/srv/files");
        assert_eq!(s.paths.len(), sources.len());
        assert!(
            s.paths
                .iter()
                .enumerate()
                .all(|(i, name)| *name == i.to_string())
        );
    }
}
