//! Conservative package identity for verified *manual* Linux download handoff.
//! A user environment variable (including APPIMAGE) is never install evidence.
use netcatty_domain::release_check::InstallForm;
use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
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

fn query(tool: &str, args: &[&str]) -> Option<String> {
    if !trusted(Path::new(tool), false) {
        return None;
    }
    // Do not load a user's package-manager configuration, locale or PATH.
    let output = Command::new(tool)
        .args(args)
        .env_clear()
        .env("HOME", "/")
        .env("LC_ALL", "C")
        .env("PATH", "/usr/bin:/bin")
        .current_dir("/")
        .output()
        .ok()?;
    if !output.status.success() || !output.stderr.is_empty() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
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
    (row == format!("netcatty\t0\t{version}\t1\t{arch}\n"))
        .then_some(InstallForm::LinuxRpm)
}

fn pacman(version: &str, arch: &str) -> Option<InstallForm> {
    let owner = query(
        "/usr/bin/pacman",
        &["--root", "/", "--dbpath", "/var/lib/pacman", "-Qoq", INSTALLED_EXE],
    )?;
    if owner != "netcatty\n" {
        return None;
    }
    let info = query(
        "/usr/bin/pacman",
        &["--root", "/", "--dbpath", "/var/lib/pacman", "-Qi", "netcatty"],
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
