use super::*;
use crate::chrome::settings::tab_ai::codebuddy_config::for_launch;
use crate::shell::ui_test_support::click;

#[::core::prelude::v1::test]
fn codebuddy_config_is_local_bound_and_preserves_network_and_env() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let bin = dir.join("isolated-agent-bin");
    std::fs::create_dir(&bin).unwrap();
    let cli = bin.join("codebuddy");
    write_cli(&cli, r#"echo "fixture 1.2.3""#);
    let command = cli.to_str().unwrap();
    let (mut ui, view) = agents_ui(dir);
    settle(&mut ui, &view);
    open_agent(&mut ui, "ai-agent-row-codebuddy");
    let launch = |command: &str, argv: &[String]| {
        for_launch(Some(dir), "discovered_codebuddy", command, argv)
    };
    let args = ["--acp".into()];
    assert!(launch(command, &args).unwrap().0.is_none());
    ui.update(|w, _| w.activate_window());
    scroll_click(&mut ui, "ai-codebuddy-config-toggle");
    scroll_click(&mut ui, "ai-codebuddy-network");
    click(&mut ui, "ai-codebuddy-network-popover-option-1");
    let first = launch(command, &args).unwrap().1.unwrap();
    let key = "settings.ai.codebuddy.env";
    scroll_click(&mut ui, key);
    ui.simulate_input("NODE_OPTIONS=blocked");
    ui.run_until_parked();
    assert!(launch(command, &args).is_err());
    let draft = "CODEBUDDY_AUTH_TOKEN=fixture-a=b\n# local\npartial";
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    ui.simulate_input(draft);
    ui.run_until_parked();
    let revision = launch(command, &args).unwrap().1.unwrap();
    assert_ne!(revision, first);
    assert!(!saved(dir).to_string().contains("fixture-a"));
    assert!(launch(dir.to_str().unwrap(), &args).is_err());
    assert!(launch(command, &["--acp".into(), "extra".into()]).is_err());
    assert!(for_launch(Some(dir), "other", command, &args)
        .unwrap()
        .0
        .is_none());
    let (mut reopened, other) = agents_ui(dir);
    settle(&mut reopened, &other);
    open_agent(&mut reopened, "ai-agent-row-codebuddy");
    assert_eq!(launch(command, &args).unwrap().1, Some(revision));
    assert_eq!(
        reopened.update(|w, cx| UiInputRegistry::value(w.window_handle().window_id(), key, cx)),
        draft
    );
    scroll_click(&mut reopened, "ai-codebuddy-native-questions");
    assert_eq!(launch(command, &args).unwrap().1, Some(revision));
}
