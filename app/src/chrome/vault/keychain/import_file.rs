use super::*;
use std::{io::Read, path::PathBuf};

use std::sync::{Arc, atomic::{AtomicU64, Ordering}};

// Reserve the request when opening the picker, before its asynchronous reply.
// Observe edits without keeping another copy of the private key.
pub(super) struct PendingImport {
    rev: u64,
    sequence: Arc<AtomicU64>,
    ticket: u64,
    _watch: Option<Subscription>,
}

impl PendingImport {
    pub(super) fn begin(rev: u64, sequence: &Arc<AtomicU64>, w: &Window, cx: &mut App) -> Self {
        let ticket = sequence.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        let edits = sequence.clone();
        let watch = crate::chrome::vault::known_hosts::watch_textarea_edits(
            w.window_handle().window_id(),
            &format!("{KEYCHAIN_FORM_PREFIX}{rev}.imp.pem"),
            cx,
            move || {
                let _ = edits.compare_exchange(ticket, ticket.wrapping_add(1), Ordering::Relaxed, Ordering::Relaxed);
            },
        );
        Self { rev, sequence: sequence.clone(), ticket, _watch: watch }
    }

    fn current(&self) -> bool {
        self.ticket == self.sequence.load(Ordering::Relaxed)
    }
}

const LIMIT: u64 = 1024 * 1024;

fn key_text(path: &std::path::Path) -> Option<String> {
    let metadata = path.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > LIMIT {
        return None;
    }
    let mut bytes = zeroize::Zeroizing::new(Vec::new());
    std::fs::File::open(path)
        .ok()?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > LIMIT as usize {
        return None;
    }
    // FileReader.readAsText detects the BOM before applying its UTF-8 default.
    // Decode strictly so malformed input never becomes replacement characters
    // inside a key. Keep the source byte limit independent of the encoding.
    let text = match bytes.as_slice() {
        [0xff, 0xfe, body @ ..] => utf16_text(body, u16::from_le_bytes)?,
        [0xfe, 0xff, body @ ..] => utf16_text(body, u16::from_be_bytes)?,
        data => std::str::from_utf8(data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data))
            .ok()?.to_owned(),
    };
    (!text.trim().is_empty() && !text.contains('\0')).then_some(text)
}

fn utf16_text(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> Option<String> {
    let pairs = bytes.chunks_exact(2);
    if !pairs.remainder().is_empty() {
        return None;
    }
    char::decode_utf16(pairs.map(|pair| unit([pair[0], pair[1]])))
        .collect::<Result<String, _>>()
        .ok()
}

/// File picker and drops copy the key. Never store the local source path
/// in the portable vault or overwrite a manually entered advanced field.
/// A delayed read must never populate a different form.
pub(super) fn read_into_import<V: 'static>(
    path: PathBuf,
    pending: PendingImport,
    view: WeakEntity<V>,
    action: impl Fn(&mut V, KeychainAction, &mut Window, &mut Context<V>) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    if !pending.current() { return; }
    let rev = pending.rev;
    let wh = window.window_handle();
    let read = cx.background_executor().spawn(async move {
        let text = key_text(&path);
        (path, text)
    });
    cx.spawn(async move |cx| {
        let (path, text) = read.await;
        if !pending.current() { return; }
        let _ = cx.update_window(wh, |_, w, cx| {
            let owner = w.window_handle().window_id();
            let prefix = format!("{KEYCHAIN_FORM_PREFIX}{rev}.imp.");
            let name = format!("{prefix}label");
            if !UiInputRegistry::contains(owner, &name, cx) {
                return;
            }
            let Some(view) = view.upgrade() else { return };
            let Some(private_key) = text else {
                crate::chrome::overlays::toast_error(
                    "Choose a nonempty UTF-8 or BOM-marked UTF-16 key file of at most 1 MiB.",
                    None,
                );
                return;
            };
            let mut label = UiInputRegistry::value(owner, &name, cx);
            if label.is_empty() {
                label = path
                    .file_name()
                    .map(|f| strip_key_filename_extension(&f.to_string_lossy()))
                    .unwrap_or_default();
                UiInputRegistry::set_value(&name, &label, w, cx);
            }
            remove_vault_editor_prefix(owner, &format!("{prefix}pem"), cx);
            view.update(cx, |v, cx| {
                action(
                    v,
                    KeychainAction::PopulateImportFromFile {
                        label,
                        private_key,
                        rev,
                    },
                    w,
                    cx,
                )
            });
        });
    })
    .detach();
}

#[cfg(test)]
mod keychain_tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn key_file_reader_decodes_both_utf16_byte_orders_only_with_a_bom() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("工程.PPK");
        let value = "synthetic 🔒 文本\r\n";
        let units = || std::iter::once(0xfeffu16).chain(value.encode_utf16());
        for bytes in [
            units().flat_map(u16::to_le_bytes).collect::<Vec<_>>(),
            units().flat_map(u16::to_be_bytes).collect::<Vec<_>>(),
        ] {
            std::fs::write(&path, &bytes).unwrap();
            assert_eq!(key_text(&path).as_deref(), Some(value));
            std::fs::write(&path, &bytes[2..]).unwrap();
            assert!(key_text(&path).is_none());
        }
        for bad in [
            vec![0xff, 0xfe],                       // no value
            vec![0xff, 0xfe, 65, 0, 66],            // truncated unit
            vec![0xfe, 0xff, 0, 65, 0xd8, 0],       // unpaired surrogate
            vec![0xff, 0xfe, 65, 0, 0, 0],          // embedded NUL
        ] {
            std::fs::write(&path, bad).unwrap();
            assert!(key_text(&path).is_none());
        }
    }

    #[::core::prelude::v1::test]
    fn bounded_file_reader_rejects_non_files_binary_and_oversize() {
        let temp = tempfile::tempdir().unwrap();
        assert!(key_text(temp.path()).is_none());
        let path = temp.path().join("example.pem");
        for bytes in [
            vec![],
            vec![0, 1],
            vec![255],
            vec![b'x'; LIMIT as usize + 1],
        ] {
            std::fs::write(&path, bytes).unwrap();
            assert!(key_text(&path).is_none());
        }
        std::fs::write(&path, "\u{feff}offline fixture").unwrap();
        assert_eq!(key_text(&path).as_deref(), Some("offline fixture"));
    }
}
