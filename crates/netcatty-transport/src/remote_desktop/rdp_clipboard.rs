//! RDP CLIPRDR clipboard echo guard and local push gating (`10e2-044`, `10e2-045`, `10e2-046`).
//!
//! 1:1 port of Electron `domain/rdpClipboard.ts`:
//! - `fingerprint_rdp_clipboard_png`: FNV-1a 32-bit hash + byte length for PNG echo detection.
//! - `next_rdp_clipboard_guard_state`: captures `(last_text, last_png_fingerprint)` snapshot.
//! - `should_push_local_clipboard_to_rdp`: blocks all pushes in `view_only` mode (even forced),
//!   blocks automatic pushes when `!clipboard_sync_enabled` or `staged_local_file_count > 0`,
//!   and lets explicit `force: true` override the automatic gates.
//! - `select_rdp_clipboard_data`: suppresses unchanged `(text, png_fingerprint)` echoes unless
//!   forced, emits all present formats whenever either changed, and ignores empty snapshots.

/// Echo-guard snapshot of the last synchronized RDP clipboard state (`10e2-044`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RdpClipboardGuardState {
    pub last_text: String,
    pub last_png_fingerprint: Option<String>,
}

/// Selected clipboard payload to push to an RDP session (`10e2-046`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SelectedRdpClipboardData<'a> {
    pub text: Option<String>,
    pub png_bytes: Option<&'a [u8]>,
    pub png_fingerprint: Option<String>,
}

impl<'a> SelectedRdpClipboardData<'a> {
    pub fn empty() -> Self {
        Self {
            text: None,
            png_bytes: None,
            png_fingerprint: None,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_none() && self.png_bytes.is_none()
    }
}

/// FNV-1a 32-bit hash + byte length (`"<len>:<hex>"`) for RDP PNG clipboard echo detection
/// (`domain/rdpClipboard.ts:17-24`, `10e2-044`).
pub fn fingerprint_rdp_clipboard_png(bytes: &[u8]) -> String {
    let mut hash: u32 = 0x811c_9dc5;
    for &byte in bytes {
        hash = (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
    }
    format!("{}:{:x}", bytes.len(), hash)
}

/// Build the next echo-guard state from the current local or remote clipboard snapshot
/// (`domain/rdpClipboard.ts:26-34`, `10e2-044`).
pub fn next_rdp_clipboard_guard_state(
    text: Option<&str>,
    png_bytes: Option<&[u8]>,
) -> RdpClipboardGuardState {
    RdpClipboardGuardState {
        last_text: text.unwrap_or_default().to_owned(),
        last_png_fingerprint: png_bytes
            .filter(|bytes| !bytes.is_empty())
            .map(fingerprint_rdp_clipboard_png),
    }
}

/// Decide whether local clipboard content may be pushed to an RDP session
/// (`domain/rdpClipboard.ts:36-50`, `10e2-045`):
/// - `view_only`: always blocks (even when `force == true`).
/// - Automatic push (`!force`): blocked when `!clipboard_sync_enabled` or when
///   `staged_local_file_count > 0` (preserving staged local file offers).
/// - Explicit push (`force == true`): overrides `!clipboard_sync_enabled` and staged files.
pub fn should_push_local_clipboard_to_rdp(
    clipboard_sync_enabled: bool,
    view_only: bool,
    force: bool,
    staged_local_file_count: usize,
) -> bool {
    if view_only {
        return false;
    }
    if !force && (!clipboard_sync_enabled || staged_local_file_count > 0) {
        return false;
    }
    true
}

/// Select the clipboard formats to transmit for a local snapshot, suppressing unchanged
/// `(text, png_fingerprint)` echoes unless `force == true` (`domain/rdpClipboard.ts:52-74`, `10e2-046`).
pub fn select_rdp_clipboard_data<'a>(
    text: Option<&str>,
    png_bytes: Option<&'a [u8]>,
    guard: &RdpClipboardGuardState,
    force: bool,
) -> SelectedRdpClipboardData<'a> {
    let current = next_rdp_clipboard_guard_state(text, png_bytes);
    if !force
        && current.last_text == guard.last_text
        && current.last_png_fingerprint == guard.last_png_fingerprint
    {
        return SelectedRdpClipboardData::empty();
    }
    let out_text = (!current.last_text.is_empty()).then_some(current.last_text);
    let out_png = if current.last_png_fingerprint.is_some() {
        png_bytes
    } else {
        None
    };
    SelectedRdpClipboardData {
        text: out_text,
        png_bytes: out_png,
        png_fingerprint: current.last_png_fingerprint,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_rdp_clipboard_png_uses_length_and_fnv1a() {
        // Matches JS `fingerprintRdpClipboardPng(new Uint8Array([1, 2, 3, 4]))`.
        let fp = fingerprint_rdp_clipboard_png(&[1, 2, 3, 4]);
        assert_eq!(fp, "4:5734a87d");
        assert_ne!(
            fingerprint_rdp_clipboard_png(&[1, 2, 3, 4]),
            fingerprint_rdp_clipboard_png(&[1, 2, 3, 5])
        );
        assert_ne!(
            fingerprint_rdp_clipboard_png(&[0]),
            fingerprint_rdp_clipboard_png(&[0, 0])
        );
    }

    #[test]
    fn next_rdp_clipboard_guard_state_tracks_text_and_non_empty_png() {
        let png = [0x89u8, 0x50, 0x4e, 0x47];
        let state = next_rdp_clipboard_guard_state(Some("hello"), Some(&png));
        assert_eq!(state.last_text, "hello");
        assert_eq!(
            state.last_png_fingerprint,
            Some(fingerprint_rdp_clipboard_png(&png))
        );

        let empty_png = next_rdp_clipboard_guard_state(None, Some(&[]));
        assert_eq!(empty_png.last_text, "");
        assert_eq!(empty_png.last_png_fingerprint, None);
    }

    #[test]
    fn should_push_local_clipboard_gates_view_only_sync_toggle_and_staged_files() {
        // viewOnly blocks both automatic and forced pushes.
        assert!(!should_push_local_clipboard_to_rdp(true, true, false, 0));
        assert!(!should_push_local_clipboard_to_rdp(true, true, true, 0));

        // Automatic push blocked when sync is disabled or staged files exist.
        assert!(!should_push_local_clipboard_to_rdp(false, false, false, 0));
        assert!(!should_push_local_clipboard_to_rdp(true, false, false, 2));

        // Automatic push allowed when sync enabled, not viewOnly, and no staged files.
        assert!(should_push_local_clipboard_to_rdp(true, false, false, 0));

        // Explicit forced push overrides disabled sync and staged files (when not viewOnly).
        assert!(should_push_local_clipboard_to_rdp(false, false, true, 0));
        assert!(should_push_local_clipboard_to_rdp(true, false, true, 3));
        assert!(should_push_local_clipboard_to_rdp(false, false, true, 1));
    }

    #[test]
    fn select_rdp_clipboard_data_suppresses_echoes_and_handles_mixed_and_empty_snapshots() {
        let png_a = [0x89u8, 0x50, 0x4e, 0x47, 0x0d, 0x0a];
        let png_b = [0x89u8, 0x50, 0x4e, 0x47, 0x0d, 0x0b];
        let guard = next_rdp_clipboard_guard_state(Some("same"), Some(&png_a));

        // Unchanged text + PNG is suppressed when not forced.
        let suppressed = select_rdp_clipboard_data(Some("same"), Some(&png_a), &guard, false);
        assert!(suppressed.is_empty());

        // Forced push resends both formats even when unchanged.
        let forced = select_rdp_clipboard_data(Some("same"), Some(&png_a), &guard, true);
        assert_eq!(forced.text.as_deref(), Some("same"));
        assert_eq!(forced.png_bytes, Some(png_a.as_slice()));
        assert_eq!(forced.png_fingerprint, guard.last_png_fingerprint);

        // Changing only PNG while text stays identical emits both present formats.
        let png_changed = select_rdp_clipboard_data(Some("same"), Some(&png_b), &guard, false);
        assert_eq!(png_changed.text.as_deref(), Some("same"));
        assert_eq!(png_changed.png_bytes, Some(png_b.as_slice()));
        assert_eq!(
            png_changed.png_fingerprint,
            Some(fingerprint_rdp_clipboard_png(&png_b))
        );

        // Text-only replacing a previous mixed text+PNG snapshot is NOT suppressed.
        let text_only = select_rdp_clipboard_data(Some("same"), None, &guard, false);
        assert_eq!(text_only.text.as_deref(), Some("same"));
        assert_eq!(text_only.png_bytes, None);
        assert_eq!(text_only.png_fingerprint, None);

        // Empty snapshots are ignored even when forced.
        let empty_forced = select_rdp_clipboard_data(Some(""), Some(&[]), &guard, true);
        assert!(empty_forced.is_empty());
        let none_forced = select_rdp_clipboard_data(None, None, &guard, true);
        assert!(none_forced.is_empty());
    }
}
