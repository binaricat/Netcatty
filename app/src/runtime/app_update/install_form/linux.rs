//! Conservative package identity for verified *manual* Linux download handoff.
//! A user environment variable (including APPIMAGE) is never install evidence.
use netcatty_domain::release_check::InstallForm;
use std::{
    fs,
    io::{ErrorKind, Read},
    os::{
        fd::OwnedFd,
        unix::{fs::MetadataExt, net::UnixStream},
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const INSTALLED_EXE: &str = "/usr/lib/netcatty/netcatty";
const DPKG_STATUS: &str = "/var/lib/dpkg/status";
const PACMAN_DB: &str = "/var/lib/pacman/local";

pub(super) fn detect() -> Option<InstallForm> {
    let path = Path::new(INSTALLED_EXE);
    if std::env::current_exe().ok()? != path || !trusted(path, false) {
        return None;
    }
    // A package replacement may leave this process running a deleted image.
    let running = fs::metadata("/proc/self/exe").ok()?;
    let installed = fs::metadata(path).ok()?;
    if (running.dev(), running.ino()) != (installed.dev(), installed.ino()) {
        return None;
    }
    detect_database(env!("CARGO_PKG_VERSION"))
}

// Require canonical, root-owned, non-group/other-writable objects *and*
// directories. In particular, a user-owned lookalike or symlink is not proof.
fn trusted(path: &Path, directory: bool) -> bool {
    if !path.is_absolute() || fs::canonicalize(path).ok().as_deref() != Some(path) {
        return false;
    }
    path.ancestors().enumerate().all(|(index, part)| {
        fs::symlink_metadata(part).is_ok_and(|m| {
            m.uid() == 0
                && m.mode() & 0o022 == 0
                && if index == 0 && !directory {
                    m.is_file()
                } else {
                    m.is_dir()
                }
        })
    })
}

fn present(path: &Path) -> Option<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Some(true),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Some(false),
        Err(_) => None,
    }
}

const QUERY_TIMEOUT: Duration = Duration::from_millis(1250);
const QUERY_OUTPUT_LIMIT: usize = 8192;

// Only our own socket readers are nonblocking. The package manager receives
// ordinary blocking stdout/stderr descriptors and never inherits the user stdin.
fn query(tool: &str, args: &[&str]) -> Option<String> {
    if !trusted(Path::new(tool), false) {
        return None;
    }
    bounded_query(tool, args, QUERY_TIMEOUT)
}

fn bounded_query(tool: &str, args: &[&str], timeout: Duration) -> Option<String> {
    let (mut stdout, stdout_writer) = UnixStream::pair().ok()?;
    let (mut stderr, stderr_writer) = UnixStream::pair().ok()?;
    stdout.set_nonblocking(true).ok()?;
    stderr.set_nonblocking(true).ok()?;
    let mut child = Command::new(tool)
        .args(args)
        .env_clear()
        .env("HOME", "/")
        .env("LC_ALL", "C")
        .env("PATH", "/usr/bin:/bin")
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::from(OwnedFd::from(stdout_writer)))
        .stderr(Stdio::from(OwnedFd::from(stderr_writer)))
        .spawn()
        .ok()?;
    let deadline = Instant::now() + timeout;
    let result = (|| {
        let mut out = Vec::new();
        let mut err = Vec::new();
        loop {
            if Instant::now() >= deadline {
                return None;
            }
            let out_done = drain(&mut stdout, &mut out)?;
            let err_done = drain(&mut stderr, &mut err)?;
            if !err.is_empty() || out.len() + err.len() > QUERY_OUTPUT_LIMIT {
                return None;
            }
            if let Some(status) = child.try_wait().ok()? {
                if out_done && err_done {
                    return status
                        .success()
                        .then(|| String::from_utf8(out).ok())
                        .flatten();
                }
            }
            thread::sleep(Duration::from_millis(10));
        }
    })();
    // Only reap/terminate this process, never a process group or another user's
    // package-manager process. Successful try_wait has already reaped it.
    if !matches!(child.try_wait(), Ok(Some(_))) {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

// Stop at the cap even if a child produces data indefinitely. A socket that
// remains open after its writer exits is still subject to the same deadline.
fn drain(stream: &mut UnixStream, bytes: &mut Vec<u8>) -> Option<bool> {
    let mut buf = [0; 1024];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => return Some(true),
            Ok(n) => {
                if bytes.len() + n > QUERY_OUTPUT_LIMIT {
                    return None;
                }
                bytes.extend_from_slice(&buf[..n]);
            }
            Err(err) if err.kind() == ErrorKind::WouldBlock => return Some(false),
            Err(err) if err.kind() == ErrorKind::Interrupted => return Some(false),
            Err(_) => return None,
        }
    }
}

fn architecture() -> Option<(&'static str, &'static str)> {
    match std::env::consts::ARCH {
        "x86_64" => Some(("amd64", "x86_64")),
        "aarch64" => Some(("arm64", "aarch64")),
        _ => None,
    }
}

fn dpkg(version: &str, arch: &str) -> Option<InstallForm> {
    let owner = query("/usr/bin/dpkg-query", &["-S", INSTALLED_EXE])?;
    let qualified = format!("netcatty:{arch}");
    if owner != format!("netcatty: {INSTALLED_EXE}\n")
        && owner != format!("{qualified}: {INSTALLED_EXE}\n")
    {
        return None;
    }
    let row = query(
        "/usr/bin/dpkg-query",
        &[
            "-W",
            "-f=${binary:Package}\\t${Version}\\t${Architecture}\\t${db:Status-Abbrev}\\n",
            "netcatty",
        ],
    )?;
    (row == format!("netcatty\t{version}\t{arch}\tii \n")
        || row == format!("{qualified}\t{version}\t{arch}\tii \n"))
    .then_some(InstallForm::LinuxDeb)
}

// Fedora uses /usr/lib/sysimage/rpm; older RPM systems use /var/lib/rpm.
// The latter may be a root-owned compatibility symlink. Deduplicate the two
// only when they resolve to the same trusted database.
fn rpm_databases() -> Option<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for candidate in ["/usr/lib/sysimage/rpm", "/var/lib/rpm"] {
        let path = Path::new(candidate);
        if !present(path)? {
            continue;
        }
        let metadata = fs::symlink_metadata(path).ok()?;
        if !trusted(path.parent()?, true) || metadata.uid() != 0 {
            return None;
        }
        let canonical = fs::canonicalize(path).ok()?;
        if !trusted(&canonical, true) {
            return None;
        }
        let mut found = false;
        for filename in ["rpmdb.sqlite", "Packages", "Packages.db"] {
            let file = canonical.join(filename);
            if present(&file)? {
                if !trusted(&file, false) {
                    return None;
                }
                found = true;
            }
        }
        if found && !paths.contains(&canonical) {
            paths.push(canonical);
        }
    }
    Some(paths)
}

fn rpm(database: &Path, version: &str, arch: &str) -> Option<InstallForm> {
    let row = query(
        "/usr/bin/rpm",
        &[
            "--noplugins",
            "--dbpath",
            database.to_str()?,
            "-qf",
            INSTALLED_EXE,
            "--queryformat",
            "%{NAME}\\t%{EPOCHNUM}\\t%{VERSION}\\t%{RELEASE}\\t%{ARCH}\\n",
        ],
    )?;
    (row == format!("netcatty\t0\t{version}\t1\t{arch}\n")).then_some(InstallForm::LinuxRpm)
}

fn pacman(version: &str, arch: &str) -> Option<InstallForm> {
    let owner = query(
        "/usr/bin/pacman",
        &[
            "--root",
            "/",
            "--dbpath",
            "/var/lib/pacman",
            "-Qoq",
            INSTALLED_EXE,
        ],
    )?;
    if owner != "netcatty\n" {
        return None;
    }
    let info = query(
        "/usr/bin/pacman",
        &[
            "--root",
            "/",
            "--dbpath",
            "/var/lib/pacman",
            "-Qi",
            "netcatty",
        ],
    )?;
    let expected = format!("{version}-1");
    let mut name = None;
    let mut release = None;
    let mut architecture = None;
    for line in info.lines() {
        if let Some((field, value)) = line.split_once(':') {
            let slot = match field.trim() {
                "Name" => &mut name,
                "Version" => &mut release,
                "Architecture" => &mut architecture,
                _ => continue,
            };
            if slot.replace(value.trim()).is_some() {
                return None;
            }
        }
    }
    (name == Some("netcatty") && release == Some(expected.as_str()) && architecture == Some(arch))
        .then_some(InstallForm::LinuxPacman)
}

fn detect_database(version: &str) -> Option<InstallForm> {
    let (deb_arch, rpm_arch) = architecture()?;
    let status = Path::new(DPKG_STATUS);
    let pacman_db = Path::new(PACMAN_DB);
    let has_deb = present(status)?;
    let has_pacman = present(pacman_db)?;
    let rpms = rpm_databases()?;
    if (has_deb && !trusted(status, false))
        || (has_pacman && !trusted(pacman_db, true))
        || usize::from(has_deb) + usize::from(has_pacman) + rpms.len() != 1
    {
        return None;
    }
    if has_deb {
        dpkg(version, deb_arch)
    } else if has_pacman {
        pacman(version, rpm_arch)
    } else {
        rpm(rpms.first()?, version, rpm_arch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_query_limits_fail_closed() {
        assert_eq!(
            bounded_query("/usr/bin/printf", &["hello"], QUERY_TIMEOUT).as_deref(),
            Some("hello")
        );
        let start = Instant::now();
        assert_eq!(
            bounded_query("/usr/bin/sleep", &["15"], Duration::from_millis(125)),
            None
        );
        assert!(start.elapsed() < Duration::from_secs(3));
        assert_eq!(bounded_query("/usr/bin/yes", &[], QUERY_TIMEOUT), None);
        assert_eq!(bounded_query("/usr/bin/false", &[], QUERY_TIMEOUT), None);
        assert_eq!(
            bounded_query(
                "/usr/bin/ls",
                &["/no-such-netcatty-test-file"],
                QUERY_TIMEOUT
            ),
            None
        );
    }
}
