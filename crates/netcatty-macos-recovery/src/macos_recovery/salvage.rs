//! Offline recovery never installs a profile over an existing directory.
use super::*;
use std::io::Write;
#[cfg(test)]
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

const NAMES: [&str; 2] = ["netcatty", "netcatty-gpui"];
const RECEIPT: &str = "recovery-v1";

fn identity(path: &Path) -> io::Result<String> {
    let meta = path.symlink_metadata()?;
    if !meta.is_dir() {
        return Err(Error::other("Not a profile directory"));
    }
    Ok(format!("{}-{}", meta.dev(), meta.ino()))
}

fn binding(root: &Path, suffix: &str) -> io::Result<String> {
    let mut key = identity(root)?;
    for name in NAMES {
        key.push('-');
        key.push_str(&identity(&root.join(format!("{name}{suffix}")))?);
    }
    Ok(key)
}

pub(super) fn record(prepared: &Path, version: &str) -> io::Result<()> {
    install::version(version)?;
    let mut out = File::create_new(prepared.join(RECEIPT))?;
    writeln!(out, "{version} {}", binding(prepared, "")?)?;
    out.sync_all()
}

fn inspect(failed: &Path) -> io::Result<(String, String)> {
    inspect_pair(failed, ".rejected")
}

// A rollback before first open archives both untouched working copies.
fn unopened_pair(failed: &Path) -> io::Result<bool> {
    inspect_pair(failed, "")?;
    for entry in fs::read_dir(failed)? {
        let name = entry?.file_name();
        if name != RECEIPT && !NAMES.iter().any(|profile| name == *profile) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn inspect_pair(failed: &Path, suffix: &str) -> io::Result<(String, String)> {
    let id = binding(failed, suffix)?;
    let path = failed.join(RECEIPT);
    let meta = path.symlink_metadata()?;
    if !meta.is_file() || meta.nlink() != 1 || meta.len() > 256 {
        return Err(Error::other("Invalid recovery receipt"));
    }
    let text = fs::read_to_string(path)?;
    let version = text
        .strip_suffix(&format!(" {id}\n"))
        .ok_or_else(|| Error::other("Profiles do not belong to this generation"))?;
    install::version(version)?;
    Ok((id, version.into()))
}

#[cfg(test)]
thread_local! {
    static FAIL_SPACE: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
}

fn sync_export(base: &Path) -> io::Result<()> {
    #[cfg(test)]
    if FAIL_SPACE.get() == Some("published") {
        return Err(Error::from_raw_os_error(libc::ENOSPC));
    }
    File::open(base)?.sync_all()
}

fn export(base: &Path, failed: &Path, id: &str, version: &str) -> io::Result<PathBuf> {
    let dest = base.join(format!("Netcatty Recovered {version} {id}"));
    match dest.symlink_metadata() {
        Ok(_) => {
            return Err(Error::new(
                io::ErrorKind::AlreadyExists,
                format!(
                    "Destination already exists: {}. This copy is unverified. Keep both source profiles and move the existing destination aside before retrying --export-rejected {id} {version}.",
                    dest.display()
                ),
            ));
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let tmp = tempfile::Builder::new()
        .prefix(".netcatty-export-")
        .tempdir_in(base)?;
    prepare::security::private(tmp.path())?;
    let mut locks = Vec::new();
    for name in NAMES {
        prepare::copy_tree(
            &failed.join(format!("{name}.rejected")),
            &tmp.path().join(name),
            &mut locks,
        )?;
        #[cfg(test)]
        successor::interrupt("during-export");
        #[cfg(test)]
        if FAIL_SPACE.get() == Some("copy") {
            return Err(Error::from_raw_os_error(libc::ENOSPC));
        }
    }
    if inspect(failed)? != (id.into(), version.into()) {
        return Err(Error::other("Recovery source changed"));
    }
    File::open(tmp.path())?.sync_all()?;
    let from = CString::new(tmp.path().as_os_str().as_bytes())?;
    let to = CString::new(dest.as_os_str().as_bytes())?;
    // SAFETY: both strings live through the call. EXCL also protects empty destinations.
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) } != 0 {
        return Err(Error::last_os_error());
    }
    let _ = tmp.keep();
    sync_export(base).map_err(|e| {
        Error::new(e.kind(),format!(
            "Copy published at {} but directory sync failed: {e}. Keep the source and verify the copy before use.",
            dest.display()
        ))
    })?;
    Ok(dest)
}

pub(super) fn run(base: &Path, list: bool, args: Vec<std::ffi::OsString>) -> io::Result<()> {
    if args.len() != if list { 0 } else { 2 } {
        return Err(Error::other(
            "Use --list-rejected or --export-rejected ID VERSION",
        ));
    }
    let mut states = vec![base.join(".netcatty-upgrade")];
    for entry in fs::read_dir(base)? {
        let entry = entry?;
        if entry
            .file_name()
            .as_bytes()
            .starts_with(b".netcatty-history-")
            && entry.file_type()?.is_dir()
        {
            states.push(entry.path().join("transaction"));
        }
    }
    let mut count = 0;
    for state in states {
        if !upgrade_macos::directory(&state)? {
            continue;
        }
        let _lock = upgrade_macos::StateLock::acquire(&state)?;
        let failed = state.join("failed");
        if !upgrade_macos::directory(&failed)? {
            continue;
        }
        for phase in ["prepared", "pending", "committing", "healthy"] {
            if upgrade_macos::directory(&state.join(phase))? {
                return Err(Error::other("Conflicting upgrade generations"));
            }
        }
        let (id, version) = match inspect(&failed) {
            Ok(pair) => pair,
            Err(_) if matches!(unopened_pair(&failed), Ok(true)) => continue,
            Err(e) => {
                eprintln!("Cannot verify {:?}: {e}. Keep both directories.", failed);
                continue;
            }
        };
        if list {
            count += 1;
            println!("--export-rejected {id} {version}");
            let dest = base.join(format!("Netcatty Recovered {version} {id}"));
            if dest.try_exists()? {
                println!(
                    "Destination already exists, will not replace: {}",
                    dest.display()
                );
            }
        } else if args[0] == id.as_str() && args[1] == version.as_str() {
            let dest = export(base, &failed, &id, &version)?;
            println!("Recovered offline copy: {}", dest.display());
            return Ok(());
        }
    }
    if !list {
        return Err(Error::other(
            "No matching verified profile pair and version",
        ));
    }
    if count == 0 {
        println!("No verified failed upgrade pairs found.");
    }
    Ok(())
}

#[cfg(test)]
mod tests;

#[cfg(all(test, feature = "profile-roundtrip"))]
mod cold_read;
