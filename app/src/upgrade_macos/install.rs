use super::*;
use sha2::{Digest, Sha256};
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

#[path = "install_archive.rs"]
mod archive;

pub(crate) const HELPER: &str =
    "Contents/Frameworks/Squirrel.framework/Versions/A/Resources/ShipIt";
pub(crate) const MAIN: &str = "Contents/MacOS/Netcatty";
pub(crate) const REQUIREMENT: &str = "-R=identifier \"com.netcatty.app\" and anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] exists and certificate leaf[field.1.2.840.113635.100.6.1.13] exists and certificate leaf[subject.OU] = H7WS5L2ML4";

pub(crate) struct Prepared {
    stage: tempfile::TempDir,
    app: PathBuf,
    version: String,
}

pub(crate) fn version(s: &str) -> io::Result<[u32; 3]> {
    let mut parts = s.split('.');
    let mut result = [0; 3];
    for n in &mut result {
        let part = parts.next().unwrap_or_default();
        *n = part.parse().map_err(Error::other)?;
        if n.to_string() != part {
            return Err(Error::other("Noncanonical version"));
        }
    }
    if parts.next().is_some() {
        return Err(Error::other("Expected stable version"));
    }
    Ok(result)
}

// RC bundles share the final's numeric short version. Older signed bundles
// have only the short version and are stable releases.
pub(crate) fn bundle_version(app: &Path) -> io::Result<String> {
    let short = field(app, "CFBundleShortVersionString")?;
    let full = field(app, "NetcattyVersion").unwrap_or_else(|_| short.clone());
    if full.split('-').next() != Some(short.as_str()) {
        return Err(Error::other("Inconsistent bundle version"));
    }
    Ok(full)
}

fn release_order(full: &str) -> io::Result<([u32; 3], u16)> {
    let Some((core, suffix)) = full.split_once("-rc.") else {
        return Ok((version(full)?, u16::MAX));
    };
    let rc = suffix.parse::<u8>().map_err(Error::other)?;
    if rc == 0 || rc.to_string() != suffix {
        return Err(Error::other("Invalid release candidate"));
    }
    Ok((version(core)?, rc.into()))
}

#[cfg(test)]
fn newer(candidate: &Path, installed: &Path) -> io::Result<bool> {
    Ok(release_order(&bundle_version(candidate)?)? > release_order(&bundle_version(installed)?)?)
}

pub(crate) fn field(app: &Path, key: &str) -> io::Result<String> {
    let out = Command::new("/usr/bin/plutil")
        .args(["-extract", key, "raw", "-o", "-"])
        .arg(app.join("Contents/Info.plist"))
        .output()?;
    if !out.status.success() {
        return Err(Error::other("Missing bundle metadata"));
    }
    Ok(String::from_utf8(out.stdout)
        .map_err(Error::other)?
        .trim_end()
        .to_owned())
}

pub(crate) fn validate(app: &Path, next: &Path, expected: &str) -> io::Result<()> {
    // Automatic updates still require a stable manifest version.
    version(expected)?;
    validate_bundle(app)?;
    validate_candidate(app, next, expected)
}

// lipo is an Xcode shim on machines without the command line tools. Check the
// actual Mach-O slices, not whether Rosetta could launch a foreign executable.
fn has_native_slice(file: &Path) -> bool {
    use core_foundation::{
        array::CFArray, base::TCFType, bundle::CFBundleCopyExecutableArchitecturesForURL,
        number::CFNumber, url::CFURL,
    };
    let Some(url) = CFURL::from_path(file, false) else {
        return false;
    };
    // SAFETY: url lives through the call; Copy returns a retained array of CFNumbers or NULL.
    let slices = unsafe { CFBundleCopyExecutableArchitecturesForURL(url.as_concrete_TypeRef()) };
    if slices.is_null() {
        return false;
    }
    let slices = unsafe { CFArray::<CFNumber>::wrap_under_create_rule(slices) };
    let cpu = match std::env::consts::ARCH {
        "aarch64" => 0x0100_000c, // CPU_TYPE_ARM64
        "x86_64" => 0x0100_0007,  // CPU_TYPE_X86_64
        _ => return false,
    };
    slices.iter().any(|n| n.to_i32() == Some(cpu))
}

pub(crate) fn matching_executable(file: &Path) -> io::Result<bool> {
    let meta = file.symlink_metadata()?;
    // A truncated file can still have a valid architecture table. Verify the
    // bytes too; the enclosing bundle must separately satisfy REQUIREMENT.
    Ok(meta.is_file()
        && meta.permissions().mode() & 0o111 != 0
        && file.canonicalize()? == file
        && has_native_slice(file)
        && Command::new("/usr/bin/codesign")
            .args(["--verify", "--strict", "--all-architectures"])
            .arg(file)
            .status()?
            .success())
}

pub(crate) fn native_identity(bundle: &Path) -> io::Result<bool> {
    if field(bundle, "CFBundleExecutable")? != "Netcatty"
        || field(bundle, "CFBundleName")? != "Netcatty"
        || field(bundle, "NetcattyNativeRuntime")? != "gpui"
    {
        return Ok(false);
    }
    for legacy in [
        "Contents/Resources/app.asar",
        "Contents/Resources/app.asar.unpacked",
        "Contents/Frameworks/Electron Framework.framework",
    ] {
        match bundle.join(legacy).symlink_metadata() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e),
            Ok(_) => return Ok(false),
        }
    }
    Ok(true)
}

pub(crate) fn validate_bundle(bundle: &Path) -> io::Result<()> {
    if bundle.canonicalize()? != bundle
        || !Command::new("/usr/bin/codesign")
            .args(["--verify", "--deep", "--strict", REQUIREMENT])
            .arg(bundle)
            .status()?
            .success()
        || !native_identity(bundle).unwrap_or(false)
    {
        return Err(Error::other("Expected signed Netcatty GPUI bundle"));
    }
    for name in [MAIN, HELPER] {
        if !matching_executable(&bundle.join(name))? {
            return Err(Error::other("Invalid executable"));
        }
    }
    Ok(())
}

pub(crate) fn validate_candidate(app: &Path, next: &Path, expected: &str) -> io::Result<()> {
    validate_bundle(next)?;
    if field(next, "NetcattyPrivateLab").is_ok()
        || bundle_version(next)? != expected
        || release_order(expected)? <= release_order(&bundle_version(app)?)?
        || !Command::new("/usr/sbin/spctl")
            .args(["--assess", "--type", "execute"])
            .arg(next)
            .status()?
            .success()
    {
        return Err(Error::other(
            "Rejected update version or Gatekeeper assessment",
        ));
    }
    Ok(())
}

fn unpack(path: &Path, digest: &str, parent: &Path) -> io::Result<tempfile::TempDir> {
    let stage = tempfile::tempdir_in(parent)?;
    fs::set_permissions(stage.path(), fs::Permissions::from_mode(0o700))?;
    let mut copy = tempfile::tempfile_in(stage.path())?;
    io::copy(&mut File::open(path)?, &mut copy)?;
    use std::io::Seek;
    copy.rewind()?;
    let mut hash = Sha256::new();
    io::copy(&mut copy, &mut hash)?;
    if !format!("{:x}", hash.finalize()).eq_ignore_ascii_case(digest) {
        return Err(Error::other("ZIP digest mismatch"));
    }
    copy.rewind()?;
    let mut zip = zip::ZipArchive::new(copy).map_err(Error::other)?;
    archive::extract(&mut zip, stage.path())?;
    Ok(stage)
}

pub(crate) fn prepare(path: &Path, version: &str, sha256: &str) -> Result<Prepared, String> {
    let run = || -> io::Result<Prepared> {
        let exe = std::env::current_exe()?.canonicalize()?;
        let app = exe
            .ancestors()
            .nth(3)
            .ok_or_else(|| Error::other("Missing bundle"))?;
        if !app.ends_with("Netcatty.app") || exe != app.join(MAIN) {
            return Err(Error::other("Not a packaged installation"));
        }
        let stage = unpack(path, sha256, app.parent().unwrap())?;
        validate(app, &stage.path().join("Netcatty.app"), version)?;
        Ok(Prepared {
            stage,
            app: app.into(),
            version: version.into(),
        })
    };
    run().map_err(|e| e.to_string())
}

impl Prepared {
    pub(crate) fn authorize(self) -> Result<(), String> {
        Command::new(self.app.join(HELPER))
            .arg("--install-after-exit")
            .arg(&self.app)
            .arg(self.stage.path())
            .arg(self.version)
            .arg(std::process::id().to_string())
            .spawn()
            .map_err(|e| e.to_string())?;
        let _ = self.stage.keep();
        Ok(())
    }
}

#[cfg(test)]
#[path = "install_layout_tests.rs"]
mod layout_tests;

#[cfg(test)]
#[test]
fn reject_wrong_digest_and_outside_bundle_before_extraction() {
    use std::io::Write;
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("update.zip");
    for name in [
        "Netcatty.app/Contents/data",
        "other/data",
        "Netcatty.app/../outside",
    ] {
        let mut writer = zip::ZipWriter::new(File::create(&path).unwrap());
        writer
            .start_file(
                name,
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored),
            )
            .unwrap();
        writer.write_all(b"payload").unwrap();
        writer.finish().unwrap();
        let digest = format!("{:x}", Sha256::digest(fs::read(&path).unwrap()));
        assert!(unpack(&path, "bad", tmp.path()).is_err());
        let result = unpack(&path, &digest, tmp.path());
        if name == "Netcatty.app/Contents/data" {
            let stage = result.unwrap();
            assert_eq!(fs::read(stage.path().join(name)).unwrap(), b"payload");
        } else {
            assert!(result.is_err());
        }
    }
}

#[test]
#[ignore = "requires NETCATTY_SIGNED_FIXTURE"]
fn signed_electron_is_not_a_gpui_successor() {
    let app = PathBuf::from(std::env::var_os("NETCATTY_SIGNED_FIXTURE").unwrap())
        .canonicalize()
        .unwrap();
    assert_eq!(field(&app, "CFBundleShortVersionString").unwrap(), "1.2.4");
    assert_eq!(
        validate(&app, &app, "1.2.4").unwrap_err().to_string(),
        "Expected signed Netcatty GPUI bundle"
    );
}

#[test]
fn dropping_preparation_never_launches_or_retains_candidate() {
    fn send<T: Send>() {}
    send::<Prepared>();
    let stage = tempfile::tempdir().unwrap();
    let path = stage.path().to_owned();
    drop(Prepared {
        stage,
        app: path.clone(),
        version: "2.0.0".into(),
    });
    assert!(!path.exists());
    assert!(version("2.0.0").unwrap() > version("1.99.9").unwrap());
    for bad in ["v2.0.0", "2.0.0-beta", "2.0", "02.0.0"] {
        assert!(version(bad).is_err());
    }
}

#[test]
fn missing_installer_does_not_leave_a_staged_candidate() {
    let stage = tempfile::tempdir().unwrap();
    let path = stage.path().to_owned();
    let prepared = Prepared {
        stage,
        app: path.join("missing.app"),
        version: "2.0.0".into(),
    };
    assert!(prepared.authorize().is_err());
    assert!(!path.exists());
}
