//! Breadcrumbs describe the path displayed by the pane, independently of the
//! client OS. Do not use filesystem request normalization here: a remote POSIX
//! prefix such as //srv and a literal dot component must survive in the chips.
use super::{pane_root, windows_path};
use std::ops::Range;

/// Share one path across all ancestors, including the hidden ones.
pub struct BreadcrumbPath {
    pub root: String,
    pub at_root: bool,
    path: String,
    labels: Vec<Range<usize>>,
}

impl BreadcrumbPath {
    pub fn new(display: &str, home: &str) -> Self {
        let unc;
        let path = if display.starts_with("//") && windows_path(home) {
            unc = display.replace('/', "\\");
            if windows_path(&unc) {
                &unc
            } else {
                display
            }
        } else {
            display
        };
        let root = pane_root(path);
        let mut labels = Vec::new();
        let windows = windows_path(path);
        let (mut target, tail, at_root) = if windows {
            let prefix = root.trim_end_matches('\\').len();
            labels.push(0..prefix);
            let tail = &path[prefix..];
            let at_root = if root.ends_with('\\') {
                matches!(tail, "" | "/" | "\\")
            } else {
                tail.trim_matches(['/', '\\']).is_empty()
            };
            (root.clone(), tail, at_root)
        } else {
            let double = path.starts_with("//") && !path.starts_with("///");
            (
                String::from(if double { "//" } else { "/" }),
                path,
                path == "/",
            )
        };

        let sep = if windows { '\\' } else { '/' };
        for label in tail
            .split(|c| c == '/' || windows && c == '\\')
            .filter(|s| !s.is_empty())
        {
            if !target.ends_with(sep) {
                target.push(sep);
            }
            let start = target.len();
            target.push_str(label);
            labels.push(start..target.len());
        }
        Self {
            root,
            at_root,
            path: target,
            labels,
        }
    }

    /// Drive chips display e.g. C: but navigate to C:\.
    pub fn segments(&self) -> impl Iterator<Item = (&str, &str)> {
        self.labels.iter().map(|range| {
            (
                &self.path[range.clone()],
                &self.path[..range.end.max(self.root.len())],
            )
        })
    }
}

/// Existing callers outside the toolbar expect a separate POSIX root chip.
pub fn breadcrumb_segments(path: &str) -> Vec<(String, String)> {
    let parts = BreadcrumbPath::new(path, "");
    let mut out = Vec::new();
    if parts.root == "/" {
        out.push(("/".to_owned(), "/".to_owned()));
    }
    out.extend(
        parts
            .segments()
            .map(|(name, target)| (name.to_owned(), target.to_owned())),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breadcrumb_targets_use_endpoint_syntax_and_original_names() {
        for (display, home, expected) in [
            ("//srv/share/./logs ", "/home", "//srv/share/./logs "),
            (r"//srv/share\logs ", "/home", r"//srv/share\logs "),
            ("///srv/share//logs", "/home", "/srv/share/logs"),
            ("//主机/共享/文件", "C:/home", r"\\主机\共享\文件"),
            ("//srv/share/./logs", r"\\host\share", r"\\srv\share\.\logs"),
            ("c:/Users//./Downloads", "", r"c:\Users\.\Downloads"),
            ("d:", "", "d:\\"),
        ] {
            let parts = BreadcrumbPath::new(display, home);
            assert_eq!(parts.segments().last().unwrap().1, expected, "{display}");
        }
        assert!(!BreadcrumbPath::new("//", "").at_root);
        assert!(!BreadcrumbPath::new("c:/.", "").at_root);
        assert!(BreadcrumbPath::new("//srv/share/", "D:").at_root);
        assert!(BreadcrumbPath::new("C:/", "").at_root);
    }
}
