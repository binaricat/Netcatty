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

const OPENCODE_NPM: &[&str] = &["@opencode/cli/bin/opencode.exe", "opencode-ai/bin/opencode.exe"];

fn npm_entries(key: &str) -> &'static [&'static str] {
    match key {
        "opencode" => OPENCODE_NPM,
        "codex" => &["@openai/codex/bin/codex.js"],
        "copilot" => &["@github/copilot/npm-loader.js"],
        "codebuddy" => &["@tencent-ai/codebuddy-code/bin/codebuddy"],
        "mimo" => &["@mimo-ai/cli/mimo.js"],
        "claude" => &["@anthropic-ai/claude-code/cli.js"],
        _ => &[],
    }
}

pub(crate) fn matches_npm_entry(path: &Path, key: &str) -> bool {
    cfg!(any(windows, test)) && path.is_absolute() && npm_entries(key).iter()
        .any(|entry| path.ends_with(Path::new("node_modules").join(entry)))
}

// Resolve only known package entry points. The shim is never run.
#[cfg(any(windows, test))]
fn npm_candidates(shim: &Path, key: &str) -> Vec<PathBuf> {
    use std::io::Read;

    let dir = shim.parent().unwrap();
    let modules = if dir.ends_with("node_modules/.bin") {
        dir.parent().unwrap().to_path_buf()
    } else {
        dir.join("node_modules")
    };
    let mut entries = npm_entries(key);
    if key == "opencode" {
        if shim.file_stem().is_some_and(|name| name.eq_ignore_ascii_case("opencode2")) {
            entries = &OPENCODE_NPM[..1];
        } else if let Ok(file) = std::fs::File::open(shim) {
            // Both versions can be installed under one npm prefix. Honor the
            // shim's known package reference before considering other installs.
            let mut bytes = Vec::new();
            if file.take(4096).read_to_end(&mut bytes).is_ok() {
                let normalized = String::from_utf8_lossy(&bytes).replace('\\', "/").to_ascii_lowercase();
                if let Some(index) = entries.iter().position(|entry| normalized.contains(*entry)) {
                    entries = &entries[index..=index];
                }
            }
        }
    }
    entries.iter().map(|entry| modules.join(entry)).filter(|path| path.is_file()).collect()
}

#[cfg(any(windows, test))]
pub(super) fn windows_candidates(dirs: &[PathBuf], key: &str, custom: &str) -> Vec<PathBuf> {
    let binary = if key == "cursor" { "cursor-agent" } else { key };
    let names = std::iter::once(binary).chain((key == "opencode").then_some("opencode2"));
    if !custom.is_empty() {
        let manual = Path::new(custom);
        if !manual.is_absolute() || !manual.is_file() {
            return Vec::new();
        }
        let ext = manual.extension().and_then(|x| x.to_str()).unwrap_or_default();
        if !ext.eq_ignore_ascii_case("cmd") && !ext.eq_ignore_ascii_case("ps1") {
            return vec![manual.into()];
        }
        if names.clone().any(|name| manual.file_stem().is_some_and(|stem| stem.eq_ignore_ascii_case(name))) {
            return npm_candidates(manual, key);
        }
        return Vec::new();
    }
    let mut paths = Vec::new();
    for dir in dirs {
        for name in names.clone() {
            let exe = dir.join(format!("{name}.exe"));
            if exe.is_file() {
                paths.push(exe);
            }
            if let Some(shim) = ["cmd", "ps1"].iter().map(|ext| dir.join(format!("{name}.{ext}")))
                .find(|path| path.is_file())
            {
                for target in npm_candidates(&shim, key) {
                    if !paths.contains(&target) {
                        paths.push(target);
                    }
                }
            }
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
