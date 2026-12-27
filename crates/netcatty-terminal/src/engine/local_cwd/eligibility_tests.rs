use super::*;

#[test]
fn command_cwd_uses_current_shell_not_the_original_launch() {
    let app = TestAppContext::single();
    let (session, sink) = terminal(&app, "local");
    for (program, allowed) in [
        ("powershell", false),
        (r" C:\Windows\System32\CMD.EXE ", false),
        ("/opt/homebrew/bin/pwsh", false),
        ("opt-homebrew-bin-PWSH", false),
        ("/bin/zsh", true),
        ("wsl-pwsh", true),
        ("git-bash", true),
        ("fish", true),
        ("custom-shell", true),
    ] {
        let before = sink.0.lock().len();
        app.update(|cx| {
            session.update(cx, |s, cx| {
                s.set_local_file_shell(program);
                s.note_typed_input(b"pwd\r", cx);
            })
        });
        tick(&app, 151);
        assert_eq!(
            sink.0.lock().len(),
            before + usize::from(allowed),
            "{program}"
        );
    }
    app.update(|cx| {
        session.update(cx, |s, _| {
            s.set_local_file_shell("cmd.exe");
        })
    });
    sink.0
        .lock()
        .last()
        .unwrap()
        .try_send(Some("/stale".into()))
        .unwrap();
    app.run_until_parked();
    app.update(|cx| assert_ne!(session.read(cx).live_cwd(), Some("/stale")));
}
