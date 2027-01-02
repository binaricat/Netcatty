use super::ui_test_support::{scroll_click, offline_window as window};
use super::*;
use crate::chrome::settings::{AiSubTab, SettingsTab, SettingsWindowView};
use crate::runtime::settings_runtime::SettingsRuntime;
use crate::ui_bridge::UiInputRegistry;
use gpui_kit::test::TestWindowExt;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

const KEYS: [&str; 9] = [
    "codex",
    "claude",
    "copilot",
    "agy",
    "cursor",
    "opencode",
    "grok",
    "codebuddy",
    "mimo",
];

fn write_cli(path: &Path, body: &str) {
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
}

fn agents_ui(root: &Path) -> (VisualTestContext, Entity<SettingsWindowView>) {
    let (app, shell, mut main) = window(root);
    let (settings, view) = main.update(|w, cx| {
        shell.update(cx, |shell, cx| shell.open_settings(w, cx));
        let settings = shell.read(cx).settings_window(cx).unwrap();
        let view = settings
            .update(cx, |root, _, cx| {
                root.downcast::<gpui_kit::base::Root>()
                    .unwrap()
                    .read(cx)
                    .view()
                    .clone()
                    .downcast::<SettingsWindowView>()
                    .unwrap()
            })
            .unwrap();
        (settings, view)
    });
    let mut ui = VisualTestContext::from_window(settings, &app);
    ui.update(|w, cx| {
        view.update(cx, |view, cx| {
            view.active_tab = SettingsTab::Ai;
            view.state.ai_sub_tab = AiSubTab::Agents;
            cx.notify();
        });
        w.render_frame(cx);
    });
    ui.run_until_parked();
    ui.cx
        .background_executor
        .advance_clock(Duration::from_secs(3));
    (ui, view)
}

fn settle(ui: &mut VisualTestContext, view: &Entity<SettingsWindowView>) {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        let busy = view.read_with(ui, |view, _| {
            view.state.ai_external_agents.iter().any(|agent| {
                matches!(
                    agent.detected_status.as_str(),
                    "Not checked" | "Detecting..."
                )
            })
        });
        if !busy {
            break;
        }
        assert!(Instant::now() < deadline, "agent probes did not finish");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn open_agent(ui: &mut VisualTestContext, row: &'static str) {
    if ui.debug_bounds("ai-agent-details").is_some() {
        ui.simulate_keystrokes("escape");
    }
    scroll_click(ui, row);
    assert!(ui.debug_bounds("ai-agent-details").is_some());
}

fn saved(root: &Path) -> serde_json::Value {
    SettingsRuntime::open_in_dir(root.to_owned())
        .unwrap()
        .settings()
        .ai
        .extras["externalAgents"]
        .clone()
}

#[::core::prelude::v1::test]
fn managed_agent_settings_validate_all_nine_with_isolated_commands() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("isolated-agent-bin");
    std::fs::create_dir(&bin).unwrap();
    for key in KEYS {
        if key == "cursor" {
            write_cli(
                &bin.join("cursor-agent"),
                r#"[ "$*" = "status --format json" ] && echo '{"isAuthenticated":true}'"#,
            );
        } else {
            write_cli(
                &bin.join(key),
                r#"[ "$1" = "--version" ] && echo "fixture 1.2.3""#,
            );
        }
    }
    let (mut ui, view) = agents_ui(dir.path());
    settle(&mut ui, &view);
    let rows = saved(dir.path());
    assert_eq!(rows.as_array().unwrap().len(), 9);
    for key in KEYS {
        let row = rows
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == format!("discovered_{key}"))
            .unwrap();
        assert_eq!(row["available"], true);
        assert_eq!(row["commandSource"], "auto");
        assert_eq!(
            row["cliVersion"],
            if key == "cursor" {
                "Cursor Agent CLI"
            } else {
                "fixture 1.2.3"
            }
        );
        let selector = Box::leak(format!("ai-agent-row-{key}").into_boxed_str());
        assert!(ui.debug_bounds(selector).is_some());
    }
    scroll_click(&mut ui, "ai-default-agent");
    assert!(ui
        .debug_bounds("ai-default-agent-popover-option-9")
        .is_some());
    super::ui_test_support::click(&mut ui, "ai-default-agent-popover-option-1");
    let selected = view.read_with(&ui, |v, _| v.state.ai_default_agent.clone());
    assert_ne!(selected, "catty");
    let read_default = || {
        let settings = SettingsRuntime::open_in_dir(dir.path().to_owned()).unwrap();
        settings.settings().ai.default_agent_id().to_owned()
    };
    assert_eq!(read_default(), selected);
    let (mut reopened, view) = agents_ui(dir.path());
    settle(&mut reopened, &view);
    assert_eq!(saved(dir.path()), rows);
    assert_eq!(
        view.read_with(&reopened, |v, _| v.state.ai_default_agent.clone()),
        selected
    );
    scroll_click(&mut reopened, "ai-default-agent");
    super::ui_test_support::click(&mut reopened, "ai-default-agent-popover-option-0");
    assert_eq!(read_default(), "catty");
    open_agent(&mut reopened, "ai-agent-row-mimo");
    assert!(reopened.debug_bounds("ai-agent-check-mimo").is_some());
    assert!(reopened.debug_bounds("ai-agent-reset-cursor").is_none());
}

#[::core::prelude::v1::test]
fn managed_agent_settings_reuses_probes_and_checks_one_agent_on_request() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("isolated-agent-bin");
    std::fs::create_dir(&bin).unwrap();
    let copilot = bin.join("copilot");
    write_cli(&copilot, "echo 'fixture 1.2.3'");

    let (mut ui, view) = agents_ui(dir.path());
    settle(&mut ui, &view);
    let status = |ui: &VisualTestContext, key: &str| {
        view.read_with(ui, |view, _| {
            let agent = view.state.ai_external_agents.iter().find(|agent| {
                agent.id == key || agent.id.strip_prefix("discovered_") == Some(key)
            }).unwrap();
            (agent.probe_request, agent.cli_version.clone(), agent.detected_status.clone())
        })
    };
    let original_copilot = status(&ui, "copilot");
    let original_claude = status(&ui, "claude");
    assert_eq!(original_copilot.1, "fixture 1.2.3");
    assert_eq!(original_claude.2, "Not found");

    let reenter = |ui: &mut VisualTestContext| {
        for subtab in [AiSubTab::Providers, AiSubTab::Agents] {
            ui.update(|w, cx| {
                view.update(cx, |view, cx| {
                    view.state.ai_sub_tab = subtab;
                    cx.notify();
                });
                w.render_frame(cx);
            });
        }
        ui.run_until_parked();
        ui.cx.background_executor.advance_clock(Duration::from_secs(3));
        settle(ui, &view);
    };
    write_cli(&copilot, "echo 'fixture 2.3.4'");
    write_cli(&bin.join("claude"), "echo 'fixture 3.4.5'");
    reenter(&mut ui);
    assert_eq!(status(&ui, "copilot"), original_copilot);
    assert_eq!(status(&ui, "claude"), original_claude);

    open_agent(&mut ui, "ai-agent-row-copilot");
    scroll_click(&mut ui, "ai-agent-check-copilot");
    settle(&mut ui, &view);
    assert_eq!(status(&ui, "copilot").1, "fixture 2.3.4");
    assert_eq!(status(&ui, "claude"), original_claude);

    std::fs::remove_file(copilot).unwrap();
    reenter(&mut ui);
    let deadline = Instant::now() + Duration::from_secs(8);
    while status(&ui, "copilot").2 != "Not found" {
        assert!(Instant::now() < deadline, "removed executable should invalidate its cache");
        ui.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(status(&ui, "claude"), original_claude);
}

#[::core::prelude::v1::test]
fn codex_login_survives_automatic_agent_reprobe() {
    use super::ui_test_support::wait;
    use netcatty_domain::cli_runtime::CodexLogin;

    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("isolated-agent-bin");
    std::fs::create_dir(&bin).unwrap();
    let version = bin.join("version");
    std::fs::write(&version, "fixture 1.2.3\n").unwrap();
    write_cli(
        &bin.join("codex"),
        r#"case "$*" in
--version) /bin/cat "${0%/*}/version" ;;
"app-server --help") echo "Run the app server" ;;
"login status") echo "Not logged in" ;;
login)
    echo "https://auth.openai.com/device"
    : > "$HOME/login-started"
    while [ ! -f "$HOME/finish-login" ]; do /bin/sleep 0.05; done
    : > "$HOME/login-finished" ;;
*) exit 2 ;;
esac"#,
    );

    let (mut ui, view) = agents_ui(dir.path());
    settle(&mut ui, &view);
    open_agent(&mut ui, "ai-agent-row-codex");
    wait(&mut ui, "Codex authentication status did not load", |ui| {
        view.read_with(ui, |view, _| !view.state.cli_codex.loading)
    });
    scroll_click(&mut ui, "codex-auth-connect");
    wait(&mut ui, "mock login did not start", |ui| {
        bin.join("login-started").is_file()
            && view.read_with(ui, |view, _| view.state.cli_codex.login == CodexLogin::Running)
    });

    ui.simulate_keystrokes("escape");
    scroll_click(&mut ui, "settings-ai-subtabs-providers");
    ui.cx.background_executor.advance_clock(Duration::from_secs(301));
    std::fs::write(&version, "fixture 2.3.4\n").unwrap();
    scroll_click(&mut ui, "settings-ai-subtabs-agents");
    wait(&mut ui, "Codex was not reprobed after cache expiry", |ui| {
        view.read_with(ui, |view, _| {
            view.state.ai_external_agents.iter().any(|agent| {
                (agent.id == "codex" || agent.id == "discovered_codex")
                    && agent.cli_version == "fixture 2.3.4"
            })
        })
    });
    assert_eq!(
        view.read_with(&ui, |view, _| view.state.cli_codex.login),
        CodexLogin::Running
    );
    open_agent(&mut ui, "ai-agent-row-codex");
    assert!(ui.debug_bounds("codex-auth-open").is_some());

    std::fs::write(bin.join("finish-login"), "").unwrap();
    wait(&mut ui, "mock login did not complete", |ui| {
        bin.join("login-finished").is_file()
            && view.read_with(ui, |view, _| view.state.cli_codex.login == CodexLogin::Idle)
    });
}

#[::core::prelude::v1::test]
fn managed_agent_settings_manual_failure_preserves_saved_command_and_reset_rediscovers() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("isolated-agent-bin");
    std::fs::create_dir(&bin).unwrap();
    let custom = dir.path().join("custom-cli");
    write_cli(&custom, "echo 'fixture 2.3.4'");
    let (mut ui, view) = agents_ui(dir.path());
    settle(&mut ui, &view);
    assert!(view.read_with(&ui, |v, _| {
        v.state
            .ai_external_agents
            .iter()
            .all(|agent| agent.detected_status == "Not found")
    }));
    assert!(ui.debug_bounds("ai-default-agent").is_some());
    open_agent(&mut ui, "ai-agent-row-copilot");
    let close = ui.update(|w, cx| w.focused(cx).unwrap());
    ui.simulate_keystrokes("shift-tab");
    ui.update(|w, cx| {
        let path = UiInputRegistry::input(w.window_handle().window_id(), "settings.ai.agent.copilot.path", cx).unwrap();
        assert!(path.focus_handle(cx).is_focused(w), "reverse wrap should reach the only tab stop in the body");
    });
    ui.simulate_keystrokes("tab");
    ui.update(|w, _| assert!(close.is_focused(w)));
    ui.update(|w, cx| {
        UiInputRegistry::set_value("settings.ai.agent.copilot.path", custom.to_str().unwrap(), w, cx);
        UiInputRegistry::focus("settings.ai.agent.copilot.path", w, cx);
    });
    open_agent(&mut ui, "ai-agent-row-claude");
    let reopened = SettingsRuntime::open_in_dir(dir.path().to_owned()).unwrap();
    assert!(reopened.settings().ai.extras.get("externalAgents").is_none_or(|rows| rows == &serde_json::json!([])));
    drop(reopened);
    open_agent(&mut ui, "ai-agent-row-copilot");
    ui.update(|w, cx| {
        assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), "settings.ai.agent.copilot.path", cx), custom.to_str().unwrap());
    });
    let check = |ui: &mut VisualTestContext, path: &Path| {
        ui.update(|w, cx| {
            UiInputRegistry::set_value(
                "settings.ai.agent.copilot.path",
                path.to_str().unwrap(),
                w,
                cx,
            );
            w.render_frame(cx);
        });
        scroll_click(ui, "ai-agent-check-copilot");
        settle(ui, &view);
    };
    check(&mut ui, &custom);
    let rows = saved(dir.path());
    assert_eq!(rows[0]["commandSource"], "manual");
    assert_eq!(rows[0]["command"], custom.to_str().unwrap());
    for invalid in [
        "exit 1",
        "echo 'SyntaxError: fixture 1.0.0'",
        "echo unknown",
    ] {
        let bad = dir.path().join("unusable-cli");
        write_cli(&bad, invalid);
        check(&mut ui, &bad);
        assert_eq!(saved(dir.path()), rows);
        assert!(view.read_with(&ui, |v, _| {
            v.state
                .ai_external_agents
                .iter()
                .any(|a| a.id == "copilot" && a.detected_status == "Unavailable")
        }));
    }
    write_cli(&bin.join("copilot"), "echo 'auto 3.4.5' >&2");
    scroll_click(&mut ui, "ai-agent-reset-copilot");
    settle(&mut ui, &view);
    let rows = saved(dir.path());
    assert_eq!(rows[0]["commandSource"], "auto");
    assert_eq!(rows[0]["cliVersion"], "auto 3.4.5");
    assert_eq!(rows[0]["command"], bin.join("copilot").to_str().unwrap());
}

#[::core::prelude::v1::test]
fn managed_agent_settings_codex_questions_are_opt_in_and_survive_reprobe() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("isolated-agent-bin");
    std::fs::create_dir(&bin).unwrap();
    write_cli(
        &bin.join("codex"),
        r#"case "$*" in
        --version) echo "fixture 1.2.3" ;;
        "app-server --help") echo "Run the app server" ;;
        *) exit 2 ;;
    esac"#,
    );
    let read = || {
        saved(dir.path())
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == "discovered_codex")
            .unwrap()
            .clone()
    };
    let (mut ui, view) = agents_ui(dir.path());
    settle(&mut ui, &view);
    open_agent(&mut ui, "ai-agent-row-codex");
    assert!(ui.debug_bounds("ai-codex-native-questions").is_none());
    scroll_click(&mut ui, "ai-codex-app-server");
    assert_eq!(read()["codexRuntime"], "app-server");
    assert_ne!(read()["allowNativeUserQuestions"], true);
    scroll_click(&mut ui, "ai-codex-native-questions");
    assert_eq!(read()["allowNativeUserQuestions"], true);
    let (mut reopened, view) = agents_ui(dir.path());
    settle(&mut reopened, &view);
    open_agent(&mut reopened, "ai-agent-row-codex");
    assert_eq!(read()["allowNativeUserQuestions"], true);
    scroll_click(&mut reopened, "ai-codex-native-questions");
    assert_eq!(read()["allowNativeUserQuestions"], false);
    scroll_click(&mut reopened, "ai-codex-app-server");
    assert_eq!(read()["codexRuntime"], "sdk");
    assert!(reopened.debug_bounds("ai-codex-native-questions").is_none());
}

#[::core::prelude::v1::test]
fn claude_config_card_keeps_drafts_and_uses_only_local_values() {
    use crate::chrome::settings::tab_ai::claude_config::for_launch;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let bin = root.join("isolated-agent-bin");
    std::fs::create_dir(&bin).unwrap();
    let claude = bin.join("claude");
    write_cli(&claude, r#"[ "$1" = "--version" ] && echo "fixture 1.2.3""#);
    let (mut ui, view) = agents_ui(root);
    settle(&mut ui, &view);
    let launch = || for_launch(Some(root), "discovered_claude", claude.to_str().unwrap());
    assert!(launch().unwrap().1.is_none());
    open_agent(&mut ui, "ai-agent-row-claude");
    scroll_click(&mut ui, "ai-claude-config-toggle");
    let edit = |ui: &mut VisualTestContext, key, value: &str| {
        ui.update(|w, _| w.activate_window());
        scroll_click(ui, key);
        ui.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-a"
        } else {
            "ctrl-a"
        });
        ui.simulate_input(value);
        ui.run_until_parked();
        assert_eq!(
            ui.update(|w, cx| UiInputRegistry::value(w.window_handle().window_id(), key, cx)),
            value
        );
    };
    let env = "settings.ai.claude.env";
    edit(&mut ui, "settings.ai.claude.config", "~");
    edit(
        &mut ui,
        "settings.ai.claude.settings",
        r#"{"model":"sonnet"}"#,
    );
    edit(&mut ui, env, "NODE_OPTIONS=denied");
    assert!(launch().is_err());
    let raw = "ANTHROPIC_API_KEY=fixture-secret\n# local\nPARTIAL";
    edit(&mut ui, env, raw);
    let profile = launch().unwrap().1.unwrap();
    scroll_click(&mut ui, "ai-claude-config-toggle");
    scroll_click(&mut ui, "ai-claude-config-toggle");
    assert!(!saved(root).to_string().contains("fixture-secret"));
    let (mut reopened, view) = agents_ui(root);
    settle(&mut reopened, &view);
    open_agent(&mut reopened, "ai-agent-row-claude");
    assert_eq!(launch().unwrap().1, Some(profile));
    assert_eq!(
        reopened.update(|w, cx| UiInputRegistry::value(w.window_handle().window_id(), env, cx)),
        raw
    );
    let second = root.join("alternative-cli");
    write_cli(&second, "echo 'fixture 2.3.4'");
    reopened.update(|w, cx| {
        UiInputRegistry::set_value("settings.ai.agent.claude.path", second.to_str().unwrap(), w, cx);
        w.render_frame(cx);
    });
    scroll_click(&mut reopened, "ai-agent-check-claude");
    settle(&mut reopened, &view);
    let other = || for_launch(Some(root), "discovered_claude", second.to_str().unwrap());
    assert!(other().is_err());
    edit(&mut reopened, "settings.ai.claude.settings", r#"{"model":"haiku"}"#);
    assert!(other().is_err(), "editing settings must not transfer credentials");
    assert!(launch().is_ok());
    edit(&mut reopened, env, "ANTHROPIC_MODEL=haiku");
    assert!(launch().is_err());
    let launch = other;
    assert_ne!(launch().unwrap().1, Some(profile));
}

#[::core::prelude::v1::test]
fn managed_agent_settings_cursor_isolates_cli_and_key_and_checks_binding() {
    use crate::chrome::settings::tab_ai::cursor::for_launch;
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("isolated-agent-bin");
    std::fs::create_dir(&bin).unwrap();
    let path=bin.join("cursor-agent");
    write_cli(&path, r#"[ "$*" = "status --format json" ] && echo '{"isAuthenticated":false}'"#);
    let (mut ui, view) = agents_ui(dir.path());
    settle(&mut ui,&view);
    let read=||saved(dir.path()).as_array().unwrap().iter().find(|row|row["id"]=="discovered_cursor").unwrap().clone();
    let key = |exe:&Path| for_launch(Some(dir.path()),"discovered_cursor",exe.to_str().unwrap(),&["acp".into()]);
    assert_eq!(read()["available"],false);
    open_agent(&mut ui, "ai-agent-row-cursor");
    scroll_click(&mut ui,"ai-cursor-key");
    ui.simulate_input("fixture-mode-key");
    scroll_click(&mut ui,"ai-cursor-save");
    assert_eq!(read()["available"],true);
    assert_eq!(key(&path).unwrap().key,"fixture-mode-key");
    assert!(!saved(dir.path()).to_string().contains("fixture-mode-key"));
    assert!(key(Path::new("/bin/sh")).is_err());
    scroll_click(&mut ui,"ai-cursor-cli");
    assert_eq!(read()["cursorAuthMode"],"cli-login");
    assert_eq!(read()["available"],false);
    let (mut other, other_view) = agents_ui(dir.path());
    settle(&mut other,&other_view);
    open_agent(&mut other, "ai-agent-row-cursor");
    scroll_click(&mut other,"ai-cursor-api");
    assert_eq!(read()["available"],true);
    assert_eq!(key(&path).unwrap().key,"fixture-mode-key");
    scroll_click(&mut other,"ai-cursor-key");
    other.update(|w, cx| {
        w.press(super::ui_test_support::SELECT_ALL, cx);
        w.press("backspace", cx);
    });
    scroll_click(&mut other,"ai-cursor-save");
    assert!(key(&path).is_err());
    assert_eq!(read()["available"],false);
}

#[::core::prelude::v1::test]
fn managed_agent_settings_native_questions_follow_backend_and_version() {
    let root=tempfile::tempdir().unwrap();
    let bin=root.path().join("isolated-agent-bin");
    std::fs::create_dir(&bin).unwrap();
    for key in ["opencode","codebuddy"] {write_cli(&bin.join(key),r#"echo "fixture 1.2.3""#);}
    let (mut ui,view)=agents_ui(root.path());
    settle(&mut ui,&view);
    open_agent(&mut ui, "ai-agent-row-opencode");
    scroll_click(&mut ui,"ai-opencode-native-questions");
    open_agent(&mut ui, "ai-agent-row-codebuddy");
    scroll_click(&mut ui,"ai-codebuddy-native-questions");
    assert_eq!(saved(root.path()).as_array().unwrap().iter().filter(|r|r["allowNativeUserQuestions"]==true).count(),2);
    write_cli(&bin.join("opencode"),r#"echo "fixture 2.0.1""#);
    let (mut other,view)=agents_ui(root.path());
    settle(&mut other,&view);
    open_agent(&mut other, "ai-agent-row-opencode");
    assert!(other.debug_bounds("ai-opencode-native-questions").is_none());
    open_agent(&mut other, "ai-agent-row-codebuddy");
    assert!(other.debug_bounds("ai-codebuddy-native-questions").is_some());
}

#[path = "codex_auth_window_tests.rs"]
mod codex_auth_window_tests;

#[path = "codebuddy_config_tests.rs"]
mod codebuddy_config_tests;

#[::core::prelude::v1::test]
fn managed_agent_environment_label_drag_and_keyboard_preserve_drafts() {
    let dir = tempfile::tempdir().unwrap();
    let (mut ui, view) = agents_ui(dir.path());
    settle(&mut ui, &view);
    ui.update(|w, _| w.activate_window());
    let frame = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    };
    for (row, toggle, env, label, resize, draft) in [
        ("ai-agent-row-claude", "ai-claude-config-toggle", "settings.ai.claude.env", "settings.ai.claude.env-label",
         "settings.ai.claude.env-resize", "ANTHROPIC_MODEL=fixture"),
        ("ai-agent-row-codebuddy", "ai-codebuddy-config-toggle", "settings.ai.codebuddy.env", "settings.ai.codebuddy.env-label",
         "settings.ai.codebuddy.env-resize", "# mock"),
    ] {
        open_agent(&mut ui, row);
        scroll_click(&mut ui, toggle);
        assert!(ui.debug_bounds(env).is_some());
        ui.simulate_keystrokes("enter");
        frame(&mut ui);
        assert!(ui.debug_bounds(env).is_none(), "Enter should collapse {toggle}");
        ui.simulate_keystrokes("space");
        frame(&mut ui);
        scroll_click(&mut ui, label);
        ui.simulate_input(draft);
        frame(&mut ui);
        let read = |ui: &mut VisualTestContext| {
            ui.update(|w, cx| UiInputRegistry::value(w.window_handle().window_id(), env, cx))
        };
        assert_eq!(read(&mut ui), draft);
        scroll_click(&mut ui, resize);
        let start = ui.debug_bounds(resize).unwrap().center();
        assert_eq!(ui.debug_bounds(env).unwrap().size.height, px(78.));
        super::ui_test_support::drag_points(&mut ui, start, start - point(px(0.), px(24.)));
        frame(&mut ui);
        assert_eq!(ui.debug_bounds(env).unwrap().size.height, px(54.));
        assert_eq!(read(&mut ui), draft);
        scroll_click(&mut ui, toggle);
        scroll_click(&mut ui, toggle);
        assert_eq!(read(&mut ui), draft);
    }
}

#[::core::prelude::v1::test]
fn managed_agent_settings_review_imported_path_before_running_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("isolated-agent-bin")).unwrap();
    let custom = dir.path().join("custom copilot");
    let marker = dir.path().join("executed");
    write_cli(&custom, &format!(": > '{}'; echo 'fixture 2.3.4'",marker.display()));
    let mut settings=SettingsRuntime::open_in_dir(dir.path().to_owned()).unwrap();
    settings.update_local_ui::<serde_json::Value>("electronAgentPathDrafts", |d| {
        *d=serde_json::json!({"copilot":custom});
    }).unwrap();
    drop(settings);
    let (mut ui,view)=agents_ui(dir.path());
    settle(&mut ui,&view);
    open_agent(&mut ui, "ai-agent-row-copilot");
    open_agent(&mut ui, "ai-agent-row-claude");
    assert!(ui.debug_bounds("ai-agent-check-copilot").is_none());
    open_agent(&mut ui, "ai-agent-row-copilot");
    assert!(!marker.exists());
    ui.update(|w,cx| {
        assert_eq!(UiInputRegistry::value(w.window_handle().window_id(),"settings.ai.agent.copilot.path",cx),custom.to_str().unwrap());
    });
    scroll_click(&mut ui,"ai-agent-check-copilot");
    settle(&mut ui,&view);
    assert!(marker.exists());
    assert_eq!(saved(dir.path())[0]["command"],custom.to_str().unwrap());
    let settings=SettingsRuntime::open_in_dir(dir.path().to_owned()).unwrap();
    assert_eq!(settings.local_ui::<serde_json::Value>("electronAgentPathDrafts"),Some(serde_json::json!({})));
}

#[::core::prelude::v1::test]
fn managed_agent_rescan_installs_then_removes_and_updates_login_status() {
    let dir=tempfile::tempdir().unwrap();
    let bin=dir.path().join("isolated-agent-bin");
    std::fs::create_dir(&bin).unwrap();
    let (mut ui,view)=agents_ui(dir.path());
    settle(&mut ui,&view);
    open_agent(&mut ui, "ai-agent-row-agy");
    let refresh=|ui:&mut VisualTestContext| {
        scroll_click(ui,"ai-agent-check-agy");
        ui.run_until_parked();
        ui.cx.background_executor.advance_clock(Duration::from_secs(3));
        settle(ui,&view);
    };
    let status=|ui:&VisualTestContext| view.read_with(ui,|v,_|v.state.ai_external_agents.iter().find(|a|a.id=="agy"||a.id=="discovered_agy").unwrap().detected_status.clone());
    assert_eq!(status(&ui),"Not found");
    let agy=bin.join("agy");
    write_cli(&agy,r#"
case "$*" in
  --version) echo '1.6.1' ;;
  "login --status") if test -f "$HOME/connected"; then echo 'Signed in as PRIVATE_ACCOUNT'; else echo 'Error: not signed in' >&2; exit 1; fi;;
  *) exit 3 ;;
esac"#);
    refresh(&mut ui);
    assert!(status(&ui).starts_with("Detected signed-out"));
    std::fs::write(bin.join("connected"),[]).unwrap();
    refresh(&mut ui);
    assert!(status(&ui).starts_with("Detected signed-in"));
    assert!(!status(&ui).contains("PRIVATE_ACCOUNT"));
    assert!(!saved(dir.path()).to_string().contains("PRIVATE_ACCOUNT"));
    std::fs::remove_file(agy).unwrap();
    refresh(&mut ui);
    assert_eq!(status(&ui),"Not found");
    assert_eq!(saved(dir.path())[0]["available"],false);
}

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
fn attached_first_probe_then_default_survives_restart() {
    use netcatty_domain::FileVaultStore;
    const PROFILE: &str = "NETCATTY_AGENT_DEFAULT_FIXTURE";
    let Some(path) = std::env::var_os(PROFILE) else {
        // An attached desktop belongs to one process. Reopen the same LevelDB in a fresh one.
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("fixture-only"), b"Netcatty").unwrap();
        for phase in ["select", "restart"] {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .arg("attached_first_probe_then_default_survives_restart")
                .env(PROFILE, &root).env("NETCATTY_AGENT_PHASE", phase)
                .output().unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success() && stdout.contains("1 passed"),
                "{phase}: {stdout} {}", String::from_utf8_lossy(&output.stderr));
        }
        return;
    };
    let root = Path::new(&path);
    let first = std::env::var("NETCATTY_AGENT_PHASE").unwrap() == "select";
    FileVaultStore::connect_update_fixture(root, root, first.then_some(&[])).unwrap();
    let open = || SettingsRuntime::open_in_dir(root.into()).unwrap();
    if first {
        let bin = root.join("isolated-agent-bin");
        std::fs::create_dir(&bin).unwrap();
        write_cli(&bin.join("codex"), r#"[ "$1" = "--version" ] && echo 'codex-cli 0.137.0'"#);
        let (mut ui, view) = agents_ui(root);
        settle(&mut ui, &view);
        assert_eq!(saved(root)[0]["id"], "discovered_codex");
        let mut stale = open();
        scroll_click(&mut ui, "ai-default-agent");
        super::ui_test_support::click(&mut ui, "ai-default-agent-popover-option-1");
        assert_eq!(view.read_with(&ui, |v, _| v.state.ai_default_agent.clone()), "discovered_codex");
        assert_eq!(open().settings().ai.extras["defaultAgentId"], "discovered_codex");
        assert!(stale.save_window_form(|s| {
            s.ai.extras.insert("defaultAgentId".into(), "catty".into());
        }).is_err());
        open().update_settings(|s| {
            s.ai.extras.get_mut("externalAgents").unwrap()[0]["name"] = "Other window".into();
        }).unwrap();
        ui.update(|_, cx| view.update(cx, |v, cx| {
            v.state.ai_auto_llm_title = !v.state.ai_auto_llm_title;
            v.persist_settings(cx);
        }));
    }
    assert_eq!(saved(root)[0]["name"], "Other window");
    assert_eq!(open().settings().ai.extras.get("defaultAgentId").and_then(serde_json::Value::as_str), Some("discovered_codex"));
}
