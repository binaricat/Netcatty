use std::{
    collections::BTreeMap,
    ffi::c_void,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex,
    },
};
use windows_sys::Win32::{
    Foundation::HANDLE,
    NetworkManagement::IpHelper::{
        CancelMibChangeNotify2, GetNetworkConnectivityHint, NotifyNetworkConnectivityHintChange,
    },
    Networking::WinSock::{
        NetworkConnectivityLevelHintInternetAccess, NetworkConnectivityLevelHintLocalAccess,
        NetworkConnectivityLevelHintNone, NL_NETWORK_CONNECTIVITY_HINT,
    },
};

#[derive(Default)]
struct Edge {
    offline: bool,
    pending: bool,
}

impl Edge {
    fn observe(&mut self, level: i32) {
        // A LAN can reach a private provider. An ambiguous hint breaks continuity.
        let path = level == NetworkConnectivityLevelHintLocalAccess
            || level == NetworkConnectivityLevelHintInternetAccess;
        self.pending |= self.offline && path;
        self.offline = level == NetworkConnectivityLevelHintNone;
    }
}

// Windows receives an opaque cookie, never a pointer to a Shell or a dropped watch.
static WATCHES: Mutex<BTreeMap<usize, Option<Edge>>> = Mutex::new(BTreeMap::new());

unsafe extern "system" fn changed(context: *const c_void, hint: NL_NETWORK_CONNECTIVITY_HINT) {
    if let Ok(mut watches) = WATCHES.lock() {
        if let Some(edge) = watches.get_mut(&(context as usize)) {
            edge.get_or_insert_default().observe(hint.ConnectivityLevel);
        }
    }
}

pub(super) struct OnlineWatch {
    id: usize,
    handle: HANDLE,
}

pub(super) fn watch() -> Option<OnlineWatch> {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    WATCHES.lock().ok()?.insert(id, None);
    let mut handle = std::ptr::null_mut();
    // SAFETY: the callback only looks up the cookie. Windows fills the handle on success.
    if unsafe { NotifyNetworkConnectivityHintChange(Some(changed), id as _, false, &mut handle) }
        != 0
    {
        WATCHES.lock().ok()?.remove(&id);
        return None;
    }
    let watch = OnlineWatch { id, handle };
    let mut hint = NL_NETWORK_CONNECTIVITY_HINT::default();
    // SAFETY: the output is writable. A concurrent notification takes priority over
    // this initial sample. Never hold the callback lock across an IP Helper call.
    if unsafe { GetNetworkConnectivityHint(&mut hint) } == 0 {
        WATCHES.lock().ok()?.get_mut(&id)?.get_or_insert_with(|| {
            let mut edge = Edge::default();
            edge.observe(hint.ConnectivityLevel);
            edge
        });
    }
    Some(watch)
}

impl OnlineWatch {
    pub(super) fn take_online(&mut self) -> bool {
        WATCHES
            .lock()
            .ok()
            .and_then(|mut watches| {
                let edge = watches.get_mut(&self.id)?.as_mut()?;
                Some(std::mem::take(&mut edge.pending))
            })
            .unwrap_or(false)
    }
}

impl Drop for OnlineWatch {
    fn drop(&mut self) {
        WATCHES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.id);
        // SAFETY: cancel once, outside the callback and without its lock. Even a late
        // callback after cancellation failure can no longer reach this registration.
        if unsafe { CancelMibChangeNotify2(self.handle) } != 0 {
            eprintln!("Could not unsubscribe from Windows connectivity changes");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Networking::WinSock::{
        NetworkConnectivityLevelHintConstrainedInternetAccess as LIMITED,
        NetworkConnectivityLevelHintInternetAccess as INTERNET,
        NetworkConnectivityLevelHintLocalAccess as LAN, NetworkConnectivityLevelHintNone as DOWN,
        NetworkConnectivityLevelHintUnknown as UNKNOWN,
    };

    #[test]
    fn only_a_known_recovery_sets_the_online_hint() {
        let mut edge = Edge::default();
        for level in [
            LAN, INTERNET, DOWN, UNKNOWN, LAN, DOWN, LIMITED, INTERNET, DOWN, DOWN,
        ] {
            edge.observe(level);
            assert!(!edge.pending);
        }
        edge.observe(LAN);
        assert!(std::mem::take(&mut edge.pending));
        edge.observe(LAN);
        assert!(!edge.pending);
        edge.observe(DOWN);
        edge.observe(INTERNET);
        assert!(edge.pending);
    }
}
