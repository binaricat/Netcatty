use super::*;

#[::core::prelude::v1::test]
fn osc7_ack_rejects_partial_stale_and_echoed_markers() {
    let prefix = "__NETCATTY_OSC7_1234_2__=";
    let line = marker(prefix, "ok");
    for data in [
        line.as_str(),
        "before\n__NETCATTY_OSC7_1234_2__=ok",
        "__NETCATTY_OSC7_1234_1__=ok\n",
        "echo __NETCATTY_OSC7_1234_2__=ok\r\n",
    ] {
        assert!(answer(data, prefix).is_none());
    }
    assert_eq!(
        answer(&format!("echo\r\n{prefix}ok\r\nafter"), prefix),
        Some("ok")
    );
    for shell in ["bash", "zsh", "fish"] {
        let lines = commands(shell, &uuid::Uuid::new_v4().simple().to_string());
        assert!(lines.len() > 2);
        for (line, key) in lines {
            assert!(
                line.len() <= 4095
                    && !line
                        .strip_suffix('\r')
                        .unwrap()
                        .chars()
                        .any(char::is_control)
            );
            assert_eq!(answer(&format!("{line}\n"), &key), None);
        }
    }
}

#[cfg(unix)]
fn exercise(exe: &str, shell: &str, flags: &[&str], rc: &str) {
    for corrupt in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("space ' here");
        std::fs::create_dir(&home).unwrap();
        let file = home.join(rc);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let original = "# preexisting user configuration\n";
        std::fs::write(&file, original).unwrap();
        let mut lines = commands(shell, "unit");
        if corrupt {
            lines.remove(1);
        }
        let script = lines
            .iter()
            .map(|(line, _)| line.strip_suffix('\r').unwrap())
            .collect::<Vec<_>>()
            .join("\n");
        let out = std::process::Command::new(exe)
            .env_clear()
            .current_dir(&home)
            .env("HOME", &home)
            .env("TMPDIR", &home)
            .env("PATH", "/usr/bin:/bin")
            .args(flags)
            .arg("-c")
            .arg(script)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        for (_, key) in &lines {
            let expected = if corrupt && key.ends_with("_DONE__=") {
                "failed"
            } else {
                "ok"
            };
            assert_eq!(
                answer(&stdout, key),
                Some(expected),
                "{shell}: {key} {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        let saved = std::fs::read_to_string(&file).unwrap();
        assert!(saved.starts_with(original));
        assert_eq!(saved == original, corrupt);
        assert_eq!(saved.contains("# netcatty-osc7-version: 2"), !corrupt);
        if !corrupt {
            assert!(stdout.contains("\x1b]7;file://"));
        }
    }
}

#[cfg(unix)]
#[::core::prelude::v1::test]
fn osc7_foreground_checks_complete_script_before_loading() {
    for (shell, flags, rc) in [
        ("bash", &["--norc", "--noprofile"][..], ".bashrc"),
        ("zsh", &["-f"][..], ".zshrc"),
    ] {
        let exe = format!("/bin/{shell}");
        if std::path::Path::new(&exe).is_file() {
            exercise(&exe, shell, flags, rc);
        }
    }
}

#[cfg(unix)]
#[::core::prelude::v1::test]
#[ignore = "requires a fish executable"]
fn osc7_foreground_fish() {
    exercise(
        &std::env::var("NETCATTY_TEST_FISH").unwrap(),
        "fish",
        &["--no-config"],
        ".config/fish/config.fish",
    );
}
