use super::*;
use gpui_kit::ClipboardItem;
use std::path::Path;

pub(super) fn check(
    ui: &mut VisualTestContext,
    app: &TestAppContext,
    view: &str,
    path: &Path,
    root: &Path,
) {
    let store: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let panels: serde_json::Value =
        serde_json::from_str(store["monitor:panels"].as_str().unwrap()).unwrap();
    let token = panels[0]["hostIds"][0].as_str().unwrap();
    assert!(token.starts_with("hb_"));
    press(ui, "plugin-button-JSON");
    wait_for(ui, |_| app.did_prompt_for_new_path());
    app.simulate_new_path_selection(|_| None);
    expect(ui, view, |tree| text(tree, "Export cancelled or failed"));
    for round in 1..=20 {
        if round == 11 {
            press(ui, "plugin-button-Test east");
            wait_for(ui, |ui| {
                ui.debug_bounds("plugin-button-Processes").is_some()
            });
        }
        for (button, ext) in [("plugin-button-JSON", "json"), ("plugin-button-MD", "md")] {
            let file = root.join(format!("report-{round}.{ext}"));
            eprintln!("export {round}.{ext}");
            press(ui, button);
            wait_for(ui, |_| app.did_prompt_for_new_path());
            app.simulate_new_path_selection(|_| Some(file.clone()));
            wait_for(ui, |_| file.is_file());
            let data = std::fs::read_to_string(file).unwrap();
            assert!(!data.contains("Private note") && !data.contains("host0.invalid"));
            let linked = data.contains(token) || data.contains("hostBindingToken");
            eprintln!("export {round}.{ext}: private binding present={linked}");
            if ext == "json" {
                let report: serde_json::Value = serde_json::from_str(&data).unwrap();
                assert!(report["exportedAt"].is_string());
                let row = if round <= 10 {
                    let rows = report["hosts"].as_array().unwrap();
                    assert_eq!(rows.len(), 1);
                    assert!(report["panel"]["hostIds"][0] == rows[0]["host"]["hostId"]);
                    &rows[0]
                } else {
                    assert!(report.get("panel").is_none() && report.get("hosts").is_none());
                    &report
                };
                assert_eq!(row["host"]["label"], "Test east");
                assert_eq!(row["host"]["hostname"], "host1.invalid");
                assert!(row["host"]["hostId"].is_string());
                if !row["runtime"].is_null() {
                    assert!(row["host"]["hostId"] == row["runtime"]["hostId"]);
                }
            } else {
                assert!(data.contains("## Fleet Summary"));
                assert!(data.contains("Test east (host1.invalid)"));
            }
            assert!(!linked, "export contained a private host binding");
            expect(ui, view, |tree| text(tree, "Exported successfully"));
        }
    }
    assert!(!path.with_file_name("file_bindings.json").exists());
}

pub(super) fn live_snapshot(
    ui: &mut VisualTestContext,
    app: &TestAppContext,
    view: &str,
    fixture: &Path,
) {
    let file = fixture.join("snapshot.json");
    press(ui, "plugin-button-JSON");
    wait_for(ui, |_| app.did_prompt_for_new_path());
    app.simulate_new_path_selection(|_| Some(file.clone()));
    expect(ui, view, |tree| text(tree, "Exported successfully"));
    let data = std::fs::read_to_string(&file).unwrap();
    std::fs::remove_file(file).unwrap();
    let report: serde_json::Value = serde_json::from_str(&data).unwrap();
    let hosts = report["hosts"].as_array().unwrap();
    assert_eq!(hosts.len(), 1);
    let row = &hosts[0];
    assert_eq!(row["host"]["label"], "Disposable SSH");
    let state = &row["runtime"];
    assert!(state["hostId"] == row["host"]["hostId"]);
    assert_eq!(state["status"], "live");
    let stats = &state["stats"];
    let cpu = stats["cpu"].as_f64().unwrap();
    let total = stats["memTotal"].as_f64().unwrap();
    let used = stats["memUsed"].as_f64().unwrap();
    assert!(total > 0. && used > 0. && used <= total);
    let samples = std::fs::read_to_string(fixture.join("audit/export-samples")).unwrap();
    assert!(
        samples.lines().any(|line| {
            serde_json::from_str::<[f64; 3]>(line).ok() == Some([cpu, total, used])
        }),
        "exported metrics do not match a single SSH sample"
    );
    assert!(!state["points"].as_array().unwrap().is_empty());
    eprintln!(
        "Darwin snapshot CPU and memory verified, private binding present={}",
        data.contains("hostBindingToken")
    );
    if fixture.join("check-report-privacy").is_file() {
        assert!(!data.contains("hostBindingToken") && !data.contains("hb_"));
    }
}

pub(super) fn ports(
    ui: &mut VisualTestContext,
    app: &TestAppContext,
    view: &str,
    shell: &Entity<NetcattyShell>,
    fixture: &Path,
) {
    let verify = |data: &str| {
        assert!(data.starts_with("# Host Diagnostic Report — Alpha"));
        assert!(data.contains("## Listening Ports (2)"));
        assert!(data.contains("| 8041 | cache") && data.contains("| 8043 | worker"));
        assert!(!data.contains("| 8042 |") && !data.contains("hb_"));
    };
    let file = fixture.join("ports.md");
    for cancel in [true, false] {
        press(ui, "plugin-button-Full Report");
        wait_for(ui, |_| app.did_prompt_for_new_path());
        app.simulate_new_path_selection(|_| (!cancel).then(|| file.clone()));
        let result = if cancel {
            "Export cancelled or failed"
        } else {
            "Exported successfully"
        };
        expect(ui, view, |t| text(t, result));
        assert_eq!(file.exists(), !cancel);
    }
    verify(&std::fs::read_to_string(&file).unwrap());
    ui.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("before".into())));
    for approve in [false, true] {
        press(ui, "plugin-button-Copy Diagnostics");
        wait_for(ui, |u| u.debug_bounds("plugin-clipboard-preview").is_some());
        let preview = ui.read(|cx| {
            let field = shell
                .read(cx)
                .plugin_prompts
                .front()
                .unwrap()
                .preview_field()
                .upgrade()
                .unwrap();
            field.read(cx).value().to_string()
        });
        verify(&preview);
        press(
            ui,
            if approve {
                "plugin-approve"
            } else {
                "plugin-cancel"
            },
        );
        expect(ui, view, |t| {
            text(t, if approve { "Copied" } else { "Copy failed" })
        });
        let actual = ui.update(|_, cx| cx.read_from_clipboard().unwrap().text().unwrap());
        assert_eq!(actual, if approve { preview.as_str() } else { "before" });
    }
    eprintln!("Alpha report file and clipboard show 8041 and 8043 after refresh, no stale 8042");
}
