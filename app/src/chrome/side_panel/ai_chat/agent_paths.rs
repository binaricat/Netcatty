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

#[cfg(windows)]
pub(super) use windows_candidates as candidates;

fn npm_entry(key: &str) -> Option<&'static str> {
    Some(match key {
        "opencode" => "opencode-ai/bin/opencode.exe",
        "codex" => "@openai/codex/bin/codex.js",
        "copilot" => "@github/copilot/npm-loader.js",
        "codebuddy" => "@tencent-ai/codebuddy-code/bin/codebuddy",
        "mimo" => "@mimo-ai/cli/mimo.js",
        "claude" => "@anthropic-ai/claude-code/cli.js",
        _ => return None,
    })
}

pub(crate) fn matches_npm_entry(path: &Path, key: &str) -> bool {
    cfg!(any(windows, test)) && path.is_absolute() && npm_entry(key)
        .is_some_and(|entry| path.ends_with(Path::new("node_modules").join(entry)))
}

// npm publishes a pair of shell shims. Use the installed package entry point
// directly instead of interpreting the shim or passing agent arguments to cmd.
#[cfg(any(windows, test))]
pub(super) fn windows_candidates(dirs: &[PathBuf], key: &str, custom: &str) -> Vec<PathBuf> {
    let binary = if key == "cursor" { "cursor-agent" } else { key };
    let mut paths = Vec::new();
    let manual = Path::new(custom);
    let manual_dir;
    let roots = if custom.is_empty() {
        dirs
    } else {
        if !manual.is_absolute() || !manual.is_file() {
            return paths;
        }
        let ext = manual.extension().and_then(|x| x.to_str()).unwrap_or_default();
        if !ext.eq_ignore_ascii_case("cmd") && !ext.eq_ignore_ascii_case("ps1") {
            return vec![manual.into()];
        }
        if !manual.file_stem().is_some_and(|name| name.eq_ignore_ascii_case(binary)) {
            return paths;
        }
        manual_dir = manual.parent().unwrap().to_path_buf();
        std::slice::from_ref(&manual_dir)
    };
    for dir in roots {
        if custom.is_empty() {
            let exe = dir.join(format!("{binary}.exe"));
            if exe.is_file() {
                paths.push(exe);
            }
            if !["cmd", "ps1"].iter().any(|ext| dir.join(format!("{binary}.{ext}")).is_file()) {
                continue;
            }
        }
        let modules = if dir.ends_with("node_modules/.bin") {
            dir.parent().unwrap().to_path_buf()
        } else {
            dir.join("node_modules")
        };
        let Some(entry) = npm_entry(key) else { continue };
        let target = modules.join(entry);
        if target.is_file() {
            paths.push(target);
        }
    }
    paths
}

#[cfg(not(windows))]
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
