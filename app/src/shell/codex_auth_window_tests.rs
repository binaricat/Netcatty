use super::*;
use netcatty_domain::cli_runtime::{CodexIntegration, CodexLogin};
fn wait(ui: &mut VisualTestContext, mut condition: impl FnMut(&mut VisualTestContext) -> bool) {
    let until = Instant::now() + Duration::from_secs(8);
    loop {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        if condition(ui) {
            break;
        }
        assert!(
            Instant::now() < until,
            "mock CLI did not make the expected transition"
        );
        std::thread::sleep(Duration::from_millis(15));
    }
}

#[::core::prelude::v1::test]
fn codex_auth_window_login_cancel_refresh_and_logout_use_only_a_fake_cli() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("isolated-agent-bin");
    std::fs::create_dir(&bin).unwrap();
    write_cli(
        &bin.join("codex"),
        r#"case "$*" in
      --version) echo 'codex-cli 1.2.3' ;;
      "app-server --help") echo "Run the app server" ;;
      "login status")
        if test -e connected; then echo "Logged in using ChatGPT" >&2; else echo "Not logged in" >&2; exit 1; fi ;;
      login)
        echo $$ > pid
        printf 'https://example.invalid/forbidden\nhttps://auth.openai.com/oauth/' >&2
        sleep 0.05
        printf 'authorize?state=mock-private-token\n' >&2
        while ! test -e complete; do sleep 0.05; done
        touch connected ;;
      exec*) echo checked >> "$HOME/probes"; echo '{"type":"turn.completed"}' ;;
      logout) rm -f connected ;;
      *) exit 9 ;;
    esac"#,
    );
    let (mut ui, view) = agents_ui(dir.path());
    settle(&mut ui, &view);
    open_agent(&mut ui, "ai-agent-row-codex");
    let card = |u: &mut VisualTestContext| view.read_with(u, |v, _| v.state.cli_codex.clone());
    let ready = |u: &mut VisualTestContext| {
        !card(u).loading && card(u).integration == CodexIntegration::NotLoggedIn
    };
    wait(&mut ui, ready);
    scroll_click(&mut ui, "codex-auth-connect");
    wait(&mut ui, |u| {
        card(u).login == CodexLogin::Running && bin.join("pid").exists()
    });
    wait(&mut ui, |u| {
        scroll_click(u, "codex-auth-open");
        u.cx.opened_url().is_some()
    });
    assert_eq!(
        ui.cx.opened_url().as_deref(),
        Some("https://auth.openai.com/oauth/authorize?state=mock-private-token")
    );
    assert_eq!(card(&mut ui).login_url, None);
    assert!(!saved(dir.path()).to_string().contains("mock-private-token"));
    let pid = std::fs::read_to_string(bin.join("pid"))
        .unwrap()
        .trim()
        .parse::<i32>()
        .unwrap();
    scroll_click(&mut ui, "codex-auth-cancel");
    wait(&mut ui, |u| ready(u) && unsafe { libc::kill(pid, 0) } != 0);
    assert!(ui.debug_bounds("codex-auth-open").is_none());
    std::fs::write(bin.join("complete"), []).unwrap();
    scroll_click(&mut ui, "codex-auth-connect");
    wait(&mut ui, |u| {
        !card(u).loading && card(u).integration == CodexIntegration::ChatGpt
    });
    scroll_click(&mut ui, "codex-auth-refresh");
    wait(&mut ui, |u| !card(u).loading && card(u).connected);
    assert_eq!(
        std::fs::read_to_string(bin.join("probes"))
            .unwrap()
            .lines()
            .count(),
        2
    );
    scroll_click(&mut ui, "codex-auth-logout");
    wait(&mut ui, ready);
    assert!(!bin.join("connected").exists());
    let home = bin.join(".codex");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(
        home.join("config.toml"),
        "model_provider='relay'\n[model_providers.relay]\nenv_key='TEST_AUTH_VAR'",
    )
    .unwrap();
    scroll_click(&mut ui, "codex-auth-refresh");
    wait(&mut ui, |u| {
        card(u).integration == CodexIntegration::CustomConfig { incomplete: true }
    });
    assert!(ui.debug_bounds("codex-auth-logout").is_none());
    assert!(ui.debug_bounds("codex-auth-connect").is_none());
}
