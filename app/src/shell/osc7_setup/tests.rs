use super::*;
use crate::shell::ui_test_support::{click, wait, window};

use netcatty_domain::models::{Host, HostAuthMethod};
use netcatty_transport::types::KnownHostRecord;

#[cfg(unix)]
#[::core::prelude::v1::test]
#[ignore = "requires the disposable OpenSSH VM and its server key"]
fn real_ssh_osc7_manual_setup() {
    assert_eq!(
        std::env::var("NETCATTY_OSC7_DISPOSABLE").as_deref(),
        Ok("1")
    );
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
            s.vault_runtime
                .as_mut()
                .unwrap()
                .save_host_form_with_password(
                    Host {
                        id: "tracker".into(),
                        label: "tracker".into(),
                        hostname: "127.0.0.1".into(),
                        port: Some(port),
                        username: "tracker".into(),
                        auth_method: Some(HostAuthMethod::Password),
                        auth_policy_version: Some(1),
                        ..Default::default()
                    },
                    Some(password),
                )
                .unwrap();
            s.groups = s.vault_runtime.as_ref().unwrap().to_ui_host_groups();
        })
    });
    ui.update(|w, cx| shell.update(cx, |s, cx| s.activate_vault_host("tracker".into(), w, cx)));
    let (id, entity) = ui.update(|_, cx| {
        let s = shell.read(cx);
        let id = s
            .workspace_controller
            .focused_session_id(&s.active_tab_id, cx)
            .unwrap();
        let entity = s.workspace_controller.sessions.get_session(&id).unwrap();
        (id, entity)
    });
    let send = |ui: &mut VisualTestContext, bytes: &'static [u8]| {
        ui.update(|_, cx| {
            entity
                .read(cx)
                .sink
                .send_bytes(bytes::Bytes::from_static(bytes))
        });
    };
    let at = |ui: &mut VisualTestContext, path: &str| {
        ui.update(|_, cx| {
            let s = entity.read(cx);
            s.renderer_cwd_for_files() == Some(path) && s.ready_for_context_command()
        })
    };
    wait(&mut ui, "bash login", |ui| {
        ui.update(|_, cx| entity.read(cx).ready_for_context_command())
    });
    send(&mut ui, b"printf '\\033]7;file://lab%s\\007' \"$PWD\"\r");
    wait(&mut ui, "initial cwd", |ui| at(ui, "/home/tracker"));
    let configure = |ui: &mut VisualTestContext| {
        click(ui, "terminal-toolbar-overflow");
        click(ui, "terminal-overflow-configure-osc7");
        click(ui, "osc7-setup-run");
        wait(ui, "OSC7 dialog closed", |ui| {
            ui.update(|_, cx| {
                let s = entity.read(cx);
                !s.osc7_setup_open && !s.osc7_setup_running
            })
        });
    };
    let output = ui.update(|_, cx| {
        shell
            .read(cx)
            .workspace_controller
            .sessions
            .get_script_output_buffer(&id)
            .unwrap()
    });
    configure(&mut ui);
    wait(&mut ui, "ordinary shell reload", |ui| {
        output.read_tail(8192).contains("source ") && at(ui, "/home/tracker")
    });
    assert!(!output.read_tail(65536).contains("_SHELL__="));
    send(&mut ui, b"mkdir -p 'one two' && cd 'one two'\r");
    wait(&mut ui, "hook follows spaces", |ui| {
        at(ui, "/home/tracker/one two")
    });

    // Make the renderer report stale, just as after switching shells.
    send(
        &mut ui,
        b"unset PROMPT_COMMAND; printf '\\033]7;file://lab/old\\007'\r",
    );
    wait(&mut ui, "stale path", |ui| at(ui, "/old"));
    // A mismatched renderer hint permits a foreground probe only at an
    // empty prompt. Leave a draft in the shell and verify it stays intact.
    send(&mut ui, b"printf draft");
    wait(&mut ui, "user input visible", |ui| {
        ui.update(|_, cx| {
            let s = entity.read(cx);
            s.screen_snapshot_text(120).contains("printf draft") && !idle(s)
        })
    });
    configure(&mut ui);
    assert!(!output.read_tail(65536).contains("_SHELL__="));
    send(&mut ui, b"\x15");
    wait(&mut ui, "idle after clearing draft", |ui| at(ui, "/old"));
    configure(&mut ui);
    let tail = output.read_tail(65536);
    assert!(tail.contains("_SHELL__=bash"), "missing interactive probe");
    assert!(
        tail.contains("_DONE__=ok"),
        "no successful foreground acknowledgement"
    );
    wait(&mut ui, "reloaded actual directory", |ui| {
        at(ui, "/home/tracker/one two")
    });
    send(&mut ui,b"cd /tmp; printf 'receipt=%s-%s\\n' \"$(grep -c '^# netcatty-osc7-version: 2' ~/.bashrc)\" \"$NC_PRESERVED\"\r");
    wait(&mut ui, "real hook after second install", |ui| {
        at(ui, "/tmp") && output.read_tail(4096).contains("receipt=1-retained")
    });
    // Switch between two unprivileged test accounts. Never configure the
    // original user's shell in place of the account in the foreground.
    send(&mut ui, b"su - trackalt\r");
    wait(&mut ui, "fixture password prompt", |ui| {
        ui.update(|_, cx| {
            output.read_tail(128).trim_end().ends_with("Password:")
                && entity.read(cx).engine.is_sensitive_input()
        })
    });
    ui.update(|_, cx| {
        let mut secret = std::env::var("NETCATTY_SU_SECOND_PASSWORD").unwrap();
        secret.push('\r');
        entity
            .read(cx)
            .sink
            .send_bytes_sensitive(bytes::Bytes::from(secret));
    });
    wait(&mut ui, "switched shell", |ui| {
        ui.update(|_, cx| entity.read(cx).ready_for_context_command())
    });
    send(&mut ui, b"printf '\\033]7;file://lab%s\\007' \"$PWD\"\r");
    wait(&mut ui, "second account cwd", |ui| at(ui, "/home/trackalt"));
    configure(&mut ui);
    send(&mut ui,b"cd /; printf 'alt=%s-%s\\n' \"$(id -un)\" \"$(grep -c '^# netcatty-osc7-version: 2' ~/.bashrc)\"\r");
    wait(&mut ui, "second user has a live hook", |ui| {
        at(ui, "/") && output.read_tail(4096).contains("alt=trackalt-1")
    });
}
