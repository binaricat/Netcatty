//! Device-local external editor preferences from domain/externalEditor.ts.
pub(crate) mod provision;
use serde_json::{json, Value};

pub(crate) const PRESETS: [(&str, &str); 5] = [
    ("zed", "Zed"),
    ("vscode", "VS Code"),
    ("cursor", "Cursor"),
    ("windsurf", "Windsurf"),
    ("custom", "Custom"),
];
pub(crate) fn preset_id(name: &str) -> &'static str {
    PRESETS
        .iter()
        .find(|(id, label)| id.eq_ignore_ascii_case(name) || label.eq_ignore_ascii_case(name))
        .map_or("zed", |(id, _)| *id)
}
pub(crate) fn label(id: &str) -> &'static str {
    PRESETS
        .iter()
        .find(|(key, _)| key == &id)
        .map_or("Zed", |(_, label)| *label)
}
pub(crate) fn menu_label(id: &str) -> &'static str {
    if id == "custom" {
        "Custom Editor"
    } else {
        label(id)
    }
}

pub(crate) fn selected_label(raw: Option<&Value>) -> &'static str {
    let config = raw.unwrap_or(&Value::Null);
    menu_label(preset_id(
        config["defaultEditor"]
            .as_str()
            .or(config["preset"].as_str())
            .unwrap_or("zed"),
    ))
}

pub(crate) fn auto_setup(raw: &Value) -> bool {
    raw["autoSetupShellIntegration"].as_bool().or_else(||raw["autoShellIntegration"].as_bool()).unwrap_or(false)
}

pub(crate) fn normalize(raw: Option<&Value>) -> Value {
    let raw = raw.unwrap_or(&Value::Null);
    let current = preset_id(
        raw["defaultEditor"]
            .as_str()
            .or(raw["preset"].as_str())
            .unwrap_or("zed"),
    );
    let legacy = raw.get("defaultEditor").is_none();
    let mut editors = json!({});
    for (id, _) in PRESETS {
        let item = &raw["editors"][id];
        let path = item["executablePath"]
            .as_str()
            .or_else(|| {
                (legacy && id == current)
                    .then(|| raw["binaryPath"].as_str())
                    .flatten()
            })
            .unwrap_or("")
            .trim();
        let mut value = json!({"id":id,"executablePath":path});
        if id == "custom" {
            let mut args: Vec<String> = if let Some(list) = item["customArgs"].as_array() {
                list.iter()
                    .filter_map(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .take(32)
                    .map(str::to_owned)
                    .collect()
            } else if legacy && current == id {
                shell_words::split(raw["args"].as_str().unwrap_or("")).unwrap_or_default()
            } else {
                vec![]
            };
            if args.is_empty() {
                args.push("{sshUri}".into());
            }
            value["customArgs"] = json!(args);
        }
        editors[id] = value;
    }
    let mut trusted = json!({});
    if let Some(hosts) = raw["trustedHosts"].as_object() {
        for (id, value) in hosts {
            if !id.trim().is_empty() && matches!(value.as_str(), Some("ask" | "allow" | "deny")) {
                trusted[id.trim()] = value.clone();
            }
        }
    }
    let mut out = json!({
        "defaultEditor":current,"editors":editors,"trustedHosts":trusted,
        "terminalRequestsEnabled":raw["terminalRequestsEnabled"].as_bool().unwrap_or(true),
        "autoSetupShellIntegration":auto_setup(raw),
        "defaultTrustPolicy":match raw["defaultTrustPolicy"].as_str(){Some("allow")=>"allow",Some("deny")=>"deny",_=>"ask"},
        "connectionMode":if raw["connectionMode"]=="direct"{"direct"}else{"bridge"},
    });
    if let (Some(src), Some(dst)) = (raw.as_object(), out.as_object_mut()) {
        for (k, v) in src {
            if !matches!(
                k.as_str(),
                "preset" | "binaryPath" | "args" | "autoShellIntegration"
            ) && !dst.contains_key(k)
            {
                dst.insert(k.clone(), v.clone());
            }
        }
    }
    out
}

pub(crate) fn bundle_cli(bundle: &std::path::Path, id: &str) -> Option<std::path::PathBuf> {
    let command = match id {
        "zed" => "Contents/MacOS/cli",
        "vscode" => "Contents/Resources/app/bin/code",
        "cursor" => "Contents/Resources/app/bin/cursor",
        "windsurf" => "Contents/Resources/app/bin/windsurf",
        _ => return None,
    };
    let path = bundle.join(command);
    path.is_file().then_some(path)
}

pub(crate) fn detect(id: &str) -> Option<std::path::PathBuf> {
    use std::path::PathBuf;
    let (command, bundle, win_exe, win_dir) = match id {
        "zed" => ("zed", "Zed.app", "zed.exe", "Zed"),
        "vscode" => (
            "code",
            "Visual Studio Code.app",
            "Code.exe",
            "Microsoft VS Code",
        ),
        "cursor" => ("cursor", "Cursor.app", "Cursor.exe", "cursor"),
        "windsurf" => ("windsurf", "Windsurf.app", "Windsurf.exe", "Windsurf"),
        _ => return None,
    };
    let cli = if cfg!(windows) { win_exe } else { command };
    let env_path = std::env::var_os("PATH").unwrap_or_default();
    let mut names = vec![cli];
    if cfg!(not(any(windows, target_os = "macos"))) && id == "zed" {
        names.push("zeditor");
    }
    let mut candidates: Vec<PathBuf> = names
        .iter()
        .flat_map(|name| std::env::split_paths(&env_path).map(move |dir| dir.join(name)))
        .collect();
    if cfg!(windows) {
        let local = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| dirs::home_dir().unwrap_or_default().join("AppData/Local"));
        let system = std::env::var_os("ProgramFiles")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
        if id == "zed" {
            candidates.push(local.join("Programs/Zed/bin/zed.exe"));
        }
        candidates.push(local.join("Programs").join(win_dir).join(win_exe));
        if id == "zed" {
            candidates.push(local.join(win_dir).join(win_exe));
        }
        candidates.push(system.join(win_dir).join(win_exe));
    } else if cfg!(target_os = "macos") {
        candidates.push(PathBuf::from("/usr/local/bin").join(command));
        if id == "zed" {
            candidates.push(PathBuf::from("/opt/homebrew/bin/zed"));
        }
        let app = PathBuf::from("/Applications").join(bundle);
        if let Some(path) = bundle_cli(&app, id) {
            candidates.push(path);
        }
        candidates.push(app);
        if id == "zed" {
            if let Some(home) = dirs::home_dir() {
                candidates.push(home.join("Applications").join(bundle));
            }
        }
    } else {
        if matches!(id, "zed" | "cursor") {
            if let Some(home) = dirs::home_dir() {
                candidates.push(home.join(".local/bin").join(command));
            }
        }
        for path in ["/usr/bin", "/usr/local/bin"] {
            candidates.push(PathBuf::from(path).join(command));
        }
        if id == "zed" {
            candidates.push(PathBuf::from("/usr/bin/zeditor"));
        }
        if id == "vscode" {
            candidates.push(PathBuf::from("/snap/bin/code"));
        }
    }
    candidates.into_iter().find(|path| {
        path.is_file()
            || (cfg!(target_os = "macos")
                && path
                    .extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("app"))
                && path.is_dir())
    })
}
