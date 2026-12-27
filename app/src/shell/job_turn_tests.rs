use super::*;
use crate::runtime::terminal_runtime::TerminalLaunchSpec;
use netcatty_transport::{
    LocalPtyConfig,
    ai::{JobAction, JobExecutorFn, JobPermission},
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

#[::core::prelude::v1::test]
fn job_turn_local_pty() {
    let root = tempfile::tempdir().unwrap();
    SettingsRuntime::open_in_dir(root.path().to_owned()).unwrap();
    let (_test, shell, mut ui) = super::ui_test_support::window(root.path());
    let bridge = ui.update(|_, cx| {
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
                "left",
                "local",
                "localhost",
                TerminalLaunchSpec::Local(LocalPtyConfig {
                    program: Some("/bin/bash".into()),
                    args: vec!["--noprofile".into(), "--norc".into(), "-i".into()],
                    cwd: Some(root.path().into()),
                    session_id: "left".into(),
                    env: vec![
                        ("HOME".into(), root.path().display().to_string()),
                        ("HISTFILE".into(), "/dev/null".into()),
                        ("PS1".into(), "job-test$ ".into()),
                    ],
                    ..Default::default()
                }),
                None,
                TerminalConfig::default(),
                cx,
            );
            s.side_panel_state.ai.read_tools.clone().unwrap()
        })
    });
    let deadline = Instant::now() + Duration::from_secs(25);
    let prompt = |ui: &mut VisualTestContext| {
        ui.update(|_, cx| {
            shell
                .read(cx)
                .workspace_controller
                .sessions
                .screen_snapshot_text("left", 50, cx)
                .is_some_and(|s| s.trim_end().ends_with("job-test$"))
        })
    };
    let pump = |ui: &mut VisualTestContext| {
        assert!(Instant::now() < deadline);
        ui.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    };
    while !prompt(&mut ui) {
        pump(&mut ui);
    }
    let turn = |ui: &mut VisualTestContext, chat: &str| {
        ui.update(|_, cx| {
            bridge
                .job_executor("a", chat, Default::default(), Default::default(), cx)
                .unwrap()
        })
    };
    let call = |ui: &mut VisualTestContext, exec: &JobExecutorFn, action, args| {
        use futures::FutureExt;
        let mut f = exec(action, args);
        loop {
            if let Some(r) = f.as_mut().now_or_never() {
                break r.map(|s| serde_json::from_str::<Value>(&s).unwrap());
            }
            pump(ui);
        }
    };
    let (first, token) = turn(&mut ui, "chat");
    let args = json!({"sessionId":"left","command":"printf 'READY🌱\\n'; sleep 2; printf 'sk-%030d\\n' 0; sleep 30; echo UNREACHED"});
    let start = call(
        &mut ui,
        &first,
        JobAction::Start(JobPermission::Manual),
        args,
    )
    .unwrap();
    let id = start["jobId"].as_str().unwrap();
    let poll = |ui: &mut VisualTestContext, exec: &JobExecutorFn, offset| {
        call(
            ui,
            exec,
            JobAction::Poll,
            json!({"jobId":id,"offset":offset}),
        )
        .unwrap()
    };
    let mut page = poll(&mut ui, &first, 0);
    while page["nextOffset"] == 0 {
        page = poll(&mut ui, &first, 0);
    }
    assert_eq!(page["output"], "READY🌱\n");
    assert_eq!(page["nextOffset"], 8);
    drop(first);
    let (second, _) = turn(&mut ui, "chat");
    assert!(!token.is_cancelled());
    let (other, _) = turn(&mut ui, "foreign");
    let control = json!({"jobId":id});
    assert!(call(&mut ui, &other, JobAction::Stop, control.clone()).is_err());
    while poll(&mut ui, &second, 8)["nextOffset"] == 8 {}
    assert_eq!(poll(&mut ui, &second, 8)["output"], "[REDACTED]\n");
    assert_eq!(poll(&mut ui, &second, 0)["output"], "READY🌱\n[REDACTED]\n");
    let stop = call(&mut ui, &second, JobAction::Stop, control.clone()).unwrap();
    assert_eq!(stop["status"], "stopping");
    assert_eq!(stop["completed"], false);
    let mut done = poll(&mut ui, &second, 0);
    while done["completed"] == false {
        done = poll(&mut ui, &second, 0);
    }
    assert_eq!(done["status"], "cancelled");
    assert_eq!(done["exitCode"], 130);
    assert!(!done["output"].as_str().unwrap().contains("UNREACHED"));
    while !prompt(&mut ui) {
        pump(&mut ui);
    }
    ai_context::jobs::delete_chats(root.path(), ["chat"]);
    assert!(token.is_cancelled());
    let (new, _) = turn(&mut ui, "chat");
    assert!(call(&mut ui, &new, JobAction::Poll, control).is_err());
}
