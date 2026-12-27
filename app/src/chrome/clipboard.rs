//! Clipboard writes that need success or failure feedback. Keep the owner alive
//! after the write for selection-based platforms, as for table exports.
use gpui_kit::{App, Global};

struct Clipboard(arboard::Clipboard);
impl Global for Clipboard {}

pub(super) fn system(cx: &mut App) -> Result<&mut arboard::Clipboard, arboard::Error> {
    if !cx.has_global::<Clipboard>() {
        cx.set_global(Clipboard(arboard::Clipboard::new()?));
    }
    Ok(&mut cx.global_mut::<Clipboard>().0)
}

#[cfg(test)]
pub(crate) struct RejectWrites(pub bool);
#[cfg(test)]
impl Global for RejectWrites {}

// Never read the clipboard back to verify a write. The value can be a token.
pub(crate) fn write_text(cx: &mut App, text: String) -> bool {
    #[cfg(test)]
    {
        if cx.try_global::<RejectWrites>().is_some_and(|mock| mock.0) {
            return false;
        }
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text));
        true
    }
    #[cfg(not(test))]
    system(cx).and_then(|clipboard| clipboard.set_text(text)).is_ok()
}
