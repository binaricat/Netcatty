use super::*;
use crate::runtime::terminal_runtime::TerminalLaunchSpec;
use netcatty_transport::LocalPtyConfig;
use serde_json::json;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const SESSION: &str = "sess-auto-log";

fn wait_until(
    ui: &mut VisualTestContext,
    what: &str,
    mut done: impl FnMut(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done(ui) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        ui.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn only_log_file(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let Ok(hosts) = std::fs::read_dir(dir) else {
        return found;
    };
    for host in hosts.flatten() {
        if let Ok(files) = std::fs::read_dir(host.path()) {
            found.extend(files.flatten().map(|f| f.path()));
        }
    }
    found
}

fn run_local_session_with_auto_log(
    format: Option<&str>,
    enabled: bool,
    expected: Option<&[u8]>,
) -> (Vec<PathBuf>, Vec<u8>) {
    let root = std::env::temp_dir().join(format!("netcatty-auto-log-{}", uuid::Uuid::new_v4()));
    let log_dir = tempfile::tempdir().unwrap();
    let mut prefs = json!({
        "sessionLogsEnabled": enabled,
        "sessionLogsDir": log_dir.path().display().to_string(),
    });
    if let Some(format) = format {
        prefs["sessionLogsFormat"] = json!(format);
    }
    SettingsRuntime::open_in_dir(root.clone())
        .unwrap()
        .update_settings(|s| {
            s.extras.insert("systemPrefs".into(), prefs);
            s.ai.extras.insert("autoLlmTitle".into(), json!(false));
        })
        .unwrap();
    let script = "printf 'AUTO-XONE\\033[4D\\033[P\\n'; sleep 0.5; printf 'AUTO-TWO\\n'; sleep 30";
    let (test, shell, mut ui) = super::ui_test_support::window(&root);
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "a".into(),
                title: "a".into(),
                kind: WorkTabKind::Local,
                host_id: None,
                address: None,
                distro: None,
                status: SessionStatus::Connected,
            });
            s.workspace_controller.open_workspace_session(
                "a",
                SESSION,
                "local",
                "localhost",
                TerminalLaunchSpec::Local(LocalPtyConfig {
                    program: Some("/bin/sh".into()),
                    args: vec!["-c".into(), script.into()],
                    cols: 120,
                    rows: 24,
                    term: "xterm-256color".into(),
                    session_id: SESSION.into(),
                    ..LocalPtyConfig::default()
                }),
                None,
                TerminalConfig::default(),
                cx,
            );
        })
    });
    wait_until(&mut ui, "the local PTY transport", |ui| {
        ui.update(|_, cx| {
            shell
                .read(cx)
                .workspace_controller
                .sessions
                .get_transport(SESSION)
                .is_some()
        })
    });
    wait_until(&mut ui, "the PTY to print AUTO-TWO", |ui| {
        ui.update(|_, cx| {
            shell
                .read(cx)
                .workspace_controller
                .sessions
                .screen_snapshot_text(SESSION, 50, cx)
                .is_some_and(|text| text.contains("AUTO-TWO"))
        })
    });
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            s.workspace_controller.sessions.close_session(SESSION);
        })
    });
    if let Some(expected) = expected {
        wait_until(&mut ui, "the automatic log to finalize", |_| {
            only_log_file(log_dir.path())
                .first()
                .is_some_and(|p| std::fs::read(p).is_ok_and(|b| b == expected))
        });
    }
    let files = only_log_file(log_dir.path());
    let bytes = files
        .first()
        .map(|p| std::fs::read(p).unwrap())
        .unwrap_or_default();
    test.quit();
    let _ = std::fs::remove_dir_all(root);
    (files, bytes)
}

#[::core::prelude::v1::test]
fn automatic_raw_log_records_local_pty_output_byte_for_byte() {
    let (files, bytes) = run_local_session_with_auto_log(
        Some("raw"),
        true,
        Some(b"AUTO-XONE\x1b[4D\x1b[P\r\nAUTO-TWO\r\n"),
    );
    assert_eq!(files.len(), 1, "{files:?}");
    let file = &files[0];
    assert_eq!(file.parent().unwrap().file_name().unwrap(), "Local");
    assert_eq!(file.extension().unwrap(), "log");
    assert_eq!(bytes, b"AUTO-XONE\x1b[4D\x1b[P\r\nAUTO-TWO\r\n");
}

#[::core::prelude::v1::test]
fn automatic_text_log_renders_local_pty_output_as_plain_text() {
    let (files, bytes) =
        run_local_session_with_auto_log(Some("txt"), true, Some(b"AUTO-ONE\nAUTO-TWO"));
    assert_eq!(files.len(), 1, "{files:?}");
    assert_eq!(files[0].extension().unwrap(), "txt");
    assert_eq!(bytes, b"AUTO-ONE\nAUTO-TWO");
}

#[::core::prelude::v1::test]
fn automatic_log_stays_off_when_session_logs_are_disabled() {
    let (files, _bytes) = run_local_session_with_auto_log(Some("raw"), false, None);
    assert!(files.is_empty(), "{files:?}");
}
