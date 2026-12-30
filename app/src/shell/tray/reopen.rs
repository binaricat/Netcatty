//! macOS keeps the application and the menu bar item alive after the last
//! document closes. Only an actual shell window can satisfy a reopen request.
use super::*;

type Main = (AnyWindowHandle, Entity<NetcattyShell>);

pub(super) fn live_main(cx: &App) -> Option<Main> {
    let live = cx.windows();
    let registry = cx.try_global::<MainWindowRegistry>()?;
    registry.entries.iter().find_map(|(handle, weak, _)| {
        if !live.contains(handle) {
            return None;
        }
        Some((*handle, weak.upgrade()?))
    })
}

pub(super) fn ensure_main(
    cx: &mut App,
    open: impl FnOnce(Entity<AppearanceStore>, &mut App) -> anyhow::Result<Main>,
) -> Option<AnyWindowHandle> {
    let appearance = cx.try_global::<Tray>()?.appearance.clone();
    cx.global_mut::<Tray>().pending_hide = None;
    if let Some((main, _)) = live_main(cx) {
        return Some(main);
    }

    // AppKit requests are serialized on the tray event loop. Bind before
    // processing another request, even when the first frame hasn't been drawn.
    match open(appearance, cx) {
        Ok((main, owner)) => {
            bind_primary(main, &owner, cx);
            Some(main)
        }
        Err(error) => {
            eprintln!("Failed to reopen Netcatty: {error}");
            rfd::MessageDialog::new()
                .set_title("Netcatty")
                .set_description(error.to_string())
                .set_level(rfd::MessageLevel::Error)
                .show();
            let panel = cx.global::<Tray>().panel;
            if !cx.windows().into_iter().any(|w| Some(w) != panel) {
                cx.quit();
            }
            None
        }
    }
}

#[cfg(not(test))]
pub(super) fn lock_hidden(cx: &mut App) {
    // All main windows in the session share the same lock.
    if let Some((_, owner)) = live_main(cx) {
        owner.update(cx, |shell, cx| shell.lock_on_background_hide(cx));
    }
}
