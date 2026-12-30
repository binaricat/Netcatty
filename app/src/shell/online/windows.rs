use std::{
    collections::BTreeMap,
    ffi::{CStr, c_void},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};
use windows_sys::Win32::{
    Foundation::{FARPROC, HANDLE, WIN32_ERROR},
    NetworkManagement::IpHelper::{
        CancelMibChangeNotify2, PNETWORK_CONNECTIVITY_HINT_CHANGE_CALLBACK,
    },
    Networking::WinSock::{
        NL_NETWORK_CONNECTIVITY_HINT, NetworkConnectivityLevelHintInternetAccess,
        NetworkConnectivityLevelHintLocalAccess, NetworkConnectivityLevelHintNone,
    },
    System::LibraryLoader::{GetModuleHandleW, GetProcAddress},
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
    // CancelMibChangeNotify2 (Vista+) is a static import, so IP Helper remains
    // loaded for the process lifetime. Borrow its handle without searching for a DLL.
    // SAFETY: the module name is NUL-terminated. Do not free this borrowed handle.
    let module = unsafe { GetModuleHandleW(windows_sys::w!("iphlpapi.dll")) };
    if module.is_null() {
        return None;
    }
    // SAFETY: resolve names only from the process-lifetime IP Helper module.
    unsafe { watch_with(|name| GetProcAddress(module, name.as_ptr().cast())) }
}

// These two exports require Windows 10 2004. Resolve both before registering
// anything. Earlier builds keep manual and scheduled sync without online hints.
// SAFETY: lookup must return the named IP Helper export or None.
unsafe fn watch_with(lookup: impl Fn(&CStr) -> FARPROC) -> Option<OnlineWatch> {
    type Notify = unsafe extern "system" fn(
        PNETWORK_CONNECTIVITY_HINT_CHANGE_CALLBACK,
        *const c_void,
        bool,
        *mut HANDLE,
    ) -> WIN32_ERROR;
    type Get = unsafe extern "system" fn(*mut NL_NETWORK_CONNECTIVITY_HINT) -> WIN32_ERROR;

    // SAFETY: signatures match windows-sys IpHelper, including the BOOLEAN argument.
    let notify: Notify =
        unsafe { std::mem::transmute(lookup(c"NotifyNetworkConnectivityHintChange")?) };
    let get: Get = unsafe { std::mem::transmute(lookup(c"GetNetworkConnectivityHint")?) };

    static NEXT: AtomicUsize = AtomicUsize::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    WATCHES.lock().ok()?.insert(id, None);
    let mut handle = std::ptr::null_mut();
    // SAFETY: the callback only looks up the cookie. Windows fills the handle on success.
    if unsafe { notify(Some(changed), id as _, false, &mut handle) } != 0 {
        WATCHES.lock().ok()?.remove(&id);
        return None;
    }
    let watch = OnlineWatch { id, handle };
    let mut hint = NL_NETWORK_CONNECTIVITY_HINT::default();
    // SAFETY: the output is writable. A concurrent notification takes priority over
    // this initial sample. Never hold the callback lock across an IP Helper call.
    if unsafe { get(&mut hint) } == 0 {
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
    fn missing_either_hint_export_disables_the_watch() {
        // SAFETY: use the real loaded module but hide one export at a time.
        let module = unsafe { GetModuleHandleW(windows_sys::w!("iphlpapi.dll")) };
        assert!(!module.is_null());
        for missing in [
            c"NotifyNetworkConnectivityHintChange",
            c"GetNetworkConnectivityHint",
        ] {
            let watch = unsafe {
                watch_with(|name| {
                    if name == missing {
                        None
                    } else {
                        GetProcAddress(module, name.as_ptr().cast())
                    }
                })
            };
            assert!(watch.is_none());
        }
    }

    #[test]
    #[ignore = "requires Windows 10 2004 or newer with IP Helper notifications"]
    fn live_watch_samples_and_unregisters() {
        for _ in 0..3 {
            let watch = watch().expect("register connectivity hints");
            let id = watch.id;
            assert!(WATCHES.lock().unwrap()[&id].is_some());
            drop(watch);
            assert!(!WATCHES.lock().unwrap().contains_key(&id));
        }
    }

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
