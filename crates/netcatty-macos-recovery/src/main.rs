//! Build separately and sign as the successor's ShipIt launch entry point.
#[cfg(target_os = "macos")]
#[allow(dead_code)]
#[path = "../../../app/src/upgrade_macos.rs"]
mod upgrade_macos;

#[cfg(target_os = "macos")]
mod macos_recovery {
    mod legacy;
    mod rescue;
    mod waiting;
    use super::upgrade_macos;
    use std::ffi::CString;
    use std::fs::{self, File};
    use std::io::{self, Error};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::MetadataExt;
    use std::path::Path;
    use std::process::Command;

    use upgrade_macos::install::{self, HELPER, MAIN, REQUIREMENT};
    mod successor;

    fn verify(app: &Path) -> io::Result<()> {
        if !app.symlink_metadata()?.is_dir()
            || !Command::new("/usr/bin/codesign")
                .args(["--verify", "--strict", "--deep", REQUIREMENT])
                .arg(app)
                .status()?
                .success()
        {
            return Err(Error::other("Untrusted recovery bundle"));
        }
        Ok(())
    }

    fn exchange(app: &Path, previous: &Path) -> io::Result<()> {
        verify(previous)?;
        let a = CString::new(app.as_os_str().as_bytes())?;
        let b = CString::new(previous.as_os_str().as_bytes())?;
        // SAFETY: both paths are live, nul-terminated strings. A single swap
        // avoids leaving the application missing if the launcher is killed.
        if unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP) } != 0 {
            return Err(Error::last_os_error());
        }
        File::open(app.parent().unwrap())?.sync_all()?;
        File::open(previous.parent().unwrap())?.sync_all()
    }

    // An anonymous socket belongs to this launch only. A stale file cannot
    // signal readiness, and an interrupted installer leaves no profile work.
    fn launch(mut command: Command) -> io::Result<bool> {
        use std::io::Read;
        use std::os::fd::OwnedFd;
        use std::os::unix::{net::UnixStream, process::CommandExt};
        use std::time::{Duration, Instant};
        let (mut reader, writer) = UnixStream::pair()?;
        reader.set_nonblocking(true)?;
        let mut child = match command
            .stdin(OwnedFd::from(writer))
            .process_group(0)
            .spawn()
        {
            Ok(child) => child,
            Err(_) => return Ok(false),
        };
        drop(command);
        let started = Instant::now();
        let mut notice = None;
        loop {
            // Read after checking exit so an immediate quit after the first
            // window cannot turn a successful launch into a rollback.
            let exited = child.try_wait()?.is_some();
            let mut byte = [0];
            match reader.read(&mut byte) {
                Ok(1) if byte == *b"1" => return Ok(true),
                Err(e) if e.kind() != io::ErrorKind::WouldBlock => return Err(e),
                _ if exited => return Ok(false),
                _ => (),
            }
            if notice.is_none() && started.elapsed() >= Duration::from_secs(10) {
                notice = Some(waiting::notify());
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    fn monitor(app: &Path, previous: &Path, installed: File, retained: File) -> io::Result<()> {
        let unchanged = |path: &Path, lock: &File| -> io::Result<()> {
            let expected = lock.metadata()?;
            let actual = path.symlink_metadata()?;
            if (expected.dev(), expected.ino()) != (actual.dev(), actual.ino()) {
                return Err(Error::other("Application changed during installation"));
            }
            Ok(())
        };
        unchanged(app, &installed)?;
        install::validate_bundle(app)?;
        let mut command = Command::new(app.join(MAIN));
        command.arg(upgrade_macos::SUPERVISED);
        if !launch(command)? {
            rescue::require_stopped_except(app, Some(std::process::id()))?;
            unchanged(app, &installed)?;
            unchanged(previous, &retained)?;
            exchange(app, previous)?;
        }
        Ok(())
    }

    pub fn run() -> io::Result<()> {
        let mut args = std::env::args_os().skip(1);
        match args.next().as_deref().and_then(|action| action.to_str()) {
            Some("--waiting-panel") => waiting::panel(),
            Some("--install-after-exit") => successor::run(args.collect()),
            Some("___launch___") => legacy::launch(args.collect()),
            Some("--adopt-legacy") => legacy::adopt(args.collect()),
            _ => Err(Error::other("Expected ShipIt launch request")),
        }
    }

    #[test]
    #[ignore = "requires staged signed packages"]
    fn signed_application_exchange() {
        let root = tempfile::tempdir().unwrap();
        let copy = |key: &str| {
            let path = root
                .path()
                .canonicalize()
                .unwrap()
                .join(key)
                .join("Netcatty.app");
            fs::create_dir(path.parent().unwrap()).unwrap();
            assert!(
                Command::new("/usr/bin/ditto")
                    .arg(std::env::var_os(key).unwrap())
                    .arg(&path)
                    .status()
                    .unwrap()
                    .success()
            );
            path
        };
        let app = copy("NETCATTY_OLD_FIXTURE");
        let next = copy("NETCATTY_SIGNED_FIXTURE");
        let original = app.metadata().unwrap().ino();
        install::validate_bundle(&next).unwrap();
        exchange(&app, &next).unwrap();
        install::validate_bundle(&app).unwrap();
        assert_eq!(next.metadata().unwrap().ino(), original);
        exchange(&app, &next).unwrap();
        assert_eq!(app.metadata().unwrap().ino(), original);
    }

    #[test]
    fn only_this_child_can_confirm_a_successful_launch() {
        const CHILD: &str = "NETCATTY_TEST_UPDATE_CHILD";
        if std::env::var_os(CHILD).is_some() {
            upgrade_macos::commit_healthy().unwrap();
            return;
        }
        let mut command = Command::new(std::env::current_exe().unwrap());
        command.env(CHILD, "1");
        command.args(["--exact", std::thread::current().name().unwrap()]);
        assert!(launch(command).unwrap());
        assert!(!launch(Command::new("/usr/bin/true")).unwrap());
        assert!(!launch(Command::new("/usr/bin/false")).unwrap());
    }
}

#[cfg(target_os = "macos")]
fn main() -> std::io::Result<()> {
    macos_recovery::run()
}

#[cfg(not(target_os = "macos"))]
fn main() {}
