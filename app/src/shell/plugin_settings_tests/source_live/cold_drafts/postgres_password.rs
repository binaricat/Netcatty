//! New process for each step. Only save and rotate receive the disposable
//! PostgreSQL password. All other connections must load it from the profile.
use super::*;
use crate::runtime::sidepanel_runtime::TEST_PLUGIN_STORE;

#[::core::prelude::v1::test]
#[ignore = "requires postgres-password.mjs with isolated PostgreSQL and key service"]
fn cold_postgres() {
    let config: Value =
        serde_json::from_str(&std::io::read_to_string(std::io::stdin()).unwrap()).unwrap();
    let phase = config["phase"].as_str().unwrap();
    assert!(matches!(
        phase,
        "save"
            | "forward"
            | "rollback"
            | "deny"
            | "restore"
            | "legacy"
            | "legacy-test"
            | "legacy-save"
            | "rotate"
            | "clear"
            | "inspect"
            | "deny-connect"
            | "deny-clear"
            | "test"
    ));
    let saving = phase == "save";
    let base = Path::new(config["fixture"].as_str().unwrap());
    assert!(
        base.parent() == Some(Path::new("/tmp"))
            && base
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("nc-pg-secret-")
    );
    let root = base.join("profile");
    if saving {
        std::fs::create_dir(&root).unwrap();
    } else {
        assert!(root.join("plugins/storage-key-id").is_file());
    }
    assert_eq!(config["host"], "127.0.0.1");
    let port = config["port"].as_u64().unwrap();
    assert!((1024..=65535).contains(&port));
    let password = config["password"].as_str();
    assert_eq!(password.is_some(), matches!(phase, "save" | "rotate"));
    assert!(TEST_PLUGIN_STORE
        .set((
            root.join("plugins"),
            Arc::new(influx_token::Fixture(base.join("system.sock")))
        ))
        .is_ok());
    if matches!(phase, "forward" | "rollback") {
        super::super::super::source_upgrade::replace_database(&root, phase);
    } else {
        let packages =
            std::path::PathBuf::from(std::env::var_os("NETCATTY_SOURCE_PACKAGES").unwrap());
        with_workbench(&packages, &root, saving, |page, _, path| {
            let mut live = Live {
                ui: page.ui,
                shell: page.shell,
                view: page.view,
                endpoint: format!("tcp://127.0.0.1:{port}"),
                local_prompts: 0,
                secret: password.unwrap_or("<not supplied>"),
            };
            if saving {
                press(&mut live, "plugin-button-New Connection");
                sql_workbench(&mut live, "postgres", port, &config);
            } else if matches!(phase, "restore" | "legacy" | "deny-connect") {
                press(
                    &mut live,
                    if config["renamed"] == true {
                        "plugin-button-Renamed PostgreSQL"
                    } else {
                        "plugin-button-PostgreSQL Local"
                    },
                );
                if phase == "deny-connect" {
                    live.text("Saved password unavailable");
                    assert_eq!(live.local_prompts, 0);
                    return;
                }
            } else {
                press(&mut live, "plugin-button-Edit");
                live.wait("saved password marker with an empty value", |all| {
                    all.iter().any(|n| {
                        n.props["type"] == "password"
                            && n.props["placeholder"] == "•••••••• (saved)"
                            && n.props["value"].as_str().unwrap_or_default().is_empty()
                    })
                });
                match phase {
                    "legacy-test" => {
                        press(&mut live, "plugin-button-Test Connection");
                        live.text("Connection failed");
                        live.wait("old package lacks the rotated password", |all| {
                            all.iter()
                                .any(|n| n.text.contains("password authentication failed"))
                        });
                        assert!(live.local_prompts > 0);
                        return;
                    }
                    "legacy-save" => {
                        live.change(
                            "Input",
                            |n| n.props["value"] == "PostgreSQL Local",
                            "Renamed PostgreSQL",
                        );
                        press(&mut live, "plugin-button-Save");
                        live.text("Saved connection: Renamed PostgreSQL");
                        assert_eq!(live.local_prompts, 0);
                        return;
                    }
                    "inspect" => {
                        assert_eq!(live.local_prompts, 0);
                        return;
                    }
                    "test" => {
                        press(&mut live, "plugin-button-Test Connection");
                        live.wait("saved password connection test", |all| {
                            all.iter().any(|n| n.text.ends_with(" ms"))
                        });
                        assert!(live.local_prompts > 0);
                        return;
                    }
                    "deny" => {
                        press(&mut live, "plugin-button-Test Connection");
                        live.text("Connection failed");
                        live.text("Saved password unavailable");
                        assert_eq!(live.local_prompts, 0);
                        return;
                    }
                    "clear" | "deny-clear" => {
                        press(&mut live, "plugin-button-Clear saved password");
                        live.wait("password cleared in draft", |all| {
                            all.iter().any(|n| {
                                n.props["type"] == "password" && n.props["placeholder"] == ""
                            })
                        });
                        press(&mut live, "plugin-button-Save");
                        if phase == "deny-clear" {
                            live.text("Plugin secrets unavailable");
                            assert!(path.with_file_name("secrets.json").is_file());
                            assert_eq!(live.local_prompts, 0);
                            return;
                        }
                        live.wait("password removed after save", |all| {
                            !all.iter().any(|n| n.text == "Save & Connect")
                                && !path.with_file_name("secrets.json").exists()
                        });
                        assert_eq!(live.local_prompts, 0);
                        return;
                    }
                    "rotate" => {
                        live.change(
                            "Input",
                            |n| n.props["placeholder"] == "•••••••• (saved)",
                            password.unwrap(),
                        );
                        press(&mut live, "plugin-button-Save & Connect");
                    }
                    _ => unreachable!(),
                }
            }
            live.wait("connected PostgreSQL editor", |all| {
                all.iter()
                    .any(|n| n.kind == "Textarea" && n.props["retainedKeys"].is_array())
            });
            let sql = "SELECT marker FROM credential_probe";
            live.change("Textarea", |n| n.props["retainedKeys"].is_array(), sql);
            click(live.ui, RUN);
            live.text(config["expected"].as_str().unwrap());
            assert!(live.local_prompts > 0);
        });
    }
    eprintln!(
        "cold postgres {phase} completed in pid {}",
        std::process::id()
    );
}
