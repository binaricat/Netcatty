use super::*;

fn response(shell: &str, path: &str) -> String {
    format!("banner\r\n{SHELL}{shell}\r\n{CONFIG}{path}\r\n")
}

#[test]
fn reload_matches_shell_and_replays_only_complete_directory_reports() {
    let bell = "\x1b]7;file://host/a%20b\x07";
    let st = "\x1b]7;file:///c\x1b\\";
    let stdout = format!(
        "{}{bell}banner\x1b]0;title\x07\x1b]7;file://h/x\x1b]52;c;YQ==\x07{st}\x1b]7;file:///unfinished",
        response("bash", "/home/me/.bashrc")
    );
    let result = parse(&stdout, "", Some(0)).unwrap();
    assert_eq!(result.terminal_data, format!("{bell}{st}"));
    assert_eq!(result.command, format!("source '/home/me/.bashrc' >/dev/null 2>&1; osc7_cwd 2>/dev/null; true; {BASH_CLEANUP}\r"));

    for (shell, config, emit) in [
        ("zsh", ".zshrc", "osc7_cwd"),
        ("fish", "fish/config.fish", "__netcatty_osc7_cwd"),
    ] {
        let stdout = response(shell, &format!("/home/a b'c/{config}"));
        let result = parse(&stdout, "", None).unwrap();
        assert_eq!(
            result.command,
            format!(
                " source '/home/a b'\\''c/{config}' >/dev/null 2>&1; {emit} 2>/dev/null; true\r"
            )
        );
        assert!(result.terminal_data.is_empty());
    }
}

#[test]
fn untrusted_reload_metadata_cannot_select_an_arbitrary_source_or_add_a_line() {
    for stdout in [
        String::new(),
        response("sh", "/home/me/.bashrc"),
        response("bash", "/home/me/.zshrc"),
        response("fish", "/home/me/config.fish"),
        response("fish", "/tmp/../fish/config.fish"),
        response("zsh", "./relative/.zshrc"),
        response("bash", "/tmp/line\rbreak/.bashrc"),
        response("bash", "/tmp/line\nbreak/.bashrc"),
        response("bash", "/tmp/a\t/.bashrc"),
        response("bash", "/tmp/\x1b/.bashrc"),
        response("bash", "/tmp/\0/.bashrc"),
        response("bash", "/tmp/.bashrc; echo x"),
        response("bash", &format!("/{}/.bashrc", "'".repeat(1100))),
        format!("{}{SHELL}bash", response("bash", "/a/.bashrc")),
        format!("{}{CONFIG}/b/.bashrc", response("bash", "/a/.bashrc")),
    ] {
        assert_eq!(parse(&stdout, "", Some(0)).unwrap_err(), NO_METADATA);
    }
}

#[test]
fn failed_exec_and_other_user_markers_never_reload_in_the_login_shell() {
    let ok = response("bash", "/home/me/.bashrc");
    assert_eq!(
        parse(&ok, " setup denied\n", Some(3)).unwrap_err(),
        "setup denied"
    );
    assert_eq!(parse(&ok, "", Some(1)).unwrap_err(), SETUP_FAILED);
    assert_eq!(parse(&ok, "", Some(4)).unwrap_err(), IDLE_ERROR);
    for message in [
        "Netcatty OSC 7 setup: could not identify the active terminal shell",
        "Netcatty OSC 7 setup: active terminal shell did not match the current tab",
    ] {
        assert_eq!(parse(&ok, message, Some(0)).unwrap_err(), IDLE_ERROR);
    }
    let switched = format!("{ok}{OTHER}zsh\n");
    assert_eq!(other_user_shell(&switched), Some("zsh"));
    assert!(parse(&switched, "", Some(0)).is_err());
    assert_eq!(
        parse(&format!("{OTHER}ksh\n"), "", Some(0)).unwrap_err(),
        "Directory tracking does not support the current shell (ksh)"
    );
}

#[cfg(unix)]
#[test]
fn reload_sources_only_the_quoted_file_and_preserves_bash_history() {
    use std::{fs, path::Path, process::Command};
    for (shell, executable, filename, flags) in [
        (
            "bash",
            "/bin/bash",
            ".bashrc",
            &["--noprofile", "--norc"][..],
        ),
        ("zsh", "/bin/zsh", ".zshrc", &["-f"][..]),
    ] {
        if !Path::new(executable).exists() {
            continue;
        }
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("a b'$(touch unwanted)");
        fs::create_dir(&dir).unwrap();
        let path = dir.join(filename);
        fs::write(
            &path,
            "osc7_cwd() { printf ready; }\nhistory() { printf bad > unwanted; }\n",
        )
        .unwrap();
        let command = parse(&response(shell, path.to_str().unwrap()), "", Some(0))
            .unwrap()
            .command;
        let script = if shell == "bash" {
            format!(
                "set -u\nset -o history\necho keepme >/dev/null\n{}\nbuiltin history\n",
                command.trim_end()
            )
        } else {
            command.trim_end().into()
        };
        let out = Command::new(executable)
            .env_clear()
            .current_dir(root.path())
            .env("HOME", root.path())
            .env("PATH", "/bin:/usr/bin")
            .args(flags)
            .args(["-c", &script])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(text.starts_with("ready"), "{text:?}");
        if shell == "bash" {
            assert!(text.contains("keepme"), "{text:?}");
            assert!(!text.contains("__netcatty_osc7_history"), "{text:?}");
        }
        assert!(!root.path().join("unwanted").exists());
    }
}
