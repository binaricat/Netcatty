//! Search locations shared by CLI discovery and execution from GUI sessions.
use std::path::{Path, PathBuf};

pub fn add_user_bins(base: &mut Vec<PathBuf>, home: &Path) {
    for rel in [
        ".npm/bin",
        ".volta/bin",
        ".bun/bin",
        ".opencode/bin",
        ".local/share/pnpm",
        "Library/pnpm",
        ".local/share/fnm/aliases/default/bin",
        ".nvm/current/bin",
    ] {
        base.push(home.join(rel));
    }
    for (key, suffix) in [
        ("NPM_CONFIG_PREFIX", "bin"),
        ("npm_config_prefix", "bin"),
        ("NVM_BIN", ""),
        ("PNPM_HOME", ""),
        ("VOLTA_HOME", "bin"),
    ] {
        if let Some(root) = std::env::var_os(key)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
        {
            base.push(root.join(suffix));
        }
    }
}

/// Called on a worker. Prefer the selected Node version before versioned installs.
pub fn node_bins(home: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![home.join(".local/bin"), home.join(".npm-global/bin")];
    add_user_bins(&mut dirs, home);
    dirs.extend([
        PathBuf::from("/usr/local/bin"),
        PathBuf::from("/opt/homebrew/bin"),
    ]);
    let versions = home.join(".nvm/versions/node");
    if let Ok(entries) = std::fs::read_dir(versions) {
        let mut sorted = entries
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name();
                let parts = name
                    .to_str()?
                    .strip_prefix('v')?
                    .split('.')
                    .map(str::parse::<u32>)
                    .collect::<Result<Vec<_>, _>>()
                    .ok()?;
                (parts.len() == 3).then(|| (parts, entry.path().join("bin")))
            })
            .collect::<Vec<_>>();
        sorted.sort_unstable_by(|a, b| b.0.cmp(&a.0));
        dirs.extend(sorted.into_iter().take(12).map(|(_, path)| path));
    }
    dirs
}
