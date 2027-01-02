//! Resolve a local session once at launch, including its per-host or global overrides.
use crate::runtime::settings_runtime::SettingsRuntime;
use netcatty_domain::models::Host;
use netcatty_domain::models::settings::{LocalLaunchTarget, RestoredLocalShell};
use netcatty_transport::LocalShellInfo;
use netcatty_transport::{
    LocalPtyConfig,
    local_pty::{discover_local_shells, resolve_shell_program},
};
use std::path::PathBuf;

pub(crate) fn expanded_dir(input: &str) -> Option<PathBuf> {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed == "~" {
        return dirs::home_dir();
    }
    if let Some(rest) = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"))
    {
        return dirs::home_dir().map(|home| home.join(rest));
    }
    Some(PathBuf::from(trimmed))
}

fn resolve_target(
    program: Option<&str>,
    args: Option<&[String]>,
    directory: Option<&str>,
) -> LocalLaunchTarget {
    let matched = program
        .filter(|s| !s.contains(['/', '\\']))
        .and_then(|name| {
            let shells = discover_local_shells();
            by_saved_id(&shells, name).map(|i| shells[i].clone())
        });
    LocalLaunchTarget {
        materialized: false,
        program: matched
            .as_ref()
            .map(|shell| shell.path.clone())
            .or_else(|| program.map(str::to_owned)),
        args: match (args, matched) {
            (Some(args), _) if !args.is_empty() => Some(args.to_vec()),
            (_, Some(shell)) => Some(shell.args),
            (args, None) => args.map(<[String]>::to_vec),
        },
        directory: directory.map(str::to_owned),
    }
}

fn apply_target(target: LocalLaunchTarget, config: &mut LocalPtyConfig) {
    config.launch_target = Some(target.clone());
    config.program = target.program;
    let program = resolve_shell_program(config).0;
    config.args = target
        .args
        .unwrap_or_else(|| launch_defaults(&program, cfg!(windows)));
    config.program = Some(program);
    // An absent cwd leaves WSL free to apply its default home handling.
    config.cwd = target.directory.as_deref().and_then(expanded_dir);
}

fn configured_target(host: Option<&Host>, settings: Option<&SettingsRuntime>) -> LocalLaunchTarget {
    configured_target_with_shell(host, settings, true)
}

fn configured_target_with_shell(
    host: Option<&Host>,
    settings: Option<&SettingsRuntime>,
    use_settings_shell: bool,
) -> LocalLaunchTarget {
    let fresh = settings.and_then(|s| SettingsRuntime::open_in_dir(s.root_dir().into()).ok());
    let global = fresh
        .as_ref()
        .or(settings)
        .map(|s| &s.settings().terminal_settings);
    let explicit = host
        .and_then(|h| h.local_shell.as_deref())
        .filter(|s| !s.trim().is_empty());
    let requested = explicit.or_else(|| {
        global.filter(|_| use_settings_shell)
            .map(|s| s.local_shell.as_str())
            .filter(|s| !s.trim().is_empty())
    });
    let args = if explicit.is_some() {
        host.and_then(|h| h.local_shell_args.as_deref())
    } else if requested.is_some() {
        global
            .map(|s| s.local_shell_args.as_slice())
            .filter(|a| !a.is_empty())
    } else {
        None
    };
    let dir = host
        .and_then(|h| h.local_start_dir.as_deref())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            global
                .map(|s| s.local_start_dir.as_str())
                .filter(|s| !s.trim().is_empty())
        });
    resolve_target(requested, args, dir)
}

pub(crate) fn configure(
    config: &mut LocalPtyConfig,
    host: Option<&Host>,
    settings: Option<&SettingsRuntime>,
) {
    apply_target(configured_target(host, settings), config);
}

pub(crate) fn configured_title(config: &LocalPtyConfig) -> Option<String> {
    let requested = config.launch_target.as_ref()?.program.as_deref()?;
    let program = config.program.as_deref().unwrap_or(requested);
    let shells = discover_local_shells();
    Some(launch_title(program, &config.args, &shells, cfg!(windows)))
}

fn launch_title(program: &str, args: &[String], shells: &[LocalShellInfo], windows: bool) -> String {
    let matches = |a: &str, b: &str| {
        if windows {
            a.replace('\\', "/").eq_ignore_ascii_case(&b.replace('\\', "/"))
        } else {
            a == b
        }
    };
    let shell = shells.iter().find(|shell| {
        matches(&shell.path, program)
            || (!program.contains(['/', '\\'])
                && (matches(base(&shell.path), program) || matches(&shell.id, program)))
    });
    if windows && matches!(base(program).to_ascii_lowercase().as_str(), "wsl" | "wsl.exe") {
        return wsl_profile(shells, args).map_or_else(|| base(program).to_owned(), |i| shells[i].name.clone());
    }
    shell.map_or_else(|| base(program).to_owned(), |shell| shell.name.clone())
}

// WSL profiles share the executable. Only match a distribution selector before the guest command.
fn wsl_profile(shells: &[LocalShellInfo], args: &[String]) -> Option<usize> {
    let [flag, distro, ..] = args else { return None };
    if !matches!(flag.as_str(), "-d" | "--distribution") {
        return None;
    }
    shells.iter().position(|s| s.id.starts_with("wsl-")
        && s.args.get(1).is_some_and(|name| name.eq_ignore_ascii_case(distro)))
}

/// An SSH session addressed to `localhost` uses the system shell unless the host specifies one.
pub(crate) fn configure_ssh_localhost(
    config: &mut LocalPtyConfig,
    host: Option<&Host>,
    settings: Option<&SettingsRuntime>,
) {
    apply_target(configured_target_with_shell(host, settings, false), config);
    config.startup_command = host.and_then(|host| host.startup_command.clone());
    config.ssh_input_compatibility = Some(host.and_then(|host| host.ssh_input_compatibility).unwrap_or(true));
}

/// The workspace picker's temporary local row inherits the globally configured
/// default local shell, arguments, and start directory (matching `Ctrl+T`).
pub(crate) fn configure_workspace_local(
    config: &mut LocalPtyConfig,
    settings: Option<&SettingsRuntime>,
) {
    configure(config, None, settings);
}

pub(crate) fn configure_selected_shell(
    config: &mut LocalPtyConfig,
    shell: &LocalShellInfo,
    settings: Option<&SettingsRuntime>,
) {
    let mut target = configured_target(None, settings);
    target.program = Some(shell.path.clone());
    target.args = Some(shell.args.clone());
    apply_target(target, config);
}

/// The create picker snapshots the raw saved local host. A startup command belongs
/// to its original launch target and is suppressed if those fields differ from
/// the currently resolved Vault/Settings target (terminalHostResolution.ts).
pub(crate) fn configure_created_saved_local(
    config: &mut LocalPtyConfig,
    saved: &Host,
    settings: Option<&SettingsRuntime>,
) {
    let effective = configured_target(Some(saved), settings);
    let program = saved.local_shell.as_deref().filter(|s| !s.is_empty());
    let args = saved.local_shell_args.as_deref().filter(|a| !a.is_empty());
    let dir = saved
        .local_start_dir
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or("~");
    let raw = LocalLaunchTarget {
        materialized: false,
        program: program.map(str::to_owned),
        args: saved.local_shell_args.clone(),
        directory: Some(dir.to_owned()),
    };
    if !same_launch_target(&effective, &raw) {
        config.startup_command = None;
    }
    apply_target(resolve_target(program, args, Some(dir)), config);
    config.launch_target = Some(raw);
}

fn same_launch_target(a: &LocalLaunchTarget, b: &LocalLaunchTarget) -> bool {
    a.program.as_deref().unwrap_or_default() == b.program.as_deref().unwrap_or_default()
        && a.args.as_deref().unwrap_or_default() == b.args.as_deref().unwrap_or_default()
        && a.directory.as_deref().unwrap_or("~") == b.directory.as_deref().unwrap_or("~")
}

/// Reconstruct a session using its original launch target. The current host can
/// supply a startup command only if it still names that target.
pub(crate) fn configure_from_snapshot(
    config: &mut LocalPtyConfig,
    snapshot: &RestoredLocalShell,
    inherited_cwd: Option<&str>,
    host: Option<&Host>,
    settings: Option<&SettingsRuntime>,
) {
    let local_host = host.filter(|h| h.protocol.as_ref().is_some_and(|p| p.as_str() == "local"));
    let effective = configured_target(local_host, settings);
    // An old tab may only have a host ID, without a shell snapshot.
    let legacy = snapshot
        .launch_target
        .as_ref()
        .map_or(snapshot.local_shell.is_some(), |t| t.materialized);
    let mut target = snapshot
        .launch_target
        .clone()
        .unwrap_or_else(|| LocalLaunchTarget {
            materialized: legacy,
            program: snapshot
                .local_shell
                .clone()
                .or_else(|| effective.program.clone()),
            args: snapshot.local_shell_args.clone(),
            directory: snapshot
                .local_start_dir
                .clone()
                .or_else(|| effective.directory.clone()),
        });
    if let Some(cwd) = inherited_cwd.filter(|cwd| !cwd.trim().is_empty()) {
        target.directory = Some(cwd.to_owned());
    }
    // Legacy snapshots used the actual executable, default argv and expanded
    // directory, since the pre-platform values were not recorded yet.
    let comparable = if legacy {
        let mut resolved = LocalPtyConfig::default();
        apply_target(effective.clone(), &mut resolved);
        LocalLaunchTarget {
            materialized: true,
            program: resolved.program,
            args: Some(resolved.args),
            directory: resolved.cwd.map(|p| p.to_string_lossy().into_owned()),
        }
    } else {
        effective.clone()
    };
    // An omitted argument list is supplied by the current host; an explicit []
    // is a known part of the snapshot. Preserve that distinction for later boots.
    let mut overlaid = target.clone();
    if overlaid.args.is_none() {
        overlaid.args = effective.args;
    }
    config.startup_command = local_host
        .filter(|_| same_launch_target(&overlaid, &comparable))
        .and_then(|h| h.startup_command.clone());
    let resolved = resolve_target(
        overlaid.program.as_deref(),
        overlaid.args.as_deref(),
        overlaid.directory.as_deref(),
    );
    apply_target(resolved, config);
    config.launch_target = Some(target);
}

pub(crate) fn snapshot(config: &LocalPtyConfig) -> RestoredLocalShell {
    RestoredLocalShell {
        launch_target: config.launch_target.clone(),
        local_shell: config.program.clone(),
        local_shell_args: Some(config.args.clone()),
        local_start_dir: config
            .cwd
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned()),
        ..Default::default()
    }
}

pub(crate) fn switcher_shells(
    settings: Option<&SettingsRuntime>,
) -> Vec<netcatty_transport::LocalShellInfo> {
    let mut all = discover_local_shells();
    let fresh = settings.and_then(|s| SettingsRuntime::open_in_dir(s.root_dir().into()).ok());
    if let Some(prefs) = fresh
        .as_ref()
        .or(settings)
        .map(|s| &s.settings().terminal_settings)
        .filter(|p| !p.local_shell.trim().is_empty())
    {
        apply_configured_shell(
            &mut all,
            &prefs.local_shell,
            &prefs.local_shell_args,
            cfg!(windows),
        );
    }
    all.sort_by_key(|s| !s.is_default);
    all
}

fn base(command: &str) -> &str {
    command
        .trim()
        .rsplit(['/', '\u{5c}'])
        .next()
        .unwrap_or_default()
}

fn by_saved_id(shells: &[LocalShellInfo], saved: &str) -> Option<usize> {
    shells.iter().position(|s| s.id == saved).or_else(|| {
        // A path ID still identifies the same discovered shell when a second
        // installation disappears. Never resolve it by basename alone.
        shells.iter().position(|s| {
            s.path.starts_with('/') && s.path.trim_start_matches('/').replace('/', "-") == saved
        })
    })
}

fn launch_defaults(command: &str, windows: bool) -> Vec<String> {
    let name = base(command);
    if windows {
        if matches!(
            name.to_ascii_lowercase().as_str(),
            "pwsh" | "pwsh.exe" | "powershell" | "powershell.exe"
        ) {
            return vec!["-NoLogo".into()];
        }
    } else if matches!(name, "bash" | "zsh" | "fish" | "ksh") {
        return vec!["-l".into()];
    }
    vec![]
}

fn apply_configured_shell(
    shells: &mut Vec<LocalShellInfo>,
    saved: &str,
    args: &[String],
    windows: bool,
) {
    let name = saved.trim();
    if name.is_empty() {
        return;
    }
    let exact = by_saved_id(shells, name);
    for shell in shells.iter_mut() {
        shell.is_default = false;
    }
    let overridden_wsl = exact.filter(|&i| windows && shells[i].id.starts_with("wsl-") && !args.is_empty());
    if let Some(i) = exact.filter(|_| overridden_wsl.is_none()) {
        shells[i].is_default = true;
        if !args.is_empty() {
            shells[i].args = args.to_vec();
        }
        return;
    }
    let name = overridden_wsl.map_or(name, |i| shells[i].path.as_str());
    let normalized = |path: &str| path.trim().replace('\u{5c}', "/").to_lowercase();
    let command = normalized(name);
    let stem = base(&command)
        .strip_suffix(".exe")
        .unwrap_or(base(&command));
    let target = if windows && stem == "wsl" {
        wsl_profile(shells, args)
    } else {
        shells
        .iter()
        .position(|s| normalized(&s.path) == command)
        .or_else(|| {
            let alternatives = match stem {
                "pwsh" => ["pwsh", "powershell"],
                "powershell" => ["powershell", "pwsh"],
                _ => return None,
            };
            alternatives
                .iter()
                .find_map(|id| shells.iter().position(|s| s.id == *id))
        })
    };
    let friendly = match stem {
        "wsl" if windows => target.map_or(base(name), |i| shells[i].name.as_str()),
        "pwsh" => "PowerShell 7",
        "powershell" => "Windows PowerShell",
        "cmd" => "CMD",
        "bash" => "Bash",
        "zsh" => "Zsh",
        "fish" => "Fish",
        "nu" => "Nushell",
        _ => name,
    };
    let configured = LocalShellInfo {
        id: target
            .map(|i| shells[i].id.clone())
            .unwrap_or_else(|| "__configured-local-shell__".into()),
        path: name.into(),
        name: friendly.into(),
        args: if args.is_empty() {
            launch_defaults(name, windows)
        } else {
            args.to_vec()
        },
        is_default: true,
    };
    if let Some(i) = target {
        shells[i] = configured;
    } else {
        shells.insert(0, configured);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_title_uses_the_wsl_distribution_in_the_launch_arguments() {
        let path = r"C:\Windows\System32\wsl.exe";
        let shells = ["Ubuntu", "Debian"].map(|distro| LocalShellInfo {
            id: format!("wsl-{}", distro.to_ascii_lowercase()),
            path: path.into(),
            name: format!("{distro} (WSL)"),
            args: vec!["-d".into(), distro.into()],
            is_default: false,
        });
        let args = ["-d", "Debian", "--exec", "bash"].map(str::to_owned);
        assert_eq!(
            launch_title("C:/WINDOWS/System32/wsl.exe", &args, &shells, true),
            "Debian (WSL)"
        );
        assert_eq!(launch_title(path, &[], &shells, true), "wsl.exe");
        let mut catalog = shells.to_vec();
        apply_configured_shell(&mut catalog, path, &args, true);
        assert_eq!(catalog[0], shells[0]);
        assert!(catalog[1].is_default);
        assert_eq!(catalog[1].args, args);
        assert_eq!(catalog[1].name, "Debian (WSL)");
    }

    #[test]
    fn custom_programs_keep_path_arguments_and_default_in_a_mixed_catalog() {
        let shell = |id: &str, path: &str| LocalShellInfo {
            id: id.into(),
            path: path.into(),
            name: id.into(),
            args: vec!["original".into()],
            is_default: false,
        };
        let original = vec![
            shell("powershell", "powershell.exe"),
            shell("pwsh", "C:/Powershell/7/pwsh.exe"),
            shell("bin-bash", "/bin/bash"),
            shell("brew-bash", "/opt/bin/bash"),
        ];
        for (name, id, expected, windows) in [
            ("C:/POWERSHELL/7/PWSH.EXE", "pwsh", vec!["-NoLogo"], true),
            ("C:/Preview/pwsh.exe", "pwsh", vec!["-NoLogo"], true),
            ("/opt/bin/bash", "brew-bash", vec!["-l"], false),
            (
                "/custom/bash",
                "__configured-local-shell__",
                vec!["-l"],
                false,
            ),
            (
                "C:/MSYS/bash.exe",
                "__configured-local-shell__",
                vec![],
                true,
            ),
            ("bin-bash", "bin-bash", vec!["original"], false),
        ] {
            let mut items = original.clone();
            apply_configured_shell(&mut items, name, &[], windows);
            let selected: Vec<_> = items.iter().filter(|s| s.is_default).collect();
            assert_eq!(selected.len(), 1);
            assert_eq!(selected[0].id, id);
            assert_eq!(selected[0].args, expected);
            if name != "bin-bash" {
                assert_eq!(selected[0].path, name);
            }
        }
        let unique = [shell("bash", "/bin/bash")];
        assert_eq!(by_saved_id(&unique, "bin-bash"), Some(0));
        assert_eq!(by_saved_id(&unique, "usr-bin-bash"), None);
        assert_eq!(by_saved_id(&unique, "local-bash"), None);
        let mut items = original;
        apply_configured_shell(&mut items, "/opt/bin/bash", &["--norc".into()], false);
        assert_eq!(items[3].args, ["--norc"]);
    }
}
