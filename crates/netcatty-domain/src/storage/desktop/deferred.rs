//! Wait without a Local Storage handle or vault lock. The caller then opens
//! the latest profile and merges the history delta into its current state.
use super::*;

pub(super) fn wait(root: &Path) -> Result<(), DomainError> {
    indexed_db::wait_for_history(root).map_err(|_| invalid())
}

pub(super) fn read(data: &Desktop, doc: &mut Value, partial: &mut bool) -> Result<(), DomainError> {
    let reader = &seed::Recovery(&data.db, std::cell::Cell::from_mut(partial));
    indexed_db::seed(data, reader, doc, true).map(|_| ())
}
