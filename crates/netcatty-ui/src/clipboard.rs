//! Read desktop clipboard representations for file-aware and terminal paste.
use gpui_kit::{App, ClipboardItem};

pub fn read_with_files(cx: &App) -> Option<ClipboardItem> {
    read_with_formats(cx, true)
}

pub fn read_with_text_and_image(cx: &App) -> Option<ClipboardItem> {
    read_with_formats(cx, false)
}

fn read_with_formats(cx: &App, read_files: bool) -> Option<ClipboardItem> {
    #[cfg(not(target_os = "linux"))]
    let _ = read_files;
    let item = cx.read_from_clipboard();
    #[cfg(target_os = "linux")]
    {
        use gpui_kit::{ClipboardEntry, ExternalPaths};
        // Internal copies retain GPUI's typed entries. Arboard prefers a Wayland
        // display when one is present, so only use the fallback on a pure X11 desktop.
        let entries = item
            .as_ref()
            .map(ClipboardItem::entries)
            .unwrap_or_default();
        if cx.compositor_name() != "X11"
            || std::env::var_os("WAYLAND_DISPLAY").is_some()
            || entries
                .iter()
                .any(|entry| matches!(entry, ClipboardEntry::ExternalPaths(_)))
        {
            return item;
        }
        // GPUI's X11 reader chooses an image before ordinary text. Keep both if the
        // clipboard offers both so each consumer can apply its own paste precedence.
        let may_have_text = entries
            .iter()
            .any(|entry| matches!(entry, ClipboardEntry::Image(_)))
            && !entries
                .iter()
                .any(|entry| matches!(entry, ClipboardEntry::String(_)));
        if !read_files && !may_have_text {
            return item;
        }
        let Ok(mut clipboard) = arboard::Clipboard::new() else {
            return item;
        };
        if read_files {
            if let Ok(mut files) = clipboard.get().file_list() {
                let mut seen = std::collections::HashSet::new();
                files.retain(|path| {
                    seen.insert(path.clone())
                        && path.is_absolute()
                        && path
                            .metadata()
                            .is_ok_and(|entry| entry.is_file() || entry.is_dir())
                });
                if !files.is_empty() {
                    // Chromium sends file-manager references as File objects. A PNG preview
                    // of the same selection must not become an additional chat attachment.
                    return Some(ClipboardEntry::ExternalPaths(ExternalPaths(files.into())).into());
                }
            }
        }
        if may_have_text {
            if let Ok(text) = clipboard.get_text() {
                let mut item = item?;
                item.entries.push(text.into());
                return Some(item);
            }
        }
    }
    item
}
