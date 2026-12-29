use super::*;

// An in-bundle recovery helper itself is a ShipIt process. Exclude only the
// caller's exact PID when explicitly requested by the protected legacy path.
fn blocking_process(line: &[u8], app: &Path, except: Option<u32>) -> bool {
    let line = line.trim_ascii_start();
    if line.is_empty() {
        return false;
    }
    let Some(split) = line.iter().position(u8::is_ascii_whitespace) else {
        return true;
    };
    let Some(pid) = std::str::from_utf8(&line[..split])
        .ok()
        .and_then(|value| value.parse::<u32>().ok())
    else {
        return true;
    };
    if except == Some(pid) {
        return false;
    }
    let path = Path::new(std::ffi::OsStr::from_bytes(
        line[split..].trim_ascii_start(),
    ));
    path.starts_with(app)
        || (path.ends_with("ShipIt")
            && path.components().any(|part| {
                part.as_os_str() == "Netcatty.app" || part.as_os_str() == "com.netcatty.app.ShipIt"
            }))
}

pub(super) fn require_stopped_except(app: &Path, except: Option<u32>) -> io::Result<()> {
    let output = Command::new("/bin/ps")
        .args(["-axww", "-o", "pid=,comm="])
        .output()?;
    if !output.status.success()
        || output.stdout.is_empty()
        || output
            .stdout
            .split(|c| *c == b'\n')
            .any(|line| blocking_process(line, app, except))
    {
        return Err(Error::other(
            "Quit Netcatty and wait for the installer to exit",
        ));
    }
    Ok(())
}

#[test]
fn process_guard_excludes_only_exact_recovery_pid() {
    let app = Path::new("/QA/Netcatty.app");
    let own =
        b" 123 /QA/Netcatty.app/Contents/Frameworks/Squirrel.framework/Versions/A/Resources/ShipIt";
    let other =
        b" 124 /QA/Netcatty.app/Contents/Frameworks/Squirrel.framework/Versions/A/Resources/ShipIt";
    let old = b" 125 /Other/Netcatty.app/Contents/Frameworks/Squirrel.framework/Versions/A/Resources/ShipIt";
    assert!(blocking_process(own, app, None));
    assert!(!blocking_process(own, app, Some(123)));
    assert!(blocking_process(other, app, Some(123)));
    assert!(blocking_process(old, app, Some(123)));
    assert!(blocking_process(
        b" 126 /QA/Netcatty.app/Contents/MacOS/netcatty-gpui",
        app,
        Some(123)
    ));
}

// Run the real process-table guard from an in-bundle test executable with the
// exact ShipIt path. No application code, profile, or signed bundle is changed.
#[test]
fn in_bundle_process_guard_worker() {
    let Some(app) = std::env::var_os("NC_TEST_PROCESS_GUARD_APP") else {
        return;
    };
    let app = Path::new(&app);
    assert!(require_stopped_except(app, None).is_err());
    require_stopped_except(app, Some(std::process::id())).unwrap();
}

#[test]
fn in_bundle_process_guard_excludes_own_pid() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().canonicalize().unwrap().join("Netcatty.app");
    let helper = app.join(HELPER);
    fs::create_dir_all(helper.parent().unwrap()).unwrap();
    fs::copy(std::env::current_exe().unwrap(), &helper).unwrap();
    assert!(
        Command::new(&helper)
            .args([
                "--exact",
                "macos_recovery::rescue::in_bundle_process_guard_worker"
            ])
            .env("NC_TEST_PROCESS_GUARD_APP", &app)
            .status()
            .unwrap()
            .success()
    );
}
