use super::*;

pub(super) const RECEIPT: &str = ".electron-first-window";

#[cfg(target_os = "linux")]
pub(super) fn move_new(from: &Path, to: &Path) -> Result<(), DomainError> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE).map_err(|_| invalid())
}
