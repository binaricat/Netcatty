//! Exercise only disposable rc files. Never use the runner's shell, profile or process tree.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::Path;
use std::process::{Command, Output};

const SCRIPT: &str = include_str!("install.sh");
const START: &str = "# >>> Netcatty OSC 7 cwd tracking >>>";
const END: &str = "# <<< Netcatty OSC 7 cwd tracking <<<";
const VERSION: &str = "# netcatty-osc7-version: 2";

fn executable(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

fn isolated(root: &Path, program: &str) -> Command {
    let mut command = Command::new(program);
    command
        .current_dir(root)
        .env_clear()
        .env(
            "PATH",
            format!("{}:/bin:/usr/bin:/usr/sbin:/sbin", root.display()),
        )
        .env("HOME", root)
        .env("TMPDIR", root)
        .env("LC_ALL", "C");
    command
}

fn install(root: &Path, shell: &str) -> Command {
    // Never inspect the runner's /proc. The Linux branches use the fixture below.
    let mut command = isolated(root, "/bin/sh");
    command
        .env("SHELL", format!("/bin/{shell}"))
        .args(["-c", &SCRIPT.replace("/proc", "./proc")]);
    command
}

fn success(output: Output) -> String {
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn osc7_install_exec_metadata_shell_paths_and_prompt_idempotence() {
    for (shell, path) in [
        ("bash", ".bashrc"),
        ("zsh", "dot dir/.zshrc"),
        ("fish", "xdg dir/fish/config.fish"),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("space #猫%");
        fs::create_dir(&root).unwrap();
        executable(&root.join("ps"), "exit 0");
        let mut setup = install(&root, shell);
        setup
            .env("ZDOTDIR", root.join("dot dir"))
            .env("XDG_CONFIG_HOME", root.join("xdg dir"));
        let config = root.join(path);
        let out = success(setup.output().unwrap());
        assert!(out.starts_with(&format!("__NETCATTY_OSC7_SETUP_SHELL__={shell}\n__NETCATTY_OSC7_SETUP_CONFIG__={}\n\x1b]7;file://",config.display())), "{out:?}");
        assert!(out.ends_with("/space%20%23%E7%8C%AB%25\x07"), "{out:?}");
        let saved = fs::read_to_string(&config).unwrap();
        assert_eq!(saved.matches(VERSION).count(), 1);
        assert_eq!(out, success(setup.output().unwrap()));
        assert_eq!(saved, fs::read_to_string(&config).unwrap());
        match shell {
            "bash" if Path::new("/bin/bash").exists() => {
                let output=success(isolated(&root,"/bin/bash").args(["--norc","--noprofile","-c",
                    r#"set -eu; PROMPT_COMMAND=existing; source "$1"; source "$1"; printf '%s\n' "$PROMPT_COMMAND"; osc7_cwd"#,"check"])
                    .arg(config).output().unwrap());
                assert!(output.contains("existing"));
                assert_eq!(
                    output.matches("declare -F __netcatty_osc7_prompt").count(),
                    1
                );
                assert!(output.ends_with("/space%20%23%E7%8C%AB%25\x07"));
            }
            "zsh" if Path::new("/bin/zsh").exists() => {
                let output=success(isolated(&root,"/bin/zsh").args(["-fuc",
                    r#"source "$1"; source "$1"; print -r -- "${precmd_functions[*]}"; osc7_cwd"#,"check"])
                    .arg(config).output().unwrap());
                assert_eq!(output.matches("__netcatty_osc7_prompt").count(), 1);
                assert!(output.ends_with("/space%20%23%E7%8C%AB%25\x07"));
            }
            "fish" => assert!(saved.contains("--on-event fish_prompt")),
            _ => {}
        }
    }
}

#[test]
fn osc7_install_upgrade_preserves_symlink_mode_flow_and_incomplete_user_content() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let target = root.join("actual rc");
    symlink("actual rc", root.join(".bashrc")).unwrap();
    fs::write(
        &target,
        format!("if true; then\n{START}\nold_hook\n{END}\nfi\n# user tail\n"),
    )
    .unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();
    // Exercise the unmodified production bytes. Forced shell bypasses process discovery.
    executable(&root.join("ps"), "exit 0");
    let mut setup = isolated(root, "/bin/sh");
    setup
        .env("NETCATTY_OSC7_FORCE_SHELL", "bash")
        .args(["-c", SCRIPT]);
    assert!(success(setup.output().unwrap()).starts_with("\x1b]7;file://"));
    assert!(root.join(".bashrc").is_symlink());
    assert_eq!(
        fs::metadata(&target).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let saved = fs::read_to_string(&target).unwrap();
    assert!(saved.starts_with("if true; then\n") && saved.ends_with("fi\n# user tail\n"));
    assert!(!saved.contains("old_hook"));
    assert_eq!(saved.matches(VERSION).count(), 1);
    let partial = format!("echo '{START}'\n{START}\n{VERSION}\n# preserve user text\n");
    fs::write(&target, &partial).unwrap();
    success(setup.output().unwrap());
    let repaired = fs::read_to_string(&target).unwrap();
    assert!(repaired.starts_with(&partial));
    assert_eq!(repaired.matches(END).count(), 1);
    success(setup.output().unwrap());
    assert_eq!(repaired, fs::read_to_string(target).unwrap());
}

#[test]
fn osc7_install_rejects_unsupported_shell_before_creating_config() {
    let tmp = tempfile::tempdir().unwrap();
    executable(&tmp.path().join("ps"), "exit 0");
    let out = install(tmp.path(), "dash").output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("unsupported shell dash"));
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);
}

#[test]
fn osc7_install_checks_user_then_tab_before_writing_active_shell_profile() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let active = root.join("proc/42");
    fs::create_dir_all(&active).unwrap();
    executable(&root.join("id"), "echo 1000");
    executable(
        &root.join("ps"),
        r#"case "$*" in
        *tty=*) echo "41 $PARENT_PID pts/0 bash";;
        *stat=*) printf '41 1 S bash\n42 41 S+ zsh\n';;
        *) echo bash;;
    esac"#,
    );
    let mut setup = install(root, "bash");
    setup
        .env("NETCATTY_OSC7_EXPECTED_CWD", "/work tab")
        .env("PARENT_PID", "0");
    fs::write(active.join("comm"), "-zsh\n").unwrap();
    symlink("/another tab", active.join("cwd")).unwrap();
    let home = root.join("active home");
    fs::write(
        active.join("environ"),
        format!(
            "HOME={}\0SHELL=/bin/bash\0ZDOTDIR={}/zsh\0",
            home.display(),
            home.display()
        ),
    )
    .unwrap();
    fs::write(active.join("status"), "Uid:\t1001\t1001\n").unwrap();
    let unknown = setup.output().unwrap();
    assert_eq!(unknown.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&unknown.stderr).contains("could not identify"));
    setup.env("PARENT_PID", std::process::id().to_string());
    let other = setup.output().unwrap();
    assert_eq!(other.status.code(), Some(5));
    assert_eq!(
        other.stdout,
        b"__NETCATTY_OSC7_SETUP_OTHER_USER_SHELL__=zsh\n"
    );
    fs::write(active.join("status"), "Uid:\t1000\t1000\n").unwrap();
    let mismatch = setup.output().unwrap();
    assert_eq!(mismatch.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&mismatch.stderr).contains("did not match"));
    fs::remove_file(active.join("cwd")).unwrap();
    symlink("/work tab", active.join("cwd")).unwrap();
    fs::rename(active.join("environ"), active.join("saved")).unwrap();
    assert_eq!(setup.output().unwrap().status.code(), Some(3));
    assert!(!home.exists() && !root.join(".bashrc").exists() && !root.join(".zshrc").exists());
    fs::rename(active.join("saved"), active.join("environ")).unwrap();
    let result = success(setup.output().unwrap());
    assert!(result.starts_with("__NETCATTY_OSC7_SETUP_SHELL__=zsh\n"));
    assert!(home.join("zsh/.zshrc").is_file());
    assert!(!root.join(".bashrc").exists() && !root.join(".zshrc").exists());
}
