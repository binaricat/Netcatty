use super::*;

#[cfg(test)]
mod tests;
pub(super) fn check_directory(root: &Path, dir: &Path) -> Result<(), ()> {
    #[cfg(windows)]
    for path in dir.ancestors() {
        windows_io::check_directory(path)?;
    }
    #[cfg(target_os = "linux")]
    for path in [root, dir] {
        use std::os::unix::fs::MetadataExt;
        let m = path.symlink_metadata().map_err(|_| ())?;
        if !m.is_dir() || m.mode() & 0o022 != 0 || m.uid() != rustix::process::geteuid().as_raw() {
            return Err(());
        }
    }
    if !root.is_absolute() {
        return Err(());
    }
    Ok(())
}
