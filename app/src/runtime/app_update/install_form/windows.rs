use super::InstallForm;

/// A future Windows adapter must prove the running executable's exact
/// installed form and revalidate its receipt on each invocation. No guesses.
pub(super) fn detect() -> Option<InstallForm> {
    None
}
