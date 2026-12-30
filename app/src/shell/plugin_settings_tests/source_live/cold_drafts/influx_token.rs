//! Each phase runs in a separate process. Only the fixture's in-memory system
//! secret service survives outside the temporary GPUI profile.
use super::*;
use crate::runtime::sidepanel_runtime::TEST_PLUGIN_STORE;
use netcatty_domain::{DomainError, SecretStore};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;

pub(super) struct Fixture(pub(super) std::path::PathBuf);

impl Fixture {
    fn call(&self, request: Value) -> Result<Option<String>, DomainError> {
        let unavailable = |_| DomainError::SecretStore("fixture unavailable".into());
        let mut socket = UnixStream::connect(&self.0).map_err(unavailable)?;
        socket
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .map_err(unavailable)?;
        writeln!(socket, "{request}").map_err(unavailable)?;
        let mut response = String::new();
        BufReader::new(socket)
            .read_line(&mut response)
            .map_err(unavailable)?;
        serde_json::from_str(&response)
            .map_err(|_| DomainError::SecretStore("fixture refused".into()))
    }
}

impl SecretStore for Fixture {
    fn get_secret(&self, key: &str) -> Result<Option<String>, DomainError> {
        self.call(json!(["get", key]))
    }
    fn set_secret(&self, key: &str, value: &str) -> Result<(), DomainError> {
        self.call(json!(["set", key, value])).map(drop)
    }
    fn delete_secret(&self, _: &str) -> Result<(), DomainError> {
        Err(DomainError::SecretStore("unexpected deletion".into()))
    }
}

#[::core::prelude::v1::test]
#[ignore = "requires influx3-series.mjs with private system secret fixture"]
fn cold_influx() {
    let config: Value =
        serde_json::from_str(&std::io::read_to_string(std::io::stdin()).unwrap()).unwrap();
    let phase = config["phase"].as_str().unwrap();
    let saving = matches!(phase, "save" | "legacy-save");
    assert!(matches!(
        phase,
        "save"
            | "legacy-save"
            | "blocked-migrate"
            | "migrate"
            | "legacy-check"
            | "legacy-edit"
            | "legacy-rotate"
            | "replace-conflict"
            | "review-conflict"
            | "recover-conflict"
            | "forward"
            | "rollback"
            | "deny"
            | "deny-clear"
            | "restore"
            | "clear"
            | "upgrade"
            | "conflict-clear"
            | "conflict-delete"
            | "delete"
    ));
    assert_eq!(config["host"], "127.0.0.1");
    let port = config["port"].as_u64().unwrap();
    assert!((1024..=65535).contains(&port));
    let base = Path::new(config["fixture"].as_str().unwrap());
    assert!(
        base.parent() == Some(Path::new("/tmp"))
            && base
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("nc-influx-")
    );
    let root = base.join("profile");
    if saving {
        std::fs::create_dir(&root).unwrap();
    } else {
        if !matches!(phase, "blocked-migrate" | "migrate" | "forward") {
            assert!(root.join("plugins/storage-key-id").is_file());
        }
        if phase == "legacy-rotate" {
            assert!(config["influxToken"]
                .as_str()
                .is_some_and(|s| !s.is_empty()));
        } else {
            assert!(config.get("influxToken").is_none());
        }
    }
    assert!(TEST_PLUGIN_STORE
        .set((
            root.join("plugins"),
            Arc::new(Fixture(base.join("system.sock")))
        ))
        .is_ok());
    if matches!(phase, "forward" | "rollback") {
        super::super::super::source_upgrade::replace_database(&root, phase);
        eprintln!(
            "cold influx {phase} completed in pid {}",
            std::process::id()
        );
        return;
    }
    let packages = std::path::PathBuf::from(std::env::var_os("NETCATTY_SOURCE_PACKAGES").unwrap());
    let endpoint = format!("tcp://127.0.0.1:{port}");
    with_workbench(&packages, &root, saving, |page, _, path| {
        let mut live = Live {
            ui: page.ui,
            shell: page.shell,
            view: page.view,
            endpoint,
            local_prompts: 0,
            secret: config["influxToken"].as_str().unwrap_or("<not supplied>"),
        };
        if saving {
            press(&mut live, "plugin-button-New Connection");
            sql_workbench(&mut live, "influxdb3", port, &config);
        } else if phase == "blocked-migrate" {
            wait_for(live.ui, |ui| {
                ui.debug_bounds("plugin-button-Retry").is_some()
            });
            live.text(
                "Cannot load saved connections. Check storage and secret access, then retry.",
            );
            assert!(live
                .ui
                .debug_bounds("plugin-button-New Connection")
                .is_none());
            assert!(live.ui.debug_bounds("plugin-button-Edit").is_none());
            assert!(!path.with_file_name("secrets.json").try_exists().unwrap());
            assert_eq!(live.local_prompts, 0);
        } else if matches!(phase, "legacy-edit" | "legacy-rotate") {
            let token = config["influxToken"]
                .as_str()
                .unwrap_or("invalid-legacy-fixture");
            press(&mut live, "plugin-button-Edit");
            live.wait("legacy token input", |all| {
                all.iter()
                    .any(|n| n.props["placeholder"] == "Optional bearer token or API key")
            });
            live.change(
                "Input",
                |n| n.props["placeholder"] == "Optional bearer token or API key",
                token,
            );
            click(live.ui, "plugin-button-Save");
            live.wait("legacy token persisted", |all| {
                !all.iter().any(|n| n.text == "Save & Connect")
                    && std::fs::read_to_string(path)
                        .unwrap_or_default()
                        .contains(token)
            });
        } else if matches!(
            phase,
            "review-conflict" | "recover-conflict" | "replace-conflict"
        ) {
            wait_for(live.ui, |ui| {
                ui.debug_bounds("plugin-button-Retry").is_some()
            });
            live.text("InfluxDB 3 Local");
            live.wait("review conflicting saved tokens", |all| {
                assert!(!all
                    .iter()
                    .any(|n| n.text.contains("invalid-legacy-fixture")));
                all.iter().any(|n| n.text == "Keep encrypted API key")
            });
            if phase != "review-conflict" {
                let button = if phase == "replace-conflict" {
                    "plugin-button-Use key from older version"
                } else {
                    "plugin-button-Keep encrypted API key"
                };
                press(&mut live, button);
                wait_for(live.ui, |ui| {
                    ui.debug_bounds("plugin-button-Edit").is_some()
                });
            }
        } else if phase == "legacy-check" {
            // The old client has no support for protected API keys. Inspect
            // without saving so that unknown fields survive the downgrade.
            let before = std::fs::read(path).unwrap();
            press(&mut live, "plugin-button-Edit");
            live.wait("old client cannot fill protected token", |all| {
                all.iter().any(|n| {
                    n.props["placeholder"] == "Optional bearer token or API key"
                        && n.props["value"].as_str().unwrap_or_default().is_empty()
                })
            });
            click(live.ui, "plugin-button-Test Connection");
            live.text("Connection failed");
            live.wait("server rejected old client without token", |all| {
                all.iter()
                    .any(|n| n.text.contains("the request was not authenticated"))
            });
            assert!(before == std::fs::read(path).unwrap());
        } else if matches!(phase, "conflict-clear" | "conflict-delete" | "delete") {
            let sealed = path.with_file_name("secrets.json");
            let before = std::fs::read(&sealed).unwrap();
            if phase == "conflict-clear" {
                press(&mut live, "plugin-button-Edit");
                press(&mut live, "plugin-button-Clear");
                live.wait("cleared draft", |all| {
                    all.iter()
                        .any(|n| n.props["placeholder"] == "Optional bearer token or API key")
                });
                click(live.ui, "plugin-button-Save");
            } else {
                // The welcome card duplicates the sidebar label. Open a local
                // fixture to leave just the sidebar target without connecting.
                press(&mut live, "plugin-button-Open Synthetic Graph");
                wait_for(live.ui, |ui| {
                    ui.debug_bounds("plugin-button-InfluxDB 3 Local")
                        .is_some_and(|row| row.size.height < px(50.))
                });
                super::sqlite_file::connection_action(
                    &mut live,
                    "plugin-button-InfluxDB 3 Local",
                    "plugin-button-Delete",
                );
            }
            if phase == "delete" {
                live.text("Deleted InfluxDB 3 Local");
                assert!(!sealed.try_exists().unwrap());
            } else {
                live.text("Connections changed elsewhere. Reopen the workbench and retry.");
                assert!(before == std::fs::read(sealed).unwrap());
            }
            assert_eq!(live.local_prompts, 0);
        } else if matches!(phase, "deny" | "deny-clear") {
            let sealed = path.with_file_name("secrets.json");
            let before = std::fs::read(&sealed).unwrap();
            press(&mut live, "plugin-button-Edit");
            live.wait("protected credential", |all| {
                all.iter()
                    .any(|n| n.props["placeholder"] == "Saved API key")
            });
            if phase == "deny-clear" {
                click(live.ui, "plugin-button-Clear");
                live.wait("token cleared in draft", |all| {
                    all.iter()
                        .any(|n| n.props["placeholder"] == "Optional bearer token or API key")
                });
                click(live.ui, "plugin-button-Save");
            } else {
                click(live.ui, "plugin-button-Test Connection");
                live.text("Connection failed");
            }
            live.text("Plugin secrets unavailable");
            let store: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
            let rows: Vec<Value> =
                serde_json::from_str(store["netcatty.database.connections.v1"].as_str().unwrap())
                    .unwrap();
            assert_eq!(rows[0]["hasApiKey"], true);
            assert!(rows[0].get("apiKey").is_none());
            assert_eq!(live.local_prompts, 0);
            assert!(before == std::fs::read(sealed).unwrap());
        } else {
            if phase == "migrate" {
                wait_for(live.ui, |ui| {
                    ui.debug_bounds("plugin-button-Edit").is_some()
                });
            }
            if phase == "upgrade" {
                wait_for(live.ui, |ui| {
                    ui.read(|cx| views::semantic_state(live.view, cx).is_some())
                });
                live.text(
                    "Cannot load saved connections. Check storage and secret access, then retry.",
                );
                let store: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
                let rows: Vec<Value> = serde_json::from_str(
                    store["netcatty.database.connections.v1"].as_str().unwrap(),
                )
                .unwrap();
                assert!(rows[0]["apiKey"].as_str().is_some_and(|s| !s.is_empty()));
                assert!(rows[0].get("hasApiKey").is_none());
                assert!(!path.with_file_name("secrets.json").try_exists().unwrap());
                assert!(live
                    .ui
                    .debug_bounds("plugin-button-New Connection")
                    .is_none());
                assert_eq!(live.local_prompts, 0);
                click(live.ui, "plugin-button-Retry");
                // During the retry a concurrent writer updates the connection.
                // Wait for the protected write before observing the conflict.
                live.wait("connection changed during migration", |all| {
                    path.with_file_name("secrets.json").is_file()
                        && all.iter().any(|n| n.text == "Retry")
                });
                let store: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
                let rows: Vec<Value> = serde_json::from_str(
                    store["netcatty.database.connections.v1"].as_str().unwrap(),
                )
                .unwrap();
                assert_eq!(rows[0]["group"], "external-update");
                assert!(rows[0].get("hasApiKey").is_none());
                assert_eq!(live.local_prompts, 0);
                click(live.ui, "plugin-button-Retry");
                live.wait("upgraded saved connection", |all| {
                    all.iter().any(|n| n.text == "InfluxDB 3 Local")
                });
            }
            influx::restore(&mut live, path.parent().unwrap(), phase == "clear");
        }
        eprintln!(
            "cold influx {phase} completed in pid {}",
            std::process::id()
        );
    });
}
