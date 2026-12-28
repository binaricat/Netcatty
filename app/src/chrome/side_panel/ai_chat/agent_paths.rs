//! Fixed, user-owned install locations only. Never walk a project or execute a GUI launcher.
use std::path::{Path, PathBuf};

// Keep app-private bins out of PATH. A bundle may provide only its own CLI.
#[cfg(any(all(target_os = "macos", not(any(test, feature = "ui-tests"))), all(test, feature = "ui-tests")))]
pub(super) fn bundled(root: &Path, key: &str) -> Vec<PathBuf> {
    let names: &[&str] = match key {
        "codex" => &[
            "Codex.app/Contents/Resources/codex",
            "ChatGPT.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex",
        ],
        "codebuddy" => &[
            "WorkBuddy.app/Contents/Resources/app.asar.unpacked/cli/bin/codebuddy",
            "CodeBuddy.app/Contents/Resources/app.asar.unpacked/cli/bin/codebuddy",
        ],
        "claude" => &["Claude.app/Contents/Resources/claude-code/claude"],
        "agy" => &[
            "Antigravity.app/Contents/Resources/app/bin/agy",
            "Antigravity.app/Contents/Resources/bin/agy",
        ],
        "cursor" => &["Cursor.app/Contents/Resources/app/bin/cursor-agent"],
        _ => &[],
    };
    names.iter().map(|n| root.join(n)).collect()
}

pub(super) fn candidates(dirs: &[PathBuf], key: &str, custom: &str) -> Vec<PathBuf> {
    if !custom.is_empty() {
        let path = PathBuf::from(custom);
        return if path.is_absolute() {
            vec![path]
        } else {
            vec![]
        };
    }
    let binary = if key == "cursor" { "cursor-agent" } else { key };
    let file = format!("{binary}{}", std::env::consts::EXE_SUFFIX);
    let paths: Vec<_> = dirs.iter().map(|d| d.join(&file)).collect();
    #[cfg(any(all(target_os = "macos", not(any(test, feature = "ui-tests"))), all(test, feature = "ui-tests")))]
    let mut paths = paths;
    #[cfg(all(target_os = "macos", not(any(test, feature = "ui-tests"))))]
    {
        if let Some(home) = dirs::home_dir() {
            paths.extend(bundled(&home.join("Applications"), key));
        }
        paths.extend(bundled(Path::new("/Applications"), key));
    }
    #[cfg(all(test, feature = "ui-tests"))]
    for dir in dirs {
        if dir.ends_with("isolated-agent-bin") {
            paths.extend(bundled(&dir.join("Applications"), key));
        }
    }
    paths
}

pub(crate) fn workbuddy(path: &str) -> bool {
    Path::new(path)
        .ends_with("WorkBuddy.app/Contents/Resources/app.asar.unpacked/cli/bin/codebuddy")
}

// The desktop-only lite bundle reports a version even when it cannot host a
// stdio ACP session. It requires the desktop HTTP sidecar's connection ID.
pub(super) fn desktop_only(path: &Path) -> bool {
    let Some(cli) = path.parent().and_then(Path::parent) else {
        return false;
    };
    let dist = cli.join("dist");
    dist.join("codebuddy-lite-wb.mjs").is_file()
        && !dist.join("codebuddy-headless.js").is_file()
        && !dist.join("codebuddy.js").is_file()
}
