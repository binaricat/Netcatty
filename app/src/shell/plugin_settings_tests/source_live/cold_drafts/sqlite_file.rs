use super::*;

fn query(page: &mut Live<'_>, sql: &str, result: &str) {
    page.change("Textarea", |n| n.props["retainedKeys"].is_array(), sql);
    press(page, RUN);
    page.text(result);
}

fn save_as(page: &mut Live<'_>, app: &TestAppContext, path: Option<&Path>) {
    start_save_as(page, app);
    app.simulate_new_path_selection(|_| path.map(Path::to_owned));
}

fn start_save_as(page: &mut Live<'_>, app: &TestAppContext) {
    press(page, "plugin-button-Workbench Tools");
    crate::shell::plugin_settings_tests::click_sqlite_save_as(page.ui);
    page.wait("save chooser", |_| app.did_prompt_for_new_path());
}

fn revoke_in_other_process(registry: &Path) {
    let child = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--ignored", "--exact",
                    "shell::plugin_settings_tests::source_live::cold_drafts::sqlite_file::original_sqlite_file",
                    "--test-threads=1"])
                .env("NETCATTY_SQLITE_PHASE", "external-revoke")
                .status().unwrap();
    assert!(child.success() && !registry.exists());
}

pub(in crate::shell::plugin_settings_tests::source_live) fn connection_action(page: &mut Live<'_>, name: &'static str, action: &'static str) {
    wait_for(page.ui, |ui| ui.debug_bounds(name).is_some());
    let row = page.ui.debug_bounds(name).unwrap();
    eprintln!("sidebar row {name}: {row:?}");
    let at = point(row.left() + px(50.), row.center().y);
    page.ui.simulate_mouse_move(at, None, Modifiers::default());
    page.ui
        .simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    page.ui
        .simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
    press(page, action);
}

fn edit_file(page: &mut Live<'_>, app: &TestAppContext, original: &Path, save: bool) {
    press(page, "plugin-button-Edit");
    press(page, "plugin-button-Choose SQLite File...");
    page.wait("choose draft file", |_| app.did_prompt_for_paths());
    app.simulate_path_prompt_response(|_| Some(vec![original.to_owned()]));
    page.text("sample.sqlite");
    if save {
        press(page, "plugin-button-Save");
    } else {
        press(page, "plugin-button-Close");
    }
    wait_for(page.ui, |ui| {
        ui.debug_bounds("plugin-button-Choose SQLite File...")
            .is_none()
    });
}

const SELECT: &str = "SELECT title FROM fixture WHERE id=1";

fn failed_file_change(page: &mut Live<'_>, app: &TestAppContext, dir: &Path, phase: &str) {
    if phase == "active" {
        press(page, "plugin-button-sample");
        editor(page, SELECT);
        connection_action(page, "plugin-button-sample", "plugin-button-Edit");
    } else {
        press(page, "plugin-button-Edit");
    }
    press(page, "plugin-button-Choose SQLite File...");
    page.wait("choose alternate file", |_| app.did_prompt_for_paths());
    if phase == "late" {
        press(page, "plugin-button-Close");
        wait_for(page.ui, |ui| {
            ui.debug_bounds("plugin-button-Choose SQLite File...")
                .is_none()
        });
    }
    app.simulate_path_prompt_response(|_| Some(vec![dir.join("moved.sqlite")]));
    if phase != "late" {
        page.text("moved.sqlite");
        press(page, "plugin-button-Save");
        page.text(if phase == "active" {
            "Disconnect before changing the SQLite source."
        } else {
            "Could not bind SQLite file. The connection was not changed."
        });
        press(page, "plugin-button-Close");
        wait_for(page.ui, |ui| {
            ui.debug_bounds("plugin-button-Choose SQLite File...")
                .is_none()
        });
    }
    if phase != "active" {
        press(page, "plugin-button-sample");
    }
    editor(page, SELECT);
    query(page, SELECT, "first-write");
    assert!(!app.did_prompt_for_paths());
}

fn failed_save_as(page: &mut Live<'_>, app: &TestAppContext, dir: &Path, storage: &Path) {
    press(page, "plugin-button-sample");
    editor(page, SELECT);
    const UPDATE: &str = "UPDATE fixture SET title='exported' WHERE id=1 RETURNING title";
    query(page, UPDATE, "exported");
    persist(page, storage, "sample", &[UPDATE]);
    // Compete for the real storage lock only within this disposable profile.
    let lock = std::fs::File::options()
        .read(true)
        .write(true)
        .open(storage.with_file_name(".storage.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    save_as(page, app, Some(&dir.join("export.sqlite")));
    page.text("SQLite file exported. Could not update the connection.");
    drop(lock);
    assert!(
        page.ui
            .debug_bounds("plugin-button-Save SQLite File")
            .is_some(),
        "unsaved changes lost"
    );
    query(page, SELECT, "exported");
    persist(page, storage, "sample", &[SELECT]);
    save_as(page, app, Some(&dir.join("retry.sqlite")));
    page.text("Saved retry.sqlite");
}

const LAST: &str = "UPDATE fixture SET title='copy-only' WHERE id=1 RETURNING title";

#[core::prelude::v1::test]
#[ignore = "run through scripts/plugin-baseline/db/sqlite-file.py"]
fn original_sqlite_file() {
    let packages = std::path::PathBuf::from(std::env::var_os("NETCATTY_SOURCE_PACKAGES").unwrap());
    let dir = packages.join("sqlite-file");
    let root = dir.join("profile");
    let original = dir.join("sample.sqlite");
    let copy = dir.join("copy.sqlite");
    let phase = std::env::var("NETCATTY_SQLITE_PHASE").unwrap();
    if phase == "external-revoke" {
        assert!(dir.join("test-revocation").is_file());
        let (app, shell, mut ui) = window(&root);
        let host = ui.read(|cx| {
            let profile = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
            views::controller(Some(profile), cx)
                .unwrap()
                .plugin_host_service()
        });
        assert!(host.plugins_root().starts_with(&root));
        ui.update(|_, cx| views::sync_vault_pages(cx));
        wait_for(&mut ui, |_| {
            host.permission_snapshot("com.binaricat.netcatty-database", "0.3.6")
                .is_ok()
        });
        host.revoke_grants("com.binaricat.netcatty-database")
            .unwrap();
        app.quit();
        return;
    }
    let saving = match phase.as_str() {
        "disconnect" | "save-race" | "transaction" | "quick-failure" | "save" | "conflict" | "wal" | "rollback" | "picker-revoke"
        | "pending-open" | "pending-save" | "idle-open" | "idle-save" => {
            std::fs::create_dir(&root).unwrap();
            true
        }
        "upgrade-relink" | "revoke" | "restore" | "snapshot" | "relink" | "reopen" | "cancel"
        | "duplicate" | "edit" | "verify" | "active" | "late" | "full" | "locked" | "retry" => {
            false
        }
        _ => panic!("unexpected SQLite phase"),
    };
    with_workbench(&packages, &root, saving, |page, app, storage| {
        if matches!(phase.as_str(), "active" | "late" | "full") {
            return failed_file_change(page, app, &dir, &phase);
        }
        if matches!(
            phase.as_str(),
            "pending-open" | "pending-save" | "idle-open" | "idle-save"
        ) {
            let registry = storage.with_file_name("file_bindings.json");
            let before = std::fs::read(&original).unwrap();
            press(page, "plugin-button-Open Local SQLite File");
            page.wait("pending file chooser", |_| app.did_prompt_for_paths());
            if phase.ends_with("-open") {
                revoke_in_other_process(&registry);
                let reply = || app.simulate_path_prompt_response(|_| Some(vec![original.clone()]));
                if phase == "pending-open" {
                    reply();
                }
                let revoked = std::time::Instant::now();
                page.wait("expired open dialog", |nodes| {
                    assert!(
                        revoked.elapsed() < std::time::Duration::from_secs(5),
                        "expired open request still waiting"
                    );
                    assert!(!registry.exists(), "late picker created a binding");
                    assert!(
                        !nodes.iter().any(|n| n.text.contains("Connected: sample")),
                        "late picker opened a file"
                    );
                    nodes
                        .iter()
                        .any(|n| n.text.contains("File handle unavailable"))
                });
                if phase == "idle-open" {
                    eprintln!("unanswered open revoked after {:?}", revoked.elapsed());
                    assert!(revoked.elapsed() < std::time::Duration::from_secs(5));
                    reply();
                }
                press(page, "plugin-button-Open Local SQLite File");
                page.wait("fresh file chooser", |_| app.did_prompt_for_paths());
            }
            app.simulate_path_prompt_response(|_| Some(vec![original.clone()]));
            editor(page, "-- Connected to sample (SQLite 3.49.1)");
            query(page, SELECT, "initial-value");
            if phase.ends_with("-save") {
                query(
                    page,
                    "UPDATE fixture SET title='pending-edit' WHERE id=1 RETURNING title",
                    "pending-edit",
                );
                start_save_as(page, app);
                assert!(registry.is_file());
                revoke_in_other_process(&registry);
                let reply = || app.simulate_new_path_selection(|_| Some(copy.clone()));
                if phase == "pending-save" {
                    reply();
                }
                let revoked = std::time::Instant::now();
                page.wait("expired save dialog", |nodes| {
                    assert!(
                        revoked.elapsed() < std::time::Duration::from_secs(5),
                        "expired save request still waiting"
                    );
                    assert!(!copy.exists(), "late picker published a file");
                    assert!(!registry.exists(), "late picker restored a binding");
                    nodes
                        .iter()
                        .any(|n| n.text.contains("File handle unavailable"))
                });
                if phase == "idle-save" {
                    eprintln!("unanswered save revoked after {:?}", revoked.elapsed());
                    assert!(revoked.elapsed() < std::time::Duration::from_secs(5));
                    reply();
                }
                query(page, SELECT, "pending-edit");
                save_as(page, app, Some(&dir.join("recovered.sqlite")));
                page.text("Saved recovered.sqlite");
                assert!(!copy.exists());
            }
            assert!(std::fs::read(&original).unwrap() == before);
            return;
        }
        if matches!(phase.as_str(), "revoke" | "picker-revoke") {
            let target = if phase == "revoke" {
                press(page, "plugin-button-sample");
                editor(page, LAST);
                &copy
            } else {
                press(page, "plugin-button-Open Local SQLite File");
                page.wait("first file chooser", |_| app.did_prompt_for_paths());
                app.simulate_path_prompt_response(|_| Some(vec![original.clone()]));
                editor(page, "-- Connected to sample (SQLite 3.49.1)");
                &original
            };
            query(
                page,
                "UPDATE fixture SET title='pending-edit' WHERE id=1 RETURNING title",
                "pending-edit",
            );
            let registry = storage.with_file_name("file_bindings.json");
            assert!(registry.is_file());
            let before = std::fs::read(target).unwrap();
            revoke_in_other_process(&registry);
            press(page, "plugin-button-Save SQLite File");
            page.wait("withdrawn file access", |nodes| {
                assert!(
                    std::fs::read(target).unwrap() == before,
                    "revoked file was overwritten"
                );
                nodes
                    .iter()
                    .any(|n| n.text.contains("File handle unavailable"))
            });
            assert!(
                page.ui
                    .debug_bounds("plugin-button-Save SQLite File")
                    .is_some()
            );
            query(page, SELECT, "pending-edit");
            save_as(page, app, Some(&dir.join("recovered.sqlite")));
            page.text("Saved recovered.sqlite");
            assert!(std::fs::read(target).unwrap() == before);
            return;
        }
        if phase == "upgrade-relink" {
            let before = std::fs::read(storage).unwrap();
            for cancel in [true, false] {
                press(page, "plugin-button-sample");
                page.wait("re-authorize SQLite after package replacement", |_| {
                    app.did_prompt_for_paths()
                });
                assert!(before == std::fs::read(storage).unwrap());
                app.simulate_path_prompt_response(|_| (!cancel).then(|| vec![copy.clone()]));
                if cancel {
                    page.wait("connection ready after cancelling selection", |nodes| {
                        let mut cards = nodes
                            .iter()
                            .filter(|n| {
                                n.kind == "Button"
                                    && (n.props["title"] == "sample" || n.text == "sample")
                            })
                            .peekable();
                        cards.peek().is_some() && cards.all(|n| n.props["disabled"] != true)
                    });
                }
            }
            editor(page, LAST);
            persist(page, storage, "sample", &[LAST]);
            return;
        }
        if phase == "snapshot" {
            press(page, "plugin-button-sample");
            // Reopening the file creates a new runtime handle. Database
            // saves the connection again even though it strips that handle.
            page.text("Private storage unavailable");
            assert!(!app.did_prompt_for_paths());
            std::fs::write(dir.join("writer-busy"), []).unwrap();
            wait_for(page.ui, |_| dir.join("writer-released").exists());
            press(page, "plugin-button-sample");
            editor(page, LAST);
            assert!(!app.did_prompt_for_paths());
            eprintln!("restored saved connection under lock and editor on retry");
            return;
        }
        if phase == "locked" {
            return failed_save_as(page, app, &dir, storage);
        }
        if phase == "cancel" {
            press(page, "plugin-button-Edit");
            page.wait("SQLite source in edit drawer", |all| {
                all.iter()
                    .any(|n| n.kind == "Select" && n.props["value"] == "file")
            });
            page.change("Select", |n| n.props["value"] == "file", "memory");
            press(page, "plugin-button-Close");
            wait_for(page.ui, |ui| {
                ui.debug_bounds("plugin-button-Close").is_none()
            });
            for _ in 0..20 {
                edit_file(page, app, &original, false);
            }
        }
        if phase == "duplicate" {
            // Open the workbench so the welcome card with the same name is gone.
            press(page, "plugin-button-sample");
            editor(page, "SELECT title FROM fixture WHERE id=1");
            connection_action(page, "plugin-button-sample", "plugin-button-Duplicate");
            page.text("sample (Copy)");
            connection_action(page, "plugin-button-sample (Copy)", "plugin-button-Delete");
            page.text("Deleted sample (Copy)");
        }
        if phase == "edit" {
            edit_file(page, app, &original, true);
        }
        if !saving {
            if phase != "duplicate" {
                press(page, "plugin-button-sample");
            }
            if phase == "relink" {
                page.wait("re-select moved file", |_| app.did_prompt_for_paths());
                app.simulate_path_prompt_response(|_| Some(vec![dir.join("moved.sqlite")]));
            }
            editor(page, if phase == "restore" { LAST } else { SELECT });
            query(
                page,
                SELECT,
                if phase == "retry" {
                    "exported"
                } else if phase == "edit" || phase == "verify" {
                    "first-write"
                } else if phase == "restore" {
                    "outside-change"
                } else {
                    "moved-value"
                },
            );
            persist(page, storage, "sample", &[SELECT]);
            assert!(!app.did_prompt_for_paths());
            return;
        }
        if phase == "quick-failure" {
            let pick = |page: &mut Live<'_>| {
                press(page, "plugin-button-Open Local SQLite File");
                page.wait("open chooser", |_| app.did_prompt_for_paths());
                app.simulate_path_prompt_response(|_| Some(vec![original.clone()]));
            };
            // Hold the profile write lock only while the first picker result is processed.
            wait_for(page.ui, |ui| {
                ui.debug_bounds("plugin-button-Open Local SQLite File")
                    .is_some()
            });
            let lock = std::fs::File::options()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(storage.with_file_name(".storage.lock"))
                .unwrap();
            lock.try_lock().unwrap();
            pick(page);
            page.wait("private storage unavailable", |nodes| {
                nodes
                    .iter()
                    .any(|n| n.text.contains("Private storage unavailable"))
            });
            drop(lock);
            let registry = storage.with_file_name("file_bindings.json");
            if registry.exists() {
                let records: Value =
                    serde_json::from_slice(&std::fs::read(registry).unwrap()).unwrap();
                assert!(
                    records["entries"].as_object().unwrap().is_empty(),
                    "failed quick open retained a SQLite file grant"
                );
            }
            pick(page);
            editor(page, "-- Connected to sample (SQLite 3.49.1)");
            query(page, SELECT, "initial-value");
            query(
                page,
                "UPDATE fixture SET title='retry-ok' WHERE id=1 RETURNING title",
                "retry-ok",
            );
            press(page, "plugin-button-Save SQLite File");
            page.text("Saved sample.sqlite");
            return;
        }
        let initial = std::fs::read(&original).unwrap();
        for cancel in [true, false] {
            press(page, "plugin-button-Open Local SQLite File");
            page.wait("open chooser", |_| app.did_prompt_for_paths());
            app.simulate_path_prompt_response(|opts| {
                assert!(opts.files && !opts.directories && !opts.multiple);
                (!cancel).then(|| vec![original.clone()])
            });
        }
        if matches!(phase.as_str(), "wal" | "rollback") {
            page.wait("reject incomplete SQLite main file", |nodes| {
                assert!(
                    !nodes.iter().any(|n| n.text.contains("Connected: sample")),
                    "Database connected to a main file with a pending {phase} journal"
                );
                nodes
                    .iter()
                    .any(|n| n.text.contains("SQLite journal is active"))
            });
            assert!(!storage.with_file_name("file_bindings.json").exists());
            let signal = |page: &mut Live<'_>, name: &str| {
                std::fs::write(dir.join(name), []).unwrap();
                wait_for(page.ui, |_| dir.join(format!("{name}.ready")).exists());
            };
            signal(page, "checkpoint");
            press(page, "plugin-button-Open Local SQLite File");
            page.wait("retry after checkpoint or rollback", |_| {
                app.did_prompt_for_paths()
            });
            app.simulate_path_prompt_response(|_| Some(vec![original.clone()]));
            editor(page, "-- Connected to sample (SQLite 3.49.1)");
            query(page, SELECT, "checkpointed");
            query(
                page,
                "UPDATE fixture SET title='plugin-work' WHERE id=1 RETURNING title",
                "plugin-work",
            );
            signal(page, "commit");
            let main = std::fs::read(&original).unwrap();
            press(page, "plugin-button-Save SQLite File");
            page.wait("reject replacing a live database", |nodes| {
                assert!(!nodes.iter().any(|n| n.text == "Saved sample.sqlite"));
                nodes
                    .iter()
                    .any(|n| n.text.contains("SQLite database is in use"))
            });
            assert!(main == std::fs::read(&original).unwrap());
            assert!(
                page.ui
                    .debug_bounds("plugin-button-Save SQLite File")
                    .is_some()
            );
            query(page, SELECT, "plugin-work");
            save_as(page, app, Some(&copy));
            page.text("Saved copy.sqlite");
            return;
        }
        editor(page, "-- Connected to sample (SQLite 3.49.1)");
        query(
            page,
            "SELECT title FROM fixture WHERE id=1",
            "initial-value",
        );
        query(
            page,
            "UPDATE fixture SET title='first-write' WHERE id=1 RETURNING title",
            "first-write",
        );
        assert!(initial == std::fs::read(&original).unwrap());
        if phase == "disconnect" {
            for approve in [false, true] {
                connection_action(page, "plugin-button-sample", "plugin-button-Disconnect");
                wait_for(page.ui, |ui| {
                    assert!(ui.debug_bounds("plugin-button-Cmd/Ctrl + Enter").is_some(),
                        "SQLite disconnected with unsaved edits before confirmation");
                    ui.debug_bounds("plugin-approve").is_some()
                });
                page.ui.read(|cx| {
                    let shell = page.shell.read(cx);
                    let request = shell.plugin_prompts.front().unwrap()
                        .fixture_confirmation("com.binaricat.netcatty-database");
                    assert_eq!(request["destructive"], true);
                    assert_eq!(request["confirmLabel"], "Discard and disconnect");
                    assert!(request["message"].as_str().unwrap().contains("sample"));
                });
                press(page, if approve { "plugin-approve" } else { "plugin-cancel" });
                wait_for(page.ui, |ui| ui.debug_bounds("plugin-approve").is_none());
                if !approve {
                    query(page, "SELECT 'retained-' || title FROM fixture", "retained-first-write");
                    connection_action(page, "plugin-button-sample", "plugin-button-Delete");
                    page.text("Disconnect SQLite before deleting this connection.");
                    press(page, "plugin-button-Save SQLite File");
                    page.text("Saved sample.sqlite");
                    query(page, "UPDATE fixture SET title='discard-me' WHERE id=1 RETURNING title", "discard-me");
                }
            }
            wait_for(page.ui, |ui| ui.debug_bounds("plugin-button-Cmd/Ctrl + Enter").is_none());
            press(page, "plugin-button-sample");
            wait_for(page.ui, |ui| ui.debug_bounds("plugin-button-Cmd/Ctrl + Enter").is_some());
            query(page, "SELECT 'reopened-' || title FROM fixture", "reopened-first-write");
            assert!(page.ui.debug_bounds("plugin-button-Save SQLite File").is_none());
            connection_action(page, "plugin-button-sample", "plugin-button-Disconnect");
            wait_for(page.ui, |ui| {
                assert!(ui.debug_bounds("plugin-approve").is_none());
                ui.debug_bounds("plugin-button-Cmd/Ctrl + Enter").is_none()
            });
            return;
        }
        if phase == "save-race" {
            start_save_as(page, app);
            query(page, "UPDATE fixture SET title='newer-edit' WHERE id=1 RETURNING title", "newer-edit");
            assert!(app.did_prompt_for_new_path());
            app.simulate_new_path_selection(|_| Some(copy.clone()));
            page.text("Saved copy.sqlite");
            let exported = std::fs::read(&copy).unwrap();
            std::fs::write(dir.join("snapshot.sqlite"), &exported).unwrap();
            query(page, "SELECT 'live-' || title FROM fixture", "live-newer-edit");
            assert!(page.ui.debug_bounds("plugin-button-Save SQLite File").is_some(),
                "late save cleared a newer edit");
            press(page, "plugin-button-Save SQLite File");
            page.wait("newer edit written to new file", |nodes| {
                std::fs::read(&copy).is_ok_and(|data| data != exported)
                    && !nodes.iter().any(|n| n.text == "Unsaved")
            });
            assert!(initial == std::fs::read(&original).unwrap());
            return;
        }
        if phase == "transaction" {
            press(page, "plugin-button-Toggle Auto / Manual Transaction Mode");
            press(page, "plugin-button-Begin");
            page.text("Transaction begin");
            query(page, "UPDATE fixture SET title='pending-tx' WHERE id=1 RETURNING title", "pending-tx");
            press(page, "plugin-button-Save SQLite File");
            page.wait("reject save while transaction is open", |nodes| {
                assert!(!nodes.iter().any(|n| n.text == "Saved sample.sqlite"),
                    "SQLite reported success while discarding an active transaction");
                nodes.iter().any(|n| n.text.contains("Commit or roll back"))
            });
            assert!(initial == std::fs::read(&original).unwrap());
            query(page, "SELECT 'retained-' || title FROM fixture", "retained-pending-tx");
            press(page, "plugin-button-Commit");
            page.text("Transaction commit");
            press(page, "plugin-button-Save SQLite File");
            page.text("Saved sample.sqlite");
            query(page, "SELECT 'fk-' || foreign_keys FROM pragma_foreign_keys", "fk-1");
            return;
        }
        if phase == "conflict" {
            // A second SQLite connection commits while the plugin has unsaved work.
            let python = std::env::var_os("NETCATTY_SQLITE_PYTHON").unwrap();
            let status = std::process::Command::new(python)
                .args([
                    "-I",
                    "-c",
                    r#"
import sqlite3, sys
with sqlite3.connect(sys.argv[1]) as db:
    db.execute("UPDATE fixture SET title='outside-write' WHERE id=1")
"#,
                ])
                .arg(&original)
                .status()
                .unwrap();
            assert!(status.success());
            let external = std::fs::read(&original).unwrap();
            assert!(initial != external);
            press(page, "plugin-button-Save SQLite File");
            page.wait("detect external modification", |nodes| {
                assert!(
                    !nodes.iter().any(|n| n.text == "Saved sample.sqlite"),
                    "stale in-memory SQLite copy overwrote a newer commit"
                );
                nodes
                    .iter()
                    .any(|n| n.text.contains("File changed on disk"))
            });
            assert!(external == std::fs::read(&original).unwrap());
            assert!(
                page.ui
                    .debug_bounds("plugin-button-Save SQLite File")
                    .is_some()
            );
            query(page, SELECT, "first-write");
            save_as(page, app, Some(&copy));
            page.text("Saved copy.sqlite");
            assert!(external == std::fs::read(&original).unwrap());
            return;
        }
        press(page, "plugin-button-Save SQLite File");
        page.text("Saved sample.sqlite");
        let first = std::fs::read(&original).unwrap();
        assert!(initial != first);
        query(
            page,
            "UPDATE fixture SET title='unsaved' WHERE id=1 RETURNING title",
            "unsaved",
        );
        save_as(page, app, None);
        assert!(first == std::fs::read(&original).unwrap() && !copy.exists());
        save_as(page, app, Some(&copy));
        page.text("Saved copy.sqlite");
        let exported = std::fs::read(&copy).unwrap();
        query(page, LAST, "copy-only");
        press(page, "plugin-button-Save SQLite File");
        page.wait("copy updated", |_| {
            std::fs::read(&copy).is_ok_and(|b| b != exported)
        });
        assert!(first == std::fs::read(&original).unwrap());
        persist(page, storage, "sample", &[LAST]);
    });
}

#[core::prelude::v1::test]
#[ignore = "requires the Database package and Python sqlite3"]
fn sqlite_dictionary_large_schema() {
    let packages = std::path::PathBuf::from(std::env::var_os("NETCATTY_SOURCE_PACKAGES").unwrap());
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("sample.sqlite");
    let root = dir.path().join("profile");
    std::fs::create_dir(&root).unwrap();
    let status = std::process::Command::new("python3")
        .args([
            "-I",
            "-B",
            "-c",
            r#"
import sqlite3, sys
with sqlite3.connect(sys.argv[1]) as db:
    for i in range(65):
        db.execute(f"CREATE TABLE fixture_{i:03d}(id INTEGER PRIMARY KEY, label_{i:03d} TEXT)")
"#,
        ])
        .arg(&original)
        .status()
        .unwrap();
    assert!(status.success());
    let count = if std::env::var("NETCATTY_LARGE_SCHEMA_CONTROL").as_deref() == Ok("1") {
        60
    } else {
        65
    };
    with_workbench(&packages, &root, true, |page, app, _| {
        press(page, "plugin-button-Open Local SQLite File");
        page.wait("file chooser", |_| app.did_prompt_for_paths());
        app.simulate_path_prompt_response(|_| Some(vec![original.clone()]));
        editor(page, "-- Connected to sample (SQLite 3.49.1)");
        press(page, "plugin-button-Workbench Tools");
        press(page, "plugin-button-Data Dictionary & Models");
        for attempt in 0..2 {
            if attempt == 1 {
                press(page, "plugin-button-Reload");
            }
            page.wait("dictionary preview", |nodes| {
                nodes.iter().any(|n| {
                    n.kind == "Textarea"
                        && n.props["value"].as_str().is_some_and(|s| {
                            s.contains("# Data Dictionary:")
                                && s.matches("## fixture_").count() == count
                        })
                })
            });
            let path = dir.path().join(format!("dictionary-{attempt}.md"));
            press(page, "plugin-button-Export .md");
            page.wait("export chooser", |_| app.did_prompt_for_new_path());
            app.simulate_new_path_selection(|_| Some(path.clone()));
            page.wait("written dictionary", |_| {
                std::fs::read_to_string(&path)
                    .is_ok_and(|s| s.matches("## fixture_").count() == count)
            });
            let saved = std::fs::read_to_string(path).unwrap();
            for i in 0..65 {
                assert_eq!(saved.contains(&format!("## fixture_{i:03}")), i < count);
                assert_eq!(saved.contains(&format!("label_{i:03}")), i < count);
            }
            eprintln!("verified {count}/65 tables in dictionary export {attempt}");
        }
    });
}

#[core::prelude::v1::test]
#[ignore = "requires the Database package and Python sqlite3 with FTS5"]
fn sqlite_dictionary_unreadable_table() {
    let packages = std::path::PathBuf::from(std::env::var_os("NETCATTY_SOURCE_PACKAGES").unwrap());
    let control = std::env::var("NETCATTY_FTS_CONTROL").as_deref() == Ok("1");
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("sample.sqlite");
    let root = dir.path().join("profile");
    std::fs::create_dir(&root).unwrap();
    // sql.js 1.14.1 can enumerate this file but cannot read FTS5 metadata.
    let status = std::process::Command::new("python3")
        .args([
            "-I",
            "-B",
            "-c",
            r#"
import sqlite3, sys
with sqlite3.connect(sys.argv[1]) as db:
    db.execute("CREATE TABLE accessible(id INTEGER PRIMARY KEY, label TEXT)")
    db.execute("CREATE VIRTUAL TABLE unavailable USING fts5(body)")
"#,
        ])
        .arg(&original)
        .status()
        .unwrap();
    assert!(status.success());
    let before = std::fs::read(&original).unwrap();
    with_workbench(&packages, &root, true, |page, app, _| {
        press(page, "plugin-button-Open Local SQLite File");
        page.wait("file chooser", |_| app.did_prompt_for_paths());
        app.simulate_path_prompt_response(|_| Some(vec![original.clone()]));
        editor(page, "-- Connected to sample (SQLite 3.49.1)");
        press(page, "plugin-button-Workbench Tools");
        press(page, "plugin-button-Data Dictionary & Models");
        let preview = |nodes: &[&Node]| {
            nodes.iter().any(|n| {
                n.kind == "Textarea"
                    && n.props["value"].as_str().is_some_and(|s| {
                        s.contains("## accessible")
                            && !s.lines().any(|line| line == "## unavailable")
                    })
            })
        };
        page.wait("partial dictionary", preview);
        let warning =
            "Unreadable tables (1) include unavailable. Dictionary copy and export are disabled.";
        if control {
            press(page, "plugin-button-Export .md");
            page.wait("original allows incomplete export", |_| {
                app.did_prompt_for_new_path()
            });
            let path = dir.path().join("partial.md");
            app.simulate_new_path_selection(|_| Some(path.clone()));
            page.wait("original omits virtual table", |_| {
                std::fs::read_to_string(&path).is_ok_and(|s| {
                    s.contains("## accessible") && !s.lines().any(|l| l == "## unavailable")
                })
            });
            return;
        }
        let disabled =
            |nodes: &[&Node]| {
                preview(nodes) && nodes.iter().any(|n| n.text == warning) && nodes.iter().any(|n| {
                    n.text
                        == "This SQLite engine does not support FTS5. Reloading cannot enable it."
                }) && ["Copy", "Export .md"].iter().all(|label| {
                    nodes.iter().any(|n| {
                        n.kind == "Button"
                            && n.props["title"] == *label
                            && n.props["disabled"] == true
                    })
                })
            };
        page.wait("partial export and copy disabled", disabled);
        press(page, "plugin-button-Copy");
        press(page, "plugin-button-Export .md");
        press(page, "plugin-button-Model Code (8 formats)");
        page.wait("readable table model", |nodes| {
            nodes.iter().any(|n| {
                n.kind == "Textarea"
                    && n.props["value"]
                        .as_str()
                        .is_some_and(|s| s.contains("export interface Accessible"))
            })
        });
        assert!(!app.did_prompt_for_new_path());
        press(page, "plugin-button-Save Accessible.ts");
        page.wait("model save chooser", |_| app.did_prompt_for_new_path());
        let model = dir.path().join("Accessible.ts");
        app.simulate_new_path_selection(|_| Some(model.clone()));
        page.wait("saved readable table model", |_| {
            std::fs::read_to_string(&model)
                .is_ok_and(|s| s.contains("export interface Accessible") && s.contains("label"))
        });
        press(page, "plugin-button-Data Dictionary");
        page.wait("partial export remains disabled", disabled);
        press(page, "plugin-button-Reload");
        page.wait("unavailable table still reported", disabled);
    });
    assert_eq!(std::fs::read(&original).unwrap(), before);
}
