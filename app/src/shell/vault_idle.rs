//! Keep the displayed frame. Let macOS reclaim spare drawables after Vault settles.
use super::*;
use std::{
    cell::Cell,
    rc::{Rc, Weak},
    time::{Duration, Instant},
};

const QUIET: Duration = Duration::from_secs(3);

#[derive(Default)]
pub(super) struct VaultIdle(Weak<Cell<Option<Instant>>>);

impl VaultIdle {
    pub(super) fn observe(&mut self, vault: bool, window: &Window, cx: &Context<NetcattyShell>) {
        // An entire burst of renders shares one sleeper. Leaving Vault cancels the
        // pending release. No periodic wakeups or redraws while the app is idle.
        let deadline = vault.then(|| Instant::now() + QUIET);
        if let Some(pending) = self.0.upgrade() {
            pending.set(deadline);
            return;
        }
        if !vault {
            return;
        }
        let pending = Rc::new(Cell::new(deadline));
        self.0 = Rc::downgrade(&pending);
        cx.spawn_in(window, async move |owner, cx| {
            while let Some(end) = pending.get() {
                let delay = end.saturating_duration_since(Instant::now());
                if delay.is_zero() {
                    let _ = owner.update_in(cx, |shell, window, _| {
                        if shell.active_tab_id != VAULT_TAB_ID {
                            return;
                        }
                        if let Some(vault) = &mut shell.vault_runtime {
                            vault.share_saved_snapshot();
                        }
                        release_spares(window);
                    });
                    break;
                }
                cx.background_executor().timer(delay).await;
            }
        })
        .detach();
    }
}

fn release_spares(window: &Window) {
    use objc2::{
        class, msg_send,
        rc::Retained,
        runtime::{AnyObject, Bool},
    };
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return;
    };
    // SAFETY: GPUI lends us its NSView on the main thread. Only touch that
    // view's backing layer, never child views, video layers or other windows.
    let view: &objc2_app_kit::NSView = unsafe { handle.ns_view.cast().as_ref() };
    if view.inLiveResize() {
        return;
    }
    let layer: Option<Retained<AnyObject>> = unsafe { msg_send![view, layer] };
    let Some(layer) = layer else { return };
    // CAMetalLayer has no explicit pool purge. Changing the texture usage
    // invalidates compatible spare drawables on macOS. Restore the exact
    // original usage synchronously before GPUI can request another frame.
    // Reclamation is advisory; correctness never depends on it.
    unsafe {
        let metal: Bool = msg_send![&*layer, isKindOfClass: class!(CAMetalLayer)];
        if !metal.as_bool() {
            return;
        }
        let usage: Bool = msg_send![&*layer, framebufferOnly];
        let _: () = msg_send![&*layer, setFramebufferOnly: Bool::new(!usage.as_bool())];
        let _: () = msg_send![&*layer, setFramebufferOnly: usage];
    }
}
