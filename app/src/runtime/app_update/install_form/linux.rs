use super::InstallForm;

/// A future Linux adapter must prove package ownership or the authenticated
/// original AppImage identity on each invocation. No environment/path guesses.
pub(super) fn detect() -> Option<InstallForm> {
    None
}
