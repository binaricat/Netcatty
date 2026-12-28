use std::{
    collections::BTreeMap,
    ffi::c_void,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex, OnceLock,
    },
};
use windows_sys::{
    s, w,
    Win32::{
        Foundation::{FreeLibrary, FARPROC, HANDLE, HMODULE, WIN32_ERROR},
        NetworkManagement::IpHelper::{
            CancelMibChangeNotify2, PNETWORK_CONNECTIVITY_HINT_CHANGE_CALLBACK,
        },
        Networking::WinSock::{
            NetworkConnectivityLevelHintInternetAccess, NetworkConnectivityLevelHintLocalAccess,
            NetworkConnectivityLevelHintNone, NL_NETWORK_CONNECTIVITY_HINT,
        },
    },
};

type NotifyNetworkConnectivityHintChangeFn = unsafe extern "system" fn(
    callback: PNETWORK_CONNECTIVITY_HINT_CHANGE_CALLBACK,
    callercontext: *const c_void,
    initialnotification: bool,
    notificationhandle: *mut HANDLE,
) -> WIN32_ERROR;

type GetNetworkConnectivityHintFn =
    unsafe extern "system" fn(connectivityhint: *mut NL_NETWORK_CONNECTIVITY_HINT) -> WIN32_ERROR;

#[derive(Clone, Copy)]
struct ConnectivityHintApi {
    notify: NotifyNetworkConnectivityHintChangeFn,
    get_hint: GetNetworkConnectivityHintFn,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(lp_module_name: *const u16) -> HMODULE;
    fn LoadLibraryW(lp_lib_file_name: *const u16) -> HMODULE;
    fn GetProcAddress(h_module: HMODULE, lp_proc_name: *const u8) -> FARPROC;
}

// NotifyNetworkConnectivityHintChange and GetNetworkConnectivityHint require Windows 10 2004
// (build 19041). Resolve them at runtime so earlier Windows 10 builds still start.
fn resolve_connectivity_hint_api() -> Option<ConnectivityHintApi> {
    // SAFETY: NUL-terminated UTF-16 module name; GetModuleHandleW does not change refcounts.
    let mut module = unsafe { GetModuleHandleW(w!("iphlpapi.dll")) };
    let mut loaded = false;
    if module.is_null() {
        // SAFETY: NUL-terminated UTF-16 DLL name. If both exports exist, this handle is kept
        // loaded for the process lifetime so the cached function pointers stay valid.
        module = unsafe { LoadLibraryW(w!("iphlpapi.dll")) };
        if module.is_null() {
            return None;
        }
        loaded = true;
    }

    // SAFETY: `module` is a valid loaded HMODULE and both symbol names are NUL-terminated ASCII.
    let notify = unsafe { GetProcAddress(module, s!("NotifyNetworkConnectivityHintChange")) };
    let get_hint = unsafe { GetProcAddress(module, s!("GetNetworkConnectivityHint")) };
    let api = match (notify, get_hint) {
        (Some(notify), Some(get_hint)) => Some(ConnectivityHintApi {
            // SAFETY: Both exports from iphlpapi.dll match the Win32 ABI signatures above.
            notify: unsafe {
                std::mem::transmute::<
                    unsafe extern "system" fn() -> isize,
                    NotifyNetworkConnectivityHintChangeFn,
                >(notify)
            },
            // SAFETY: Both exports from iphlpapi.dll match the Win32 ABI signatures above.
            get_hint: unsafe {
                std::mem::transmute::<
                    unsafe extern "system" fn() -> isize,
                    GetNetworkConnectivityHintFn,
                >(get_hint)
            },
        }),
        _ => None,
    };
    if api.is_none() && loaded {
        // SAFETY: `module` came from LoadLibraryW above and no pointers from it are retained.
        unsafe {
            FreeLibrary(module);
        }
    }
    api
}

fn connectivity_hint_api() -> Option<ConnectivityHintApi> {
    static API: OnceLock<Option<ConnectivityHintApi>> = OnceLock::new();
    *API.get_or_init(resolve_connectivity_hint_api)
}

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
    let api = connectivity_hint_api()?;
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    WATCHES.lock().ok()?.insert(id, None);
    let mut handle = std::ptr::null_mut();
    // SAFETY: the callback only looks up the cookie. Windows fills the handle on success.
    if unsafe { (api.notify)(Some(changed), id as _, false, &mut handle) } != 0 {
        WATCHES.lock().ok()?.remove(&id);
        return None;
    }
    let watch = OnlineWatch { id, handle };
    let mut hint = NL_NETWORK_CONNECTIVITY_HINT::default();
    // SAFETY: the output is writable. A concurrent notification takes priority over
    // this initial sample. Never hold the callback lock across an IP Helper call.
    if unsafe { (api.get_hint)(&mut hint) } == 0 {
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
