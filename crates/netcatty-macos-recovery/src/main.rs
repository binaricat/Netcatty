//! Build separately and sign as the successor's ShipIt launch entry point.
#[cfg(target_os = "macos")]
#[allow(dead_code)]
#[path = "../../../app/src/upgrade_macos.rs"]
mod upgrade_macos;
#[cfg(all(test, target_os = "macos"))]
#[path = "../../../app/src/upgrade_startup.rs"]
mod upgrade_startup;

#[cfg(target_os = "macos")]
mod macos_recovery {
    mod legacy;
    mod prepare;
    mod rescue;
    mod salvage;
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
        #[cfg(test)]
        successor::interrupt("after-swap");
        File::open(app.parent().unwrap())?.sync_all()?;
        File::open(previous.parent().unwrap())?.sync_all()
    }

    #[cfg(test)]
    fn supervise(
        base: &Path,
        app: &Path,
        previous: &Path,
        candidate: &mut Command,
    ) -> io::Result<()> {
        let state = base.join(".netcatty-upgrade");
        let lock = File::open(app)?;
        lock.try_lock().map_err(|_| Error::other("Launcher busy"))?;
        let fresh = !state.try_exists()?;
        if fresh {
            // Squirrel supplies only the destination, never the source build.
            rescue::authorize_launch(base, app, previous.parent().unwrap())?;
        }
        let _source_locks = prepare::stage(base, app, previous)?;
        monitor(base, app, previous, candidate, lock, fresh)
    }

    fn monitor(
        base: &Path,
        app: &Path,
        previous: &Path,
        candidate: &mut Command,
        lock: File,
        fresh: bool,
    ) -> io::Result<()> {
        let state = base.join(".netcatty-upgrade");
        let receipt = state.join("rollback-inode");
        let identity = |path: &Path| -> io::Result<String> {
            let meta = path.symlink_metadata()?;
            Ok(format!("{}:{}", meta.dev(), meta.ino()))
        };
        if receipt.try_exists()? {
            let expected = fs::read_to_string(&receipt)?;
            if identity(app)? == expected {
                verify(app)?;
                legacy::verify_transaction_rescue(
                    &state,
                    previous.parent().unwrap(),
                    app,
                    previous,
                )?;
                File::open(app.parent().unwrap())?.sync_all()?;
                return File::open(previous.parent().unwrap())?.sync_all();
            }
            if identity(previous)? != expected {
                return Err(Error::other("Recovery bundle changed"));
            }
            verify(previous)?;
        } else {
            use std::io::Write;
            verify(previous)?;
            let mut file = File::create_new(&receipt)?;
            file.write_all(identity(previous)?.as_bytes())?;
            file.sync_all()?;
        }
        File::open(&state)?.sync_all()?;
        verify(previous)?;
        if fresh {
            use std::os::fd::AsRawFd;
            use std::os::unix::process::CommandExt;
            let fd = lock.as_raw_fd();
            candidate.env(upgrade_macos::handoff::FD, fd.to_string());
            // Terminal Ctrl-C cancels the helper, never an authorization dialog's owner.
            candidate
                .process_group(0)
                .stdin(std::process::Stdio::null());
            #[cfg(test)]
            successor::interrupt("before-spawn");
            // SAFETY: fcntl is async-signal-safe. Keep the same flock alive in
            // the child if its supervisor dies before the profile opens.
            unsafe {
                candidate.pre_exec(move || {
                    if libc::fcntl(fd, libc::F_SETFD, 0) < 0 {
                        return Err(Error::last_os_error());
                    }
                    Ok(())
                });
            }
            // A failed spawn never owned the profile. A wait error, however,
            // cannot establish termination and must not trigger replacement.
            if let Ok(mut child) = candidate.spawn() {
                let started = std::time::Instant::now();
                let mut notice = None;
                while child.try_wait()?.is_none() {
                    if state.join("healthy").try_exists()? {
                        match upgrade_macos::StateLock::acquire(&state) {
                            Ok(barrier) => {
                                barrier.sync()?;
                                // The live candidate inherited this open file description.
                                // Dropping only our descriptor leaves its flock in place.
                                return lock.unlock();
                            }
                            Err(e) if e.kind() == io::ErrorKind::WouldBlock => (),
                            Err(e) => return Err(e),
                        }
                    } else if notice.is_none() && started.elapsed().as_secs() >= 10 {
                        notice = Some(waiting::notify());
                    }
                    std::thread::sleep(std::time::Duration::from_millis(200));
                }
            }
        }
        #[cfg(test)]
        successor::interrupt("before-rollback");
        legacy::verify_transaction_rescue(&state, previous.parent().unwrap(), previous, app)?;
        upgrade_macos::after_exit(base, || {
            legacy::recheck_transaction_rescue(&state, previous.parent().unwrap(), previous, app)?;
            exchange(app, previous)
        })
    }

    pub fn run() -> io::Result<()> {
        let mut args = std::env::args_os().skip(1);
        let action = args.next().ok_or_else(|| Error::other("Missing action"))?;
        if action == "--waiting-panel" {
            return waiting::panel();
        }
        if action == "--list-rejected" || action == "--export-rejected" {
            let base = dirs::data_dir().ok_or_else(|| Error::other("No Application Support"))?;
            return salvage::run(&base, action == "--list-rejected", args.collect());
        }
        if action == "--recover-after-exit" {
            return successor::resume(args.collect());
        }
        if action == "--install-after-exit" {
            return successor::run(args.collect());
        }
        if action == "--install-protected"
            || action == "--resume-protected"
            || action == "--check-protected"
        {
            let result = rescue::controlled::run(&action, args.collect());
            if action == "--resume-protected"
                && matches!(&result, Err(error) if error.kind() == io::ErrorKind::StorageFull)
            {
                eprintln!(
                    "Recovery could not finish. Free space on the application and profile volumes by moving unrelated files. Keep both apps, both profiles and all hidden upgrade folders. Quit Netcatty and retry --resume-protected with the same path."
                );
            }
            return result;
        }
        if action == "--protect-before-install" || action == "--restore-before-launch" {
            return rescue::run(action == "--protect-before-install", args.collect());
        }
        if action == "___launch___" {
            return legacy::launch(args.collect());
        }
        if action == "--adopt-legacy" {
            return legacy::adopt(args.collect());
        }
        if action == "--recover-legacy" {
            return legacy::recover(args.collect());
        }
        if action != "--resume-upgrade" {
            return Err(Error::other("Expected ShipIt launch request"));
        }
        let app = fs::canonicalize(args.next().ok_or_else(|| Error::other("Missing bundle"))?)?;
        let helper = app.join(HELPER);
        if args.next().is_some() || helper != std::env::current_exe()?.canonicalize()? {
            return Err(Error::other("Refusing unrelated bundle"));
        }
        verify(&app)?;
        let base = dirs::data_dir().ok_or_else(|| Error::other("No Application Support"))?;
        let previous = app.parent().unwrap().join(".netcatty-rescue/Netcatty.app");
        resume_upgrade(&base, &app, &previous)
    }

    fn resume_upgrade(base: &Path, app: &Path, previous: &Path) -> io::Result<()> {
        let state = base.join(".netcatty-upgrade");
        if !upgrade_macos::directory(&state)? || !app.ends_with("Netcatty.app") {
            return Err(Error::other("No recorded upgrade to resume"));
        }
        if state.join("handoff").try_exists()? {
            return successor::recover(base, app);
        }
        let lock = File::open(app)?;
        lock.try_lock().map_err(|_| Error::other(
            "Netcatty is still active. Finish or cancel authorization and quit Netcatty before retrying. No changes made.",
        ))?;
        if !state.join("rollback-inode").symlink_metadata()?.is_file() {
            return Err(Error::other("Missing rollback receipt"));
        }
        monitor(
            base,
            app,
            previous,
            &mut Command::new(app.join(MAIN)),
            lock,
            false,
        )
    }

    #[cfg(test)]
    mod manual_tests;
    #[cfg(test)]
    mod tests;
    #[cfg(test)]
    mod watchdog_tests;
}

#[cfg(target_os = "macos")]
fn main() -> std::io::Result<()> {
    macos_recovery::run()
}

#[cfg(not(target_os = "macos"))]
fn main() {}
