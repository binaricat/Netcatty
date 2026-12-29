//! Wait without a Local Storage handle or vault lock. The caller then opens
//! the latest profile and merges the history delta into its current state.
use super::*;

pub(super) fn wait(root: &Path) -> Result<(), DomainError> {
    indexed_db::wait_for_history(root).map_err(|_| invalid())
}

pub(super) fn read(data: &Desktop, doc: &mut Value, partial: &mut bool) -> Result<(), DomainError> {
    if !indexed_db::exists(&data.root) {
        return Err(invalid());
    }
    // This is the caller's working copy. Do not let a chat created while
    // waiting hide the old list; the caller merges by ID after decoding.
    doc["payload"]["aiSessions"] = Value::Null;
    #[cfg(any(target_os = "linux", windows))]
    let reader = &seed::Recovery(&data.db, std::cell::Cell::from_mut(partial));
    #[cfg(target_os = "macos")]
    let reader = { let _ = partial; data };
    indexed_db::seed(data, reader, doc).map(|_| ())
}
