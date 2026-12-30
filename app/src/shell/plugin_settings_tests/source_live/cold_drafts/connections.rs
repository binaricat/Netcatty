//! Exercise the original Welcome page with private files and fresh GPUI processes.
use super::*;
use std::fs;

fn import(page: &mut Live<'_>, app: &TestAppContext, path: Option<&Path>) {
    press(page, "plugin-button-Import JSON / DBeaver");
    page.wait("connections chooser", |_| app.did_prompt_for_paths());
    app.simulate_path_prompt_response(|options| {
        assert!(options.files && !options.multiple && !options.directories);
        path.map(|file| vec![file.to_owned()])
    });
}

fn export(page: &mut Live<'_>, app: &TestAppContext, path: Option<&Path>) {
    press(page, "plugin-button-Export Connections");
    page.wait("export destination", |_| app.did_prompt_for_new_path());
    app.simulate_new_path_selection(|_| path.map(Path::to_owned));
}

fn stored(path: &Path) -> Vec<Value> {
    let store: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    serde_json::from_str(store["netcatty.database.connections.v1"].as_str().unwrap()).unwrap()
}

fn check(rows: &[Value]) {
    assert_eq!(rows.len(), 2);
    let pg = rows.iter().find(|c| c["engine"] == "postgres").unwrap();
    assert_eq!(pg["name"], "杭州报表");
    assert_eq!(pg["group"], "分析");
    assert_eq!(pg["database"], "metrics");
    assert_eq!(pg["host"], "report.invalid");
    assert_eq!(pg["port"], 7543);
    assert_eq!(pg["username"], "reader");
    assert_eq!(pg["readOnly"], true);
    let local = rows.iter().find(|c| c["engine"] == "sqlite").unwrap();
    assert_eq!(local["name"], "本地样本");
    assert_eq!(local["sqliteFileName"], "demo.sqlite");
    assert_eq!(local["sqliteMode"], "file");
    assert_ne!(pg["id"], local["id"]);
    for row in rows {
        assert!(!row["id"].as_str().unwrap().is_empty());
        assert_eq!(row["hasPassword"], false);
        assert!(row.get("password").is_none());
        assert!(row.get("sqliteFileHandleId").is_none());
        assert!(row.get("sqliteFileBindingToken").is_none());
        assert!(row["sshTunnel"].get("hostBindingToken").is_none());
        assert!(!row.to_string().contains("fixture-private"));
    }
}

#[::core::prelude::v1::test]
#[ignore = "three processes via scripts/test-plugin-react-source.sh"]
fn original_connection_transfer() {
    let packages = std::path::PathBuf::from(std::env::var_os("NETCATTY_SOURCE_PACKAGES").unwrap());
    let dir = std::path::PathBuf::from(std::env::var_os("NETCATTY_TRANSFER_ROOT").unwrap());
    let phase = std::env::var("NETCATTY_TRANSFER_PHASE").unwrap();
    let bundle = dir.join("connections.json");
    let root = dir.join(if phase == "restore" {
        "recipient"
    } else {
        "source"
    });
    if phase != "export" {
        fs::create_dir(&root).unwrap();
    }
    with_workbench(&packages, &root, phase != "export", |page, app, path| {
        wait_for(page.ui, |ui| {
            ui.debug_bounds("plugin-button-Import JSON / DBeaver")
                .is_some()
        });
        match phase.as_str() {
            "import" => {
                page.text("No connections yet");
                import(page, app, None);
                let file = dir.join("data-sources.json");
                fs::write(&file, r#"{"connections":{}}"#).unwrap();
                import(page, app, Some(&file));
                page.text("No valid connections found in file");
                let dbeaver = json!({"connections":{"db1":{
                    "provider":"postgresql","name":"杭州报表","folder":"分析","read-only":true,
                    "configuration":{"host":"report.invalid","port":"7543","database":"metrics",
                        "user":"reader","password":"fixture-private-password"}
                }}});
                fs::write(&file, dbeaver.to_string()).unwrap();
                import(page, app, Some(&file));
                page.text("Imported 1 connection(s)");
                page.text("杭州报表");
                let one = stored(path);
                assert_eq!(one.len(), 1);
                import(page, app, Some(&file));
                page.text("Imported 0 connection(s)");
                assert_eq!(stored(path), one);
                let native = dir.join("native.json");
                fs::write(&native, json!([{
                    "id":"fixture-private-id","engine":"sqlite","name":"本地样本",
                    "sqliteMode":"file","sqliteFileName":"demo.sqlite",
                    "sqliteFileHandleId":"fixture-private-handle","sqliteFileBindingToken":"fixture-private-file",
                    "password":"fixture-private-password","hasPassword":true,
                    "sshTunnel":{"hostBindingToken":"fixture-private-host"}
                }]).to_string()).unwrap();
                import(page, app, Some(&native));
                page.text("本地样本");
                page.wait("both connections saved", |_| stored(path).len() == 2);
                check(&stored(path));
            }
            "export" => {
                page.text("杭州报表");
                page.text("本地样本");
                let rows = stored(path);
                check(&rows);
                export(page, app, None);
                assert!(!bundle.exists());
                export(page, app, Some(&bundle));
                page.text("Exported 2 connections");
                let data: Value = serde_json::from_slice(&fs::read(&bundle).unwrap()).unwrap();
                assert_eq!(data["format"], "netcatty-database-connections");
                assert_eq!(data["version"], 1);
                let exported = data["connections"].as_array().unwrap();
                check(exported);
                for row in &rows {
                    assert!(exported
                        .iter()
                        .any(|c| c["id"] == row["id"] && c["name"] == row["name"]));
                }
            }
            "restore" => {
                page.text("No connections yet");
                import(page, app, Some(&bundle));
                page.text("Imported 2 connection(s)");
                page.text("杭州报表");
                page.text("本地样本");
                let rows = stored(path);
                check(&rows);
                let data: Value = serde_json::from_slice(&fs::read(&bundle).unwrap()).unwrap();
                for row in data["connections"].as_array().unwrap() {
                    assert!(rows.iter().all(|new| new["id"] != row["id"]));
                }
                import(page, app, Some(&bundle));
                page.text("Imported 0 connection(s)");
                assert_eq!(stored(path), rows);
            }
            _ => panic!("unknown transfer phase"),
        }
        assert!(!path.with_file_name("file_bindings.json").exists());
        eprintln!("connections: {phase} verified");
    });
}

const INTEGRITY: &str = "shell::plugin_settings_tests::source_live::cold_drafts::connections::connection_import_integrity";

fn second_window(phase: &str) {
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            INTEGRITY,
            "--test-threads=1",
            "--nocapture",
        ])
        .env("NETCATTY_TRANSFER_PHASE", phase)
        .status()
        .unwrap();
    assert!(status.success());
}

#[::core::prelude::v1::test]
#[ignore = "requires disposable transfer root and comparison package"]
fn connection_import_integrity() {
    let packages = std::path::PathBuf::from(std::env::var_os("NETCATTY_SOURCE_PACKAGES").unwrap());
    let dir = std::path::PathBuf::from(std::env::var_os("NETCATTY_TRANSFER_ROOT").unwrap());
    let phase = std::env::var("NETCATTY_TRANSFER_PHASE").unwrap();
    let fresh = matches!(phase.as_str(), "batch" | "conflict" | "identity");
    let root = dir.join(match phase.as_str() {
        "batch" => "batch",
        "identity" | "reimport" => "identity",
        _ => "shared",
    });
    if fresh {
        fs::create_dir(&root).unwrap();
    }
    let pending = dir.join("pending.json");
    with_workbench(&packages, &root, fresh, |page, app, path| {
        wait_for(page.ui, |ui| {
            ui.debug_bounds("plugin-button-Import JSON / DBeaver")
                .is_some()
        });
        let row = |name: &str, host: &str| json!({"engine":"postgres","name":name,"host":host,"port":5432});
        match phase.as_str() {
            "batch" => {
                let file = dir.join("batch.json");
                // Both name and IPv6 host may contain a colon.
                let first = row("分析:2001", "db8::1");
                fs::write(&file, json!([first]).to_string()).unwrap();
                import(page, app, Some(&file));
                page.text("Imported 1 connection(s)");
                let original = stored(path);
                let other = row("分析", "2001:db8::1");
                let repeated = row("重复", "reports.invalid");
                fs::write(&file, json!([first, other, repeated, repeated]).to_string()).unwrap();
                import(page, app, Some(&file));
                page.text("Imported 2 connection(s)");
                let rows = stored(path);
                let names: Vec<_> = rows.iter().map(|r| r["name"].as_str().unwrap()).collect();
                eprintln!("batch saved names {names:?}");
                assert_eq!(names, ["分析:2001", "分析", "重复"]);
                assert_eq!(rows[0], original[0]);
                assert_eq!(rows[1]["host"], "2001:db8::1");
                assert_ne!(rows[1]["id"], rows[2]["id"]);
                page.text("分析");
            }
            "identity" | "reimport" => {
                let file = dir.join("identities.json");
                let bundle = dir.join("identities-export.json");
                if fresh {
                    let mut base = row("同名", "reports.invalid");
                    base["engine"] = json!("gaussdb");
                    base["variant"] = json!("gaussdb-dws");
                    base["database"] = json!("reports");
                    base["username"] = json!("reader");
                    base["schema"] = json!("public");
                    fs::write(&file, json!([base]).to_string()).unwrap();
                    import(page, app, Some(&file));
                    page.text("Imported 1 connection(s)");
                    let original = stored(path);
                    let mut batch = vec![base.clone()];
                    for (key, value) in [
                        ("username", json!("auditor")),
                        ("database", json!("archive")),
                        ("schema", json!("sales")),
                        ("variant", json!("gaussdb-mysql")),
                        ("readOnly", json!(true)),
                        ("sshTunnel", json!({"enabled":true,"hostLabel":"relay"})),
                    ] {
                        let mut other = base.clone();
                        other[key] = value;
                        batch.push(other.clone());
                        batch.push(other);
                    }
                    fs::write(&file, json!(batch).to_string()).unwrap();
                    import(page, app, Some(&file));
                    page.wait("distinct connection count", |all| {
                        all.iter().any(|n| n.text == "Imported 6 connection(s)" || n.text == "Imported 0 connection(s)")
                    });
                    let rows = stored(path);
                    assert_eq!(rows.len(), 7, "same-name connection variants were lost");
                    assert_eq!(rows[0], original[0]);
                    assert_eq!(rows[1]["username"], "auditor");
                    assert_eq!(rows[2]["database"], "archive");
                    assert_eq!(rows[3]["schema"], "sales");
                    assert_eq!(rows[4]["variant"], "gaussdb-mysql");
                    assert_eq!(rows[5]["readOnly"], true);
                    assert_eq!(rows[6]["sshTunnel"]["hostLabel"], "relay");
                    export(page, app, Some(&bundle));
                    page.text("Exported 7 connections");
                } else {
                    page.text("同名");
                    let previous = stored(path);
                    assert_eq!(previous.len(), 7);
                    import(page, app, Some(&bundle));
                    page.text("Imported 0 connection(s)");
                    assert_eq!(stored(path), previous);
                }
            }
            "conflict" => {
                page.text("No connections yet");
                fs::write(
                    &pending,
                    json!([row("待导入", "pending.invalid")]).to_string(),
                )
                .unwrap();
                press(page, "plugin-button-Import JSON / DBeaver");
                page.wait("pending import chooser", |_| app.did_prompt_for_paths());
                second_window("other");
                let external = stored(path);
                assert_eq!(external[0]["name"], "外部提交");
                app.simulate_path_prompt_response(|_| Some(vec![pending.clone()]));
                let conflict = "Connections changed elsewhere. Reopen the workbench and retry.";
                page.wait("stale import rejected", |all| {
                    assert!(
                        !all.iter().any(|n| n.text == "Imported 1 connection(s)"),
                        "stale import reported success, persisted rows: {:?}",
                        stored(path)
                    );
                    all.iter().any(|n| n.text == conflict)
                });
                assert_eq!(stored(path), external);
                page.text("No connections yet");
            }
            "other" => {
                page.text("No connections yet");
                let file = dir.join("other.json");
                fs::write(&file, json!([row("外部提交", "other.invalid")]).to_string()).unwrap();
                import(page, app, Some(&file));
                page.text("Imported 1 connection(s)");
            }
            "retry" => {
                page.text("外部提交");
                let previous = stored(path);
                import(page, app, Some(&pending));
                page.text("Imported 1 connection(s)");
                page.text("待导入");
                let rows = stored(path);
                assert_eq!(rows.len(), 2);
                assert_eq!(rows[0], previous[0]);
                assert_eq!(rows[1]["name"], "待导入");
            }
            _ => panic!("unknown integrity phase"),
        }
        eprintln!("connection import integrity: {phase} verified");
    });
    if phase == "conflict" {
        second_window("retry");
    } else if phase == "identity" {
        second_window("reimport");
    }
}

#[::core::prelude::v1::test]
#[ignore = "requires disposable transfer root and comparison package"]
fn connection_file_cycles() {
    let packages = std::path::PathBuf::from(std::env::var_os("NETCATTY_SOURCE_PACKAGES").unwrap());
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("profile");
    fs::create_dir(&root).unwrap();
    with_workbench(&packages, &root, true, |page, app, path| {
        wait_for(page.ui, |ui| {
            ui.debug_bounds("plugin-button-Import JSON / DBeaver")
                .is_some()
        });
        let input = dir.path().join("in.json");
        let output = dir.path().join("out.json");
        // Exercise the empty-list early return before exceeding the runtime's
        // 16-handle budget separately in each direction.
        fs::write(&input, "[]").unwrap();
        import(page, app, Some(&input));
        page.text("No valid connections found in file");
        for round in 1..=20 {
            let name = format!("连接-{round:02}");
            fs::write(
                &input,
                json!([{"engine":"postgres","name":name,"host":"offline.invalid"}]).to_string(),
            )
            .unwrap();
            import(page, app, Some(&input));
            let expect = |page: &mut Live<'_>, label: &str| {
                page.wait(label, |all| {
                    assert!(
                        !all.iter()
                            .any(|n| n.text.contains("Too many open file handles")),
                        "file handles exhausted at {round}: {label}"
                    );
                    all.iter().any(|n| n.text == label)
                });
            };
            expect(page, &name);
            wait_for(page.ui, |_| path.exists() && stored(path).len() == round);
            export(page, app, Some(&output));
            expect(page, &format!("Exported {round} connections"));
            let data: Value = serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
            let rows = data["connections"].as_array().unwrap();
            assert_eq!(rows.len(), round);
            assert_eq!(rows.last().unwrap()["name"], name);
            fs::remove_file(&output).unwrap();
            eprintln!("connection cycle {round}: import and export verified");
        }
        assert!(!path.with_file_name("file_bindings.json").exists());
    });
}

#[::core::prelude::v1::test]
#[ignore = "requires a Database package and disposable workbench"]
fn sql_file_cycles() {
    let packages = std::path::PathBuf::from(std::env::var_os("NETCATTY_SOURCE_PACKAGES").unwrap());
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("profile");
    fs::create_dir(&root).unwrap();
    with_workbench(&packages, &root, true, |page, app, path| {
        press(page, "plugin-button-Launch Sample SQLite");
        editor(page, "-- Connected to Sample SQLite (SQLite 3.49.1)");
        for round in 1..=20 {
            let input = dir.path().join(format!("source-{round}.sql"));
            let output = dir.path().join(format!("copy-{round}.sql"));
            let sql = format!("-- 测试 {round}\nSELECT 'script-{round}' AS marker");
            fs::write(&input, &sql).unwrap();
            press(page, "plugin-button-Open .sql");
            page.wait("open script", |_| app.did_prompt_for_paths());
            app.simulate_path_prompt_response(|_| Some(vec![input.clone()]));
            editor(page, &sql);
            let changed = format!("{sql} LIMIT 1");
            page.change("Textarea", |n| n.props["retainedKeys"].is_array(), &changed);
            editor(page, &changed);
            press(page, "plugin-button-Save .sql");
            page.wait("save script", |_| app.did_prompt_for_new_path());
            app.simulate_new_path_selection(|_| Some(output.clone()));
            page.text(&format!("Saved copy-{round}.sql"));
            assert_eq!(fs::read_to_string(&output).unwrap(), changed);
            assert_eq!(fs::read_to_string(&input).unwrap(), sql);
            eprintln!("SQL cycle {round}: open, edit and save verified");
        }
        press(page, RUN);
        page.text("script-20");
        assert!(!path.with_file_name("file_bindings.json").exists());
    });
}

#[::core::prelude::v1::test]
#[ignore = "three fresh processes via gauss-variant.py, loopback only"]
fn gauss_connection_transfer() {
    let packages = std::path::PathBuf::from(std::env::var_os("NETCATTY_SOURCE_PACKAGES").unwrap());
    let dir = std::path::PathBuf::from(std::env::var_os("NETCATTY_TRANSFER_ROOT").unwrap());
    let phase = std::env::var("NETCATTY_TRANSFER_PHASE").unwrap();
    let port: u16 = std::env::var("NETCATTY_GAUSS_PORT").unwrap().parse().unwrap();
    assert!(port >= 1024);
    let bundle = dir.join("connections.json");
    let root = dir.join(if phase == "restore" { "recipient" } else { "source" });
    if phase != "export" {
        fs::create_dir(&root).unwrap();
    }
    let check = |rows: &[Value]| {
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row["engine"], "gaussdb");
        assert_eq!(row["variant"], "gaussdb-mysql");
        assert_eq!(row["port"], port);
        assert_eq!(row["host"], "127.0.0.1");
        assert_eq!(row["readOnly"], true);
        assert_eq!(row["hasPassword"], false);
        assert!(!row.to_string().contains("fixture-private"));
    };
    with_workbench(&packages, &root, phase != "export", |page, app, path| {
        page.endpoint = format!("tcp://127.0.0.1:{port}");
        wait_for(page.ui, |ui| {
            ui.debug_bounds("plugin-button-Import JSON / DBeaver").is_some()
        });
        match phase.as_str() {
            "import" => {
                let file = dir.join("data-sources.json");
                let data = json!({"connections":{"sample":{
                    "provider":"gaussdb","driver":"mysql","name":"分库验证","read-only":true,
                    "configuration":{"host":"127.0.0.1","port":port.to_string(),
                        "user":"reader","database":"probe","password":"fixture-private"}
                }}});
                fs::write(&file, data.to_string()).unwrap();
                import(page, app, Some(&file));
                page.text("Imported 1 connection(s)");
            }
            "export" => {
                page.text("分库验证");
                export(page, app, Some(&bundle));
                page.text("Exported 1 connections");
                let data: Value = serde_json::from_slice(&fs::read(&bundle).unwrap()).unwrap();
                check(data["connections"].as_array().unwrap());
            }
            "restore" => {
                import(page, app, Some(&bundle));
                page.text("Imported 1 connection(s)");
            }
            _ => panic!("unexpected transfer phase"),
        }
        page.text("分库验证");
        check(&stored(path));
        if phase != "import" {
            press(page, "plugin-button-Edit");
            page.wait("restored GaussDB for MySQL", |all| {
                all.iter().any(|n| n.kind == "Select" && n.props["value"] == "gaussdb-mysql")
                    && all.iter().any(|n| n.kind == "Input" && n.props["value"] == port.to_string())
            });
            press(page, "plugin-button-Test Connection");
            let marker = if phase == "export" { "reopen-denied" } else { "restore-denied" };
            page.wait(marker, |all| all.iter().any(|n| n.text.contains(marker)));
            assert_eq!(page.local_prompts, 1);
        }
    });
}
