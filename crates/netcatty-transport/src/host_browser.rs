//! Native Embedded Host Browser (`WKWebView` on macOS) + SSH `-D` SOCKS5 Tunnel helper.
//!
//! On macOS, attaches a real `WKWebView` directly onto the active GPUI `NSWindow.contentView`
//! with macOS 14+ `WKWebsiteDataStore.proxyConfigurations` (`nw_proxy_config_create_socksv5`)
//! routing internal remote-host web apps through the host's live `russh` SOCKS5 tunnel.

#[cfg(target_os = "macos")]
use std::ffi::CString;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::port_forward::SshPortForwardService;
use crate::ssh::{connect_via_socks5_proxy, HostKeyStore, InMemoryHostKeyStore};
use crate::traits::PortForwardService;
use crate::types::{
    PortForwardKind, PortForwardRule, ProxyConfig, ProxyKind, SshConnectConfig, TransportError,
};

/// Decode only the private names generated for this browser's SSH connection.
pub(crate) fn remote_loopback_destination(host: &str) -> Option<&str> {
    let name = host.strip_suffix(".netcatty-ssh.invalid")?;
    if name == "ipv6-loopback" {
        return Some("::1");
    }
    if name == "localhost"
        || name.ends_with(".localhost")
        || name
            .parse::<std::net::Ipv4Addr>()
            .is_ok_and(|ip| ip.is_loopback())
    {
        return Some(name);
    }
    None
}

/// Logical window-relative frame for positioning the native embedded browser view.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct HostBrowserFrame {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Live navigation & loading snapshot reported by the embedded `WKWebView`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostBrowserWebState {
    pub url: String,
    pub title: String,
    pub is_loading: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub estimated_progress: f64,
    pub last_error: Option<String>,
    /// One-shot event for this page. None means no update, never a deletion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favicon_data_url: Option<String>,
}

/// Original host browser address-bar rules, including host:port without a scheme.
pub fn normalize_browser_url(raw: &str) -> Result<String, &'static str> {
    use regex::Regex;
    use std::sync::LazyLock;
    static LOCAL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)^(localhost|127\.[0-9]+\.[0-9]+\.[0-9]+|\[[0-9a-f:]+\])(?::[0-9]+)?(?:/|$)",
        )
        .unwrap()
    });
    static SCHEME: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^[a-z][a-z0-9+.\-]*:").unwrap());
    static HOST_PORT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[^/:]+:[0-9]+(?:[/?#]|$)").unwrap());
    let text = raw.trim();
    if text.is_empty() || text.encode_utf16().count() > 2048 {
        return Err("Enter a valid web address");
    }
    let candidate = if SCHEME.is_match(text) && !HOST_PORT.is_match(text) {
        text.to_owned()
    } else {
        format!(
            "{}://{text}",
            if LOCAL.is_match(text) {
                "http"
            } else {
                "https"
            }
        )
    };
    let url = url::Url::parse(&candidate).map_err(|_| "Enter a valid web address")?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("Only HTTP and HTTPS pages can open here");
    }
    if !url.has_host() || !url.username().is_empty() || url.password().is_some() {
        return Err("Enter a valid web address without credentials");
    }
    Ok(url.into())
}

// ---------------------------------------------------------------------------
// macOS Native WKWebView FFI
// ---------------------------------------------------------------------------

#[cfg(target_os = "macos")]
mod ffi {
    use std::ffi::{c_char, c_void, CStr};

    #[repr(C)]
    pub struct NetcattyWebViewStateC {
        pub url: *mut c_char,
        pub title: *mut c_char,
        pub last_error: *mut c_char,
        pub is_loading: bool,
        pub can_go_back: bool,
        pub can_go_forward: bool,
        pub estimated_progress: f64,
        pub favicon_data_url: *mut c_char,
    }

    extern "C" {
        pub fn netcatty_browser_session_create() -> *mut c_void;
        pub fn netcatty_browser_session_destroy(session: *mut c_void);
        pub fn netcatty_webview_create_in_session(
            session: *mut c_void,
            host: *const c_char,
            port: u16,
        ) -> *mut c_void;
        pub fn netcatty_webview_take_requested_tab(handle: *mut c_void) -> *mut c_char;
        pub fn netcatty_webview_take_shortcut(handle: *mut c_void) -> *mut c_char;
        pub fn netcatty_webview_focus_page(handle: *mut c_void) -> bool;
        pub fn netcatty_webview_focus_host(handle: *mut c_void);
        pub fn netcatty_webview_configure_downloads(
            handle: *mut c_void,
            profile: *const c_char,
            host: *const c_char,
            directory: *const c_char,
            staging: *const c_char,
        );
        pub fn netcatty_browser_download_rows(
            profile: *const c_char,
            host: *const c_char,
        ) -> *mut c_char;
        pub fn netcatty_browser_download_command(
            profile: *const c_char,
            host: *const c_char,
            command: *const c_char,
            item: *const c_char,
        );
        pub fn netcatty_webview_free_string(value: *mut c_char);
        pub fn netcatty_webview_set_proxy(
            handle: *mut c_void,
            proxy_host: *const c_char,
            proxy_port: u16,
        );
        pub fn netcatty_webview_bind_host_view(handle: *mut c_void, view: *mut c_void);
        pub fn netcatty_webview_set_frame(
            handle: *mut c_void,
            x: f64,
            y: f64,
            width: f64,
            height: f64,
        );
        pub fn netcatty_webview_snapshot_and_hide(handle: *mut c_void) -> bool;
        pub fn netcatty_webview_clear_snapshot(handle: *mut c_void);
        pub fn netcatty_webview_take_snapshot_png(handle: *mut c_void, len: *mut usize) -> *mut u8;
        pub fn netcatty_webview_set_hidden(handle: *mut c_void, hidden: bool);
        pub fn netcatty_webview_certificate(
            handle: *mut c_void, url: *const c_char, data: *const u8, length: usize,
        ) -> bool;
        pub fn netcatty_webview_load_url(handle: *mut c_void, url_cstr: *const c_char);
        pub fn netcatty_webview_go_back(handle: *mut c_void);
        pub fn netcatty_webview_go_forward(handle: *mut c_void);
        pub fn netcatty_webview_reload(handle: *mut c_void);
        pub fn netcatty_webview_stop_loading(handle: *mut c_void);
        pub fn netcatty_webview_set_zoom(handle: *mut c_void, factor: f64);
        pub fn netcatty_webview_evaluate_js(handle: *mut c_void, script_cstr: *const c_char);
        pub fn netcatty_webview_supports_proxy() -> bool;
        pub fn netcatty_webview_get_state(
            handle: *mut c_void,
            out_state: *mut NetcattyWebViewStateC,
        );
        pub fn netcatty_webview_set_custom_icon_origins(handle: *mut c_void, origins: *const c_char);
        pub fn netcatty_webview_take_download_started(handle: *mut c_void) -> bool;
        pub fn netcatty_webview_refresh_favicon(handle: *mut c_void);
        pub fn netcatty_webview_free_state(state: *mut NetcattyWebViewStateC);
        pub fn netcatty_webview_destroy(handle: *mut c_void);
    }

    pub unsafe fn cstr_to_string(ptr: *const c_char) -> String {
        if ptr.is_null() {
            return String::new();
        }
        unsafe { CStr::from_ptr(ptr).to_string_lossy().into_owned() }
    }
}

/// Safe handle owning a native embedded `WKWebView` attached to the active macOS GPUI window.
/// Automatically destroys and removes the subview from its superview on `Drop`.
pub struct NativeHostBrowser {
    #[cfg(target_os = "macos")]
    handle: Mutex<usize>, // raw `*mut c_void` stored as usize for Send+Sync
    #[cfg(not(target_os = "macos"))]
    fallback_state: Mutex<HostBrowserWebState>,
    proxy_addr: Mutex<Option<(String, u16)>>,
    zoom_factor: Mutex<f64>,
}

/// Ephemeral cookies and site storage shared by tabs in one terminal browser.
#[derive(Default)]
pub struct BrowserSiteSession {
    #[cfg(target_os = "macos")]
    handle: std::sync::OnceLock<usize>,
}
#[cfg(target_os = "macos")]
impl Drop for BrowserSiteSession {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.get() {
            unsafe {
                ffi::netcatty_browser_session_destroy(*handle as *mut _);
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserDownload {
    pub id: String,
    pub filename: String,
    pub save_path: std::path::PathBuf,
    pub status: String,
    pub received: u64,
    pub total: u64,
    pub missing: bool,
}

#[cfg(target_os = "macos")]
fn download_path(path: &std::path::Path) -> Option<CString> {
    use std::os::unix::ffi::OsStrExt;
    CString::new(path.as_os_str().as_bytes()).ok()
}

pub fn browser_download_rows(profile: &std::path::Path, host: &str) -> Vec<BrowserDownload> {
    #[cfg(target_os = "macos")]
    if let (Some(profile), Ok(host)) = (download_path(profile), CString::new(host)) {
        unsafe {
            let rows = ffi::netcatty_browser_download_rows(profile.as_ptr(), host.as_ptr());
            if !rows.is_null() {
                let json = ffi::cstr_to_string(rows);
                ffi::netcatty_webview_free_string(rows);
                return serde_json::from_str(&json).unwrap_or_default();
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (profile, host);
    Vec::new()
}

pub fn browser_download_command(profile: &std::path::Path, host: &str, command: &str, id: &str) {
    #[cfg(target_os = "macos")]
    if let (Some(profile), Ok(host), Ok(command), Ok(id)) = (
        download_path(profile),
        CString::new(host),
        CString::new(command),
        CString::new(id),
    ) {
        unsafe {
            ffi::netcatty_browser_download_command(
                profile.as_ptr(),
                host.as_ptr(),
                command.as_ptr(),
                id.as_ptr(),
            )
        };
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (profile, host, command, id);
}

impl NativeHostBrowser {
    pub fn supports_routed_pages() -> bool {
        #[cfg(target_os = "macos")]
        unsafe {
            ffi::netcatty_webview_supports_proxy()
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }

    /// Create a native embedded host browser, optionally routed through a local SOCKS5 proxy
    /// (e.g. `Some(("127.0.0.1", socks_port))` from `HostBrowserTunnel`).
    pub fn new(socks5_proxy: Option<(&str, u16)>) -> Self {
        Self::new_in_session(socks5_proxy, &BrowserSiteSession::default())
    }

    pub fn new_in_session(socks5_proxy: Option<(&str, u16)>, session: &BrowserSiteSession) -> Self {
        #[cfg(not(target_os = "macos"))]
        let _ = session;
        let proxy_owned = socks5_proxy.map(|(h, p)| (h.to_string(), p));

        #[cfg(target_os = "macos")]
        let handle = {
            let (host_cstr, port) = match &proxy_owned {
                Some((h, p)) => (CString::new(h.as_str()).ok(), *p),
                None => (None, 0),
            };
            let ptr = unsafe {
                let storage = *session
                    .handle
                    .get_or_init(|| ffi::netcatty_browser_session_create() as usize);
                ffi::netcatty_webview_create_in_session(
                    storage as *mut _,
                    host_cstr.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
                    port,
                )
            };
            Mutex::new(ptr as usize)
        };

        Self {
            #[cfg(target_os = "macos")]
            handle,
            #[cfg(not(target_os = "macos"))]
            fallback_state: Mutex::new(HostBrowserWebState::default()),
            proxy_addr: Mutex::new(proxy_owned),
            zoom_factor: Mutex::new(1.0),
        }
    }

    pub fn configure_downloads(
        &self,
        profile: &std::path::Path,
        host: &str,
        directory: &std::path::Path,
        staging: &std::path::Path,
    ) {
        #[cfg(target_os = "macos")]
        if let (Some(profile), Ok(host), Some(dir), Some(stage)) = (
            download_path(profile),
            CString::new(host),
            download_path(directory),
            download_path(staging),
        ) {
            unsafe {
                ffi::netcatty_webview_configure_downloads(
                    *self.handle.lock() as *mut _,
                    profile.as_ptr(),
                    host.as_ptr(),
                    dir.as_ptr(),
                    stage.as_ptr(),
                )
            };
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (profile, host, directory, staging);
    }

    /// Consume one start on the UI thread, even if the file already finished.
    /// Shared history, progress and other pages never trigger this event.
    pub fn take_download_started(&self) -> bool {
        #[cfg(target_os = "macos")]
        unsafe {
            ffi::netcatty_webview_take_download_started(*self.handle.lock() as *mut _)
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }

    pub fn take_requested_tab(&self) -> Option<String> {
        #[cfg(target_os = "macos")]
        unsafe {
            let value = ffi::netcatty_webview_take_requested_tab(*self.handle.lock() as *mut _);
            if value.is_null() {
                return None;
            }
            let url = ffi::cstr_to_string(value);
            ffi::netcatty_webview_free_string(value);
            normalize_browser_url(&url).ok()
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    }

    pub fn take_shortcut(&self) -> Option<String> {
        #[cfg(target_os = "macos")]
        unsafe {
            let value = ffi::netcatty_webview_take_shortcut(*self.handle.lock() as *mut _);
            if value.is_null() {
                return None;
            }
            let url = ffi::cstr_to_string(value);
            ffi::netcatty_webview_free_string(value);
            Some(url)
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    }

    /// Transfer keyboard input to a visible page for an explicit navigation
    /// or tab activation. Never call this as part of every layout pass.
    pub fn focus_page(&self) -> bool {
        #[cfg(target_os = "macos")]
        unsafe {
            ffi::netcatty_webview_focus_page(*self.handle.lock() as *mut _)
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }

    pub fn focus_host(&self) {
        #[cfg(target_os = "macos")]
        unsafe {
            ffi::netcatty_webview_focus_host(*self.handle.lock() as *mut _);
        }
    }

    /// Returns `true` when compiled with native macOS `WKWebView` support.
    pub const fn is_native_supported() -> bool {
        cfg!(target_os = "macos")
    }

    /// Update the SSH `-D` SOCKS5 proxy configuration (macOS 14+ `WKWebsiteDataStore.proxyConfigurations`).
    pub fn set_socks5_proxy(&self, socks5_proxy: Option<(&str, u16)>) {
        let proxy_owned = socks5_proxy.map(|(h, p)| (h.to_string(), p));
        *self.proxy_addr.lock() = proxy_owned.clone();

        #[cfg(target_os = "macos")]
        {
            let ptr = *self.handle.lock() as *mut std::ffi::c_void;
            if !ptr.is_null() {
                let (host_cstr, port) = match &proxy_owned {
                    Some((h, p)) => (CString::new(h.as_str()).ok(), *p),
                    None => (None, 0),
                };
                unsafe {
                    ffi::netcatty_webview_set_proxy(
                        ptr,
                        host_cstr.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
                        port,
                    );
                }
            }
        }
    }

    pub fn socks5_proxy(&self) -> Option<(String, u16)> {
        self.proxy_addr.lock().clone()
    }

    /// Position and size the native `WKWebView` using GPUI top-left logical window coordinates.
    #[cfg(target_os = "macos")]
    /// Bind this browser to the GPUI view that owns its panel.
    ///
    /// # Safety
    /// The pointer must be a live AppKit NSView from the owning window.
    pub unsafe fn bind_host_view(&self, view: std::ptr::NonNull<std::ffi::c_void>) {
        let ptr = *self.handle.lock() as *mut std::ffi::c_void;
        unsafe {
            ffi::netcatty_webview_bind_host_view(ptr, view.as_ptr());
        }
    }

    pub fn set_frame(&self, x: f64, y: f64, width: f64, height: f64) {
        #[cfg(target_os = "macos")]
        {
            let ptr = *self.handle.lock() as *mut std::ffi::c_void;
            if !ptr.is_null() {
                unsafe { ffi::netcatty_webview_set_frame(ptr, x, y, width, height) };
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (x, y, width, height);
        }
    }

    pub fn set_frame_rect(&self, frame: HostBrowserFrame) {
        self.set_frame(frame.x, frame.y, frame.width, frame.height);
    }

    /// Show or hide the native `WKWebView` cleanly when the side panel or tab switches.
    pub fn set_hidden(&self, hidden: bool) {
        #[cfg(target_os = "macos")]
        {
            let ptr = *self.handle.lock() as *mut std::ffi::c_void;
            if !ptr.is_null() {
                unsafe { ffi::netcatty_webview_set_hidden(ptr, hidden) };
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = hidden;
        }
    }

    /// On the UI thread, enqueue a snapshot of the visible page, then hide
    /// the native view immediately, even if a snapshot could not be started.
    pub fn snapshot_and_hide(&self) -> bool {
        #[cfg(target_os = "macos")]
        unsafe {
            ffi::netcatty_webview_snapshot_and_hide(*self.handle.lock() as *mut _)
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }

    /// Invalidate both pending callbacks and unconsumed pixels on tab switches.
    pub fn clear_snapshot(&self) {
        #[cfg(target_os = "macos")]
        unsafe {
            ffi::netcatty_webview_clear_snapshot(*self.handle.lock() as *mut _);
        }
    }

    /// Poll on the UI thread for a single-use, in-memory PNG.
    pub fn take_snapshot_png(&self) -> Option<Vec<u8>> {
        #[cfg(target_os = "macos")]
        unsafe {
            let mut len = 0;
            let bytes = ffi::netcatty_webview_take_snapshot_png(
                *self.handle.lock() as *mut _,
                &mut len,
            );
            if bytes.is_null() {
                return None;
            }
            // The native bridge returns a malloc-owned copy, bounded to 40 MiB.
            let data = std::slice::from_raw_parts(bytes, len).to_vec();
            ffi::netcatty_webview_free_string(bytes.cast());
            Some(data)
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    }

    /// Query a failed device navigation with None, or retry it with a
    /// separately supplied certificate. Only the owning UI thread may retry.
    pub fn device_certificate(&self, url: &str, data: Option<&[u8]>) -> bool {
        #[cfg(target_os = "macos")]
        {
            let Ok(url) = CString::new(url) else { return false };
            let (bytes, len) = data.map_or((std::ptr::null(), 0), |buf| (buf.as_ptr(), buf.len()));
            unsafe {
                ffi::netcatty_webview_certificate(
                    *self.handle.lock() as *mut _, url.as_ptr(), bytes, len,
                )
            }
        }
        #[cfg(not(target_os = "macos"))]
        { let _ = (url, data); false }
    }

    pub fn load_url(&self, raw_url: &str) {
        let Ok(normalized) = normalize_browser_url(raw_url) else {
            return;
        };
        #[cfg(target_os = "macos")]
        {
            let ptr = *self.handle.lock() as *mut std::ffi::c_void;
            if !ptr.is_null() {
                if let Ok(cstr) = CString::new(normalized) {
                    unsafe { ffi::netcatty_webview_load_url(ptr, cstr.as_ptr()) };
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let mut st = self.fallback_state.lock();
            st.url = normalized;
            st.last_error = Some("Native embedded WKWebView is only available on macOS".into());
        }
    }

    pub fn go_back(&self) {
        #[cfg(target_os = "macos")]
        {
            let ptr = *self.handle.lock() as *mut std::ffi::c_void;
            if !ptr.is_null() {
                unsafe { ffi::netcatty_webview_go_back(ptr) };
            }
        }
    }

    pub fn go_forward(&self) {
        #[cfg(target_os = "macos")]
        {
            let ptr = *self.handle.lock() as *mut std::ffi::c_void;
            if !ptr.is_null() {
                unsafe { ffi::netcatty_webview_go_forward(ptr) };
            }
        }
    }

    pub fn reload(&self) {
        #[cfg(target_os = "macos")]
        {
            let ptr = *self.handle.lock() as *mut std::ffi::c_void;
            if !ptr.is_null() {
                unsafe { ffi::netcatty_webview_reload(ptr) };
            }
        }
    }

    pub fn stop_loading(&self) {
        #[cfg(target_os = "macos")]
        {
            let ptr = *self.handle.lock() as *mut std::ffi::c_void;
            if !ptr.is_null() {
                unsafe { ffi::netcatty_webview_stop_loading(ptr) };
            }
        }
    }

    pub fn set_zoom(&self, factor: f64) {
        let clamped = factor.clamp(0.25, 4.0);
        *self.zoom_factor.lock() = clamped;
        #[cfg(target_os = "macos")]
        {
            let ptr = *self.handle.lock() as *mut std::ffi::c_void;
            if !ptr.is_null() {
                unsafe { ffi::netcatty_webview_set_zoom(ptr, clamped) };
            }
        }
    }

    pub fn zoom(&self) -> f64 {
        *self.zoom_factor.lock()
    }

    pub fn evaluate_js(&self, script: &str) {
        #[cfg(target_os = "macos")]
        {
            let ptr = *self.handle.lock() as *mut std::ffi::c_void;
            if !ptr.is_null() {
                if let Ok(cstr) = CString::new(script) {
                    unsafe { ffi::netcatty_webview_evaluate_js(ptr, cstr.as_ptr()) };
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = script;
        }
    }

    /// Snapshot current URL, title, loading flag, back/forward state, progress, and last error.
    pub fn state(&self) -> HostBrowserWebState {
        #[cfg(target_os = "macos")]
        {
            let ptr = *self.handle.lock() as *mut std::ffi::c_void;
            if ptr.is_null() {
                return HostBrowserWebState::default();
            }
            let mut raw = ffi::NetcattyWebViewStateC {
                url: std::ptr::null_mut(),
                title: std::ptr::null_mut(),
                last_error: std::ptr::null_mut(),
                is_loading: false,
                can_go_back: false,
                can_go_forward: false,
                estimated_progress: 0.0,
                favicon_data_url: std::ptr::null_mut(),
            };
            unsafe {
                ffi::netcatty_webview_get_state(ptr, &mut raw);
                let url = ffi::cstr_to_string(raw.url);
                let title = ffi::cstr_to_string(raw.title);
                let err_str = ffi::cstr_to_string(raw.last_error);
                let favicon_data_url = (!raw.favicon_data_url.is_null())
                    .then(|| ffi::cstr_to_string(raw.favicon_data_url));
                ffi::netcatty_webview_free_state(&mut raw);
                HostBrowserWebState {
                    url,
                    title,
                    is_loading: raw.is_loading,
                    can_go_back: raw.can_go_back,
                    can_go_forward: raw.can_go_forward,
                    estimated_progress: raw.estimated_progress,
                    favicon_data_url,
                    last_error: if err_str.is_empty() {
                        None
                    } else {
                        Some(err_str)
                    },
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            self.fallback_state.lock().clone()
        }
    }

    /// Replace the per-host set of custom icon origins before navigation or reset.
    /// Removing a rule does not fetch anything until refresh or navigation.
    pub fn set_custom_icon_origins(&self, origins: &[String]) {
        #[cfg(target_os = "macos")]
        if let Ok(json) = serde_json::to_string(origins) {
            if let Ok(value) = CString::new(json) {
                unsafe {
                    ffi::netcatty_webview_set_custom_icon_origins(
                        *self.handle.lock() as *mut _,
                        value.as_ptr(),
                    );
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = origins;
    }

    /// Re-read the current document's icon after a custom override is reset.
    /// Never start an independent HTTP client outside the page's network route.
    pub fn refresh_favicon(&self) {
        #[cfg(target_os = "macos")]
        unsafe {
            ffi::netcatty_webview_refresh_favicon(*self.handle.lock() as *mut _);
        }
    }

    /// Explicitly tear down and remove the `WKWebView` from its superview.
    pub fn destroy(&self) {
        #[cfg(target_os = "macos")]
        {
            let mut guard = self.handle.lock();
            let ptr = *guard as *mut std::ffi::c_void;
            *guard = 0;
            if !ptr.is_null() {
                unsafe { ffi::netcatty_webview_destroy(ptr) };
            }
        }
    }
}

impl Drop for NativeHostBrowser {
    fn drop(&mut self) {
        self.destroy();
    }
}

// ---------------------------------------------------------------------------
// Live SSH -D SOCKS5 HostBrowserTunnel
// ---------------------------------------------------------------------------

/// Manages a live SSH Dynamic (`-D`) SOCKS5 tunnel dedicated to a Host Browser session.
pub struct HostBrowserTunnel {
    rule_id: String,
    socks_host: String,
    socks_port: u16,
    service: Arc<SshPortForwardService>,
}

impl HostBrowserTunnel {
    /// Start a live `-D` SOCKS5 tunnel to an SSH host on an ephemeral localhost port.
    pub async fn start(
        ssh_config: &SshConnectConfig,
        host_key_store: Arc<dyn HostKeyStore>,
    ) -> Result<Self, TransportError> {
        Self::start_connection(ssh_config, host_key_store, None).await
    }

    /// Route through the exact authenticated terminal connection selected by the user.
    pub async fn start_connection(
        ssh_config: &SshConnectConfig,
        host_key_store: Arc<dyn HostKeyStore>,
        connection: Option<Arc<crate::ssh::SshClientConnection>>,
    ) -> Result<Self, TransportError> {
        Self::open(ssh_config, host_key_store, connection, None).await
    }

    /// Dial an independent connection, forwarding trust and credential prompts
    /// to the browser owner. Never lease a terminal or register in its pool.
    pub async fn start_interactive(
        ssh_config: &SshConnectConfig,
        host_key_store: Arc<dyn HostKeyStore>,
        events: async_channel::Sender<crate::types::TransportEvent>,
    ) -> Result<Self, TransportError> {
        Self::open(ssh_config, host_key_store, None, Some(events)).await
    }

    async fn open(
        ssh_config: &SshConnectConfig,
        host_key_store: Arc<dyn HostKeyStore>,
        connection: Option<Arc<crate::ssh::SshClientConnection>>,
        events: Option<async_channel::Sender<crate::types::TransportEvent>>,
    ) -> Result<Self, TransportError> {
        let service = Arc::new(SshPortForwardService::for_host_browser(host_key_store));
        let rule_id = format!("host-browser-socks5-{}", uuid::Uuid::new_v4());
        let rule = PortForwardRule {
            id: rule_id.clone(),
            label: "Host Browser SOCKS5".into(),
            kind: PortForwardKind::Dynamic,
            bind_address: "127.0.0.1".into(),
            local_port: 0,
            remote_host: None,
            remote_port: None,
            // WebKit is bound to this specific ephemeral port. A retry
            // creates a new route and must install the new proxy first.
            auto_reconnect: false,
        };
        let state = if let Some(events) = events {
            service.start_interactive(&rule, ssh_config, None, events).await?
        } else if let Some(connection) = connection {
            let (events, _) = async_channel::unbounded();
            service
                .start_interactive(&rule, ssh_config, Some(connection), events)
                .await?
        } else {
            service.start(&rule, ssh_config).await?
        };
        let socks_port = state.bound_port.ok_or_else(|| {
            TransportError::Connect("SOCKS5 tunnel did not report a bound port".into())
        })?;
        Ok(Self {
            rule_id,
            socks_host: "127.0.0.1".into(),
            socks_port,
            service,
        })
    }

    pub async fn start_default_store(
        ssh_config: &SshConnectConfig,
    ) -> Result<Self, TransportError> {
        Self::start(ssh_config, Arc::new(InMemoryHostKeyStore::new())).await
    }

    /// The service is private to one browser. Its queued transitions include
    /// failures occurring between bind and the UI installing the new route.
    pub fn route_updates(&self) -> async_channel::Receiver<crate::types::PortForwardRuntimeState> {
        self.service.subscribe()
    }

    pub fn is_active(&self) -> bool {
        self.service.rule_state(&self.rule_id).is_some_and(|state| {
            state.status == crate::types::PortForwardStatus::Active
                && state.bound_port == Some(self.socks_port)
        })
    }

    pub fn socks_host(&self) -> &str {
        &self.socks_host
    }

    pub fn socks_port(&self) -> u16 {
        self.socks_port
    }

    pub fn proxy_addr(&self) -> String {
        format!("{}:{}", self.socks_host, self.socks_port)
    }

    /// Perform an HTTP/1.0 GET through this live `-D` SOCKS5 tunnel (useful for diagnostics
    /// and headless verification of remote-host web services such as `http://127.0.0.1:8080/`).
    pub async fn fetch_http_via_tunnel(
        &self,
        target_host: &str,
        target_port: u16,
        path: &str,
    ) -> Result<String, TransportError> {
        let proxy = ProxyConfig {
            kind: ProxyKind::Socks5,
            host: self.socks_host.clone(),
            port: self.socks_port,
            command: None,
            username: None,
            password: None,
        };
        let mut stream =
            connect_via_socks5_proxy(&proxy, target_host, target_port, Duration::from_secs(10))
                .await?;
        let req = format!(
            "GET {path} HTTP/1.0\r\nHost: {target_host}:{target_port}\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(req.as_bytes()).await?;
        stream.flush().await?;
        let mut buf = Vec::new();
        stream.read_to_end(&mut buf).await?;
        Ok(String::from_utf8_lossy(&buf).into_owned())
    }

    pub async fn stop(&self) -> Result<(), TransportError> {
        self.service.stop(&self.rule_id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_normalizer_handles_localhost_ports_and_domains() {
        for (raw, expected) in [
            ("127.0.0.1:8080", "http://127.0.0.1:8080/"),
            ("localhost:3000/dash", "http://localhost:3000/dash"),
            ("example.com:8080", "https://example.com:8080/"),
            ("example.com", "https://example.com/"),
            ("[::1]:3000", "http://[::1]:3000/"),
            ("192.168.2.2", "https://192.168.2.2/"),
            (
                "http://internal.local/metrics",
                "http://internal.local/metrics",
            ),
        ] {
            assert_eq!(normalize_browser_url(raw).as_deref(), Ok(expected));
        }
        for raw in [
            "",
            "about:blank",
            "file:///tmp",
            "https://user@example.test/",
            "https://:password@example.test/",
        ] {
            assert!(normalize_browser_url(raw).is_err());
        }
    }

    #[test]
    fn native_host_browser_symbol_linkage_and_lifecycle() {
        // Verifies ObjC `macos_webview.m` symbols link and execute safely off main thread
        let browser = NativeHostBrowser::new(Some(("127.0.0.1", 10808)));
        assert_eq!(browser.socks5_proxy(), Some(("127.0.0.1".into(), 10808)));
        browser.set_frame(0.0, 36.0, 420.0, 640.0);
        browser.set_hidden(false);
        browser.load_url("http://127.0.0.1:8080/");
        browser.set_zoom(1.25);
        assert!((browser.zoom() - 1.25).abs() < f64::EPSILON);
        let st = browser.state();
        assert_eq!(st.url, "http://127.0.0.1:8080/");
        browser.go_back();
        browser.go_forward();
        browser.reload();
        browser.stop_loading();
        browser.evaluate_js("document.title");
        browser.set_socks5_proxy(None);
        assert_eq!(browser.socks5_proxy(), None);
        browser.set_hidden(true);
        browser.destroy();
    }
}
