//! Search locations shared by CLI discovery and execution from GUI sessions.
use std::path::{Path, PathBuf};

/// The files involved in launching a configured CLI, shared by launch and local approval.
pub struct AgentProgram {
    pub executable: PathBuf,
    pub script: Option<PathBuf>,
}

pub fn agent_program(path: &Path) -> std::io::Result<AgentProgram> {
    #[cfg(windows)]
    if path.ends_with("@openai/codex/bin/codex.js") {
        let package = path.parent().unwrap().parent().unwrap();
        let (platform, target) = match std::env::consts::ARCH {
            "aarch64" => ("codex-win32-arm64", "aarch64-pc-windows-msvc"),
            _ => ("codex-win32-x64", "x86_64-pc-windows-msvc"),
        };
        let roots = [
            package.join("node_modules/@openai").join(platform),
            package.with_file_name(platform),
            package.to_owned(),
        ];
        let executable = roots
            .into_iter()
            .flat_map(|root| {
                let vendor = root.join("vendor").join(target);
                // Codex npm packages have used both layouts.
                [vendor.join("bin/codex.exe"), vendor.join("codex/codex.exe")]
            })
            .find(|exe| exe.is_absolute() && exe.is_file())
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "Codex native package not found"))?;
        return Ok(AgentProgram { executable, script: None });
    }
    #[cfg(windows)]
    if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("js"))
        || path.ends_with("node_modules/@tencent-ai/codebuddy-code/bin/codebuddy")
    {
        let search = std::env::var_os("PATH").unwrap_or_default();
        let executable = std::env::split_paths(&search)
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join("node.exe"))
            .find(|exe| exe.is_file())
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "Node.js not found on PATH"))?;
        return Ok(AgentProgram { executable, script: Some(path.to_owned()) });
    }
    Ok(AgentProgram { executable: path.to_owned(), script: None })
}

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
