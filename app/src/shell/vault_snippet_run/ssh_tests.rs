use super::*;
use crate::shell::ui_test_support::{click, window};
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::{Host, HostAuthMethod};
use netcatty_transport::types::KnownHostRecord;

#[::core::prelude::v1::test]
#[ignore = "requires the disposable OpenSSH VM and its server key"]
fn real_ssh_snippet_targets_and_manual_submit() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    app.background_executor.allow_parking();
    let fixture = std::path::PathBuf::from(std::env::var("NETCATTY_KEY_EXPORT_FIXTURE").unwrap());
    let port = std::env::var("NETCATTY_SU_TEST_PORT")
        .unwrap()
        .parse()
        .unwrap();
    let password = std::env::var("NETCATTY_SU_TEST_PASSWORD").unwrap();
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            s.workspace_controller
                .sessions
                .host_key_store()
                .save(KnownHostRecord {
                    hostname: "127.0.0.1".into(),
                    port,
                    key_type: "ssh-ed25519".into(),
                    public_key_openssh: std::fs::read_to_string(fixture.join("server.pub"))
                        .unwrap()
                        .trim()
                        .into(),
                    fingerprint_sha256: std::env::var("NETCATTY_LAB_SERVER_FP").unwrap(),
                });
            s.settings_runtime
                .as_mut()
                .unwrap()
                .update_settings(|cfg| cfg.terminal_settings.startup_command_delay_ms = 3000)
                .unwrap();
            let vault = s.vault_runtime.as_mut().unwrap();
            for (id, group) in [("a", "Other"), ("b", "Team/East"), ("c", "Teams")] {
                vault
                    .save_host_form_with_password(
                        Host {
                            id: id.into(),
                            label: id.into(),
                            group: Some(group.into()),
                            hostname: "127.0.0.1".into(),
                            port: Some(port),
                            username: "testuser".into(),
                            auth_method: Some(HostAuthMethod::Password),
                            auth_policy_version: Some(1),
                            startup_command: Some("echo unwanted >> snippet-receipts".into()),
                            ..Default::default()
                        },
                        Some(password.clone()),
                    )
                    .unwrap();
            }
            let mut payload = vault.payload().clone();
            for id in ["auto", "manual"] {
                payload.snippets.push(serde_json::from_value(serde_json::json!({
                "id":id,"label":id,"targets":["a"],"targetGroups":["Team"],"noAutoRun":id=="manual",
                "command":r#"echo {{value}}-$(id -un)-$$ | tee -a snippet-receipts"#
            })).unwrap());
            }
            vault.replace_payload(payload).unwrap();
            s.vault_subpages = vault.to_ui_subpages();
            s.groups = vault.to_ui_host_groups();
        })
    });
    for id in ["auto", "manual"] {
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.set_active_tab_id(VAULT_TAB_ID.into());
                s.vault_nav_section = VaultNavSection::Scripts;
                s.vault_subpages
                    .snippets
                    .apply(SnippetsAction::OpenRunModal(id.into()));
                s.vault_subpages
                    .snippets
                    .run_var_values
                    .insert("value".into(), id.into());
                cx.notify();
            })
        });
        ui.update(|w, cx| w.render_frame(cx));
        click(&mut ui, "snippets-run-confirm");
        let sessions = ui.update(|_, cx| {
            let s = shell.read(cx);
            let ws = s
                .workspace_controller
                .get_workspace(&s.active_tab_id)
                .unwrap()
                .read(cx);
            assert_eq!(ws.view_mode, WorkspaceViewMode::Focus);
            let panes: Vec<_> = ws
                .panes
                .keys()
                .map(|sid| s.workspace_controller.sessions.get_session(sid).unwrap())
                .collect();
            let mut hosts: Vec<_> = panes
                .iter()
                .map(|p| p.read(cx).host_id.clone().unwrap())
                .collect();
            hosts.sort();
            assert_eq!(hosts, ["a", "b"]);
            panes
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        let mut ready = None;
        let mut entered = false;
        loop {
            ui.cx
                .background_executor
                .advance_clock(Duration::from_millis(10));
            ui.run_until_parked();
            let (connected, text) = ui.update(|_, cx| {
                (
                    sessions
                        .iter()
                        .all(|p| p.read(cx).status == LiveStatus::Connected),
                    sessions
                        .iter()
                        .map(|p| p.read(cx).screen_snapshot_text(120))
                        .collect::<Vec<_>>(),
                )
            });
            if connected {
                let ticks = ready.get_or_insert(0);
                *ticks += 10;
                assert!(
                    text.iter().all(|t| !t.contains("unwanted")),
                    "host startup ran alongside the snippet"
                );
                if *ticks < 2000 {
                    assert!(
                        text.iter().all(|t| !t.contains("tee -a")),
                        "configured startup delay was ignored"
                    );
                }
                let executed = |t: &String| t.contains(&format!("{id}-testuser-"));
                if id == "auto" && text.iter().all(executed) {
                    break;
                }
                if id == "manual" && text.iter().all(|t| t.contains("echo manual-")) {
                    assert!(!executed(&text[1]));
                    if entered && executed(&text[0]) {
                        break;
                    }
                    if !entered && *ticks >= 3700 {
                        assert!(!executed(&text[0]));
                        ui.update(|_, cx| {
                            sessions[0]
                                .read(cx)
                                .sink
                                .send_user_input(bytes::Bytes::from_static(b"\r"), false)
                        });
                        entered = true;
                    }
                }
            }
            assert!(
                std::time::Instant::now() < deadline,
                "{id} timed out, connected={connected}, entered={entered}"
            );
            std::thread::sleep(Duration::from_millis(4));
        }
    }
}
