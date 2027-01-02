//! GTK and GPUI both own a display connection. A GTK child cannot be reparented
//! across Wayland connections, so composite its damaged surface in GPUI instead.
mod downloads;
mod gtk;
mod ime;
mod input;
use super::{HostBrowserPanelState, HostBrowserWebState, NetcattyShell};
pub(super) use downloads::{browser_download_command, browser_download_rows};
use gpui_kit::{Context, FocusHandle, RenderImage, Window};
use gtk::*;
pub(crate) use input::viewport;
use std::{
    cell::{Cell, RefCell},
    ffi::{CStr, CString},
    rc::{Rc, Weak},
    sync::Arc,
};

#[derive(Default)]
pub(super) struct BrowserSiteSession(RefCell<Option<Rc<Site>>>);
struct Site {
    gtk: &'static Gtk,
    context: Ptr,
    proxy: Option<CString>,
}
impl Drop for Site {
    fn drop(&mut self) {
        unsafe { (self.gtk.g_object_unref)(self.context) }
    }
}

pub(crate) struct NativeHostBrowser(Result<Rc<Page>, String>);
struct Page {
    site: Rc<Site>,
    window: Ptr,
    view: Ptr,
    dirty: Cell<bool>,
    hidden: Cell<bool>,
    origin: Cell<gpui_kit::Point<gpui_kit::Pixels>>,
    scale: Cell<f64>,
    zoom: Cell<f64>,
    error: RefCell<Option<String>>,
    requested: RefCell<Option<String>>,
    frame: RefCell<Option<Arc<RenderImage>>>,
    snapshot: RefCell<Option<Arc<RenderImage>>>,
    icon_dirty: Cell<bool>,
    custom_icons: RefCell<Vec<String>>,
    focus: RefCell<Option<FocusHandle>>,
    ime: ime::Composition,
    want_focus: Cell<bool>,
    owner: RefCell<Option<gpui_kit::WeakEntity<NetcattyShell>>>,
    slot: Cell<usize>,
    tab: RefCell<String>,
    downloads: downloads::Downloads,
}
thread_local! {
    static PAGES: RefCell<Vec<Weak<Page>>> = const { RefCell::new(Vec::new()) };
    static PUMP: Cell<bool> = const { Cell::new(false) };
}

unsafe fn text(s: Str) -> String {
    if s.is_null() {
        String::new()
    } else {
        CStr::from_ptr(s).to_string_lossy().into_owned()
    }
}

unsafe extern "C" fn damage(_: Ptr, _: Ptr, page: &Page) -> i32 {
    page.dirty.set(true);
    0
}
unsafe extern "C" fn favicon_changed(_: Ptr, _: Ptr, page: &Page) {
    page.icon_dirty.set(true);
}
unsafe extern "C" fn png_chunk(data: Ptr, bytes: *const u8, len: u32) -> i32 {
    let png = &mut *data.cast::<Vec<u8>>();
    if png.len() + len as usize > 65536 {
        return 11;
    }
    png.extend_from_slice(std::slice::from_raw_parts(bytes, len as usize));
    0
}
unsafe extern "C" fn failed(_: Ptr, _: i32, _: Str, error: &Error, page: &Page) -> i32 {
    // WebKitNetworkErrorCancelled and WebKitPolicyErrorFrameLoadInterruptedByPolicyChange.
    if !matches!(error.code, 302 | 102) {
        page.error.replace(Some(text(error.message)));
    }
    1
}
unsafe extern "C" fn policy(_: Ptr, decision: Ptr, kind: i32, page: &Page) -> i32 {
    let g = page.site.gtk;
    if kind == 2 {
        if (g.webkit_response_policy_decision_is_mime_type_supported)(decision) == 0 {
            (g.webkit_policy_decision_download)(decision);
            return 1;
        }
        return 0;
    }
    let action = (g.webkit_navigation_policy_decision_get_navigation_action)(decision);
    let request = (g.webkit_navigation_action_get_request)(action);
    let uri = text((g.webkit_uri_request_get_uri)(request));
    if url::Url::parse(&uri).is_ok_and(|u| {
        matches!(u.scheme(), "http" | "https") && u.username().is_empty() && u.password().is_none()
    }) {
        if kind == 0 {
            return 0;
        }
        page.requested.replace(Some(uri));
    }
    (g.webkit_policy_decision_ignore)(decision);
    1
}

impl Page {
    unsafe fn favicon(&self, url: &str) -> Option<String> {
        use base64::{engine::general_purpose::STANDARD, Engine};
        if !self.icon_dirty.replace(false) {
            return None;
        }
        let origin = netcatty_domain::browser_bookmarks::icons::origin(url)?;
        if self.custom_icons.borrow().contains(&origin) {
            return None;
        }
        let g = self.site.gtk;
        let surface = (g.webkit_web_view_get_favicon)(self.view);
        if surface.is_null()
            || !(1..=256).contains(&(g.cairo_image_surface_get_width)(surface))
            || !(1..=256).contains(&(g.cairo_image_surface_get_height)(surface))
        {
            return None;
        }
        let mut png = Vec::<u8>::new();
        let status = (g.cairo_surface_write_to_png_stream)(
            surface,
            png_chunk,
            (&mut png as *mut Vec<u8>).cast(),
        );
        (status == 0).then(|| format!("data:image/png;base64,{}", STANDARD.encode(png)))
    }
    unsafe fn new(
        proxy: Option<(&str, u16)>,
        session: &BrowserSiteSession,
    ) -> Result<Rc<Self>, String> {
        let g = api().ok_or("Install WebKitGTK 4.1 (libwebkit2gtk-4.1.so.0) to open web pages")?;
        if (g.gtk_init_check)(NIL, NIL) == 0 {
            return Err("GTK could not open the display".into());
        }
        let proxy =
            proxy.map(|(host, port)| CString::new(format!("socks5://{host}:{port}")).unwrap());
        let mut sites = session.0.borrow_mut();
        if !sites.as_ref().is_some_and(|s| s.proxy == proxy) {
            let context = (g.webkit_web_context_new_ephemeral)();
            (g.webkit_web_context_set_favicon_database_directory)(context, std::ptr::null());
            if let Some(addr) = &proxy {
                let settings = (g.webkit_network_proxy_settings_new)(addr.as_ptr(), NIL);
                if settings.is_null() {
                    (g.g_object_unref)(context);
                    return Err("Could not configure the SSH browser proxy".into());
                }
                let manager = (g.webkit_web_context_get_website_data_manager)(context);
                (g.webkit_website_data_manager_set_network_proxy_settings)(manager, 2, settings);
                (g.webkit_network_proxy_settings_free)(settings);
            }
            (g.g_signal_connect_data)(
                context,
                c"download-started".as_ptr(),
                downloads::started as Ptr,
                NIL,
                NIL,
                0,
            );
            *sites = Some(Rc::new(Site {
                gtk: g,
                context,
                proxy,
            }));
        }
        let site = sites.as_ref().unwrap().clone();
        let window = (g.gtk_offscreen_window_new)();
        let view = (g.webkit_web_view_new_with_context)(site.context);
        let settings = (g.webkit_web_view_get_settings)(view);
        (g.webkit_settings_set_hardware_acceleration_policy)(settings, 2);
        if site.proxy.is_some() {
            (g.webkit_settings_set_enable_webrtc)(settings, 0);
            (g.webkit_settings_set_enable_dns_prefetching)(settings, 0);
        }
        (g.gtk_container_add)(window, view);
        let page = Rc::new(Self {
            site,
            window,
            view,
            dirty: Cell::new(true),
            hidden: Cell::new(true),
            origin: Default::default(),
            scale: Cell::new(1.),
            zoom: Cell::new(1.),
            error: Default::default(),
            requested: Default::default(),
            frame: Default::default(),
            snapshot: Default::default(),
            icon_dirty: Cell::new(false),
            custom_icons: Default::default(),
            focus: Default::default(),
            ime: ime::Composition::install(g, view),
            want_focus: Cell::new(false),
            owner: Default::default(),
            slot: Cell::new(0),
            tab: Default::default(),
            downloads: Default::default(),
        });
        let data = Rc::as_ptr(&page) as Ptr;
        (g.g_signal_connect_data)(
            window,
            c"damage-event".as_ptr(),
            damage as Ptr,
            data,
            NIL,
            0,
        );
        (g.g_signal_connect_data)(view, c"load-failed".as_ptr(), failed as Ptr, data, NIL, 0);
        (g.g_signal_connect_data)(
            view,
            c"notify::favicon".as_ptr(),
            favicon_changed as Ptr,
            data,
            NIL,
            0,
        );
        (g.g_signal_connect_data)(view, c"decide-policy".as_ptr(), policy as Ptr, data, NIL, 0);
        PAGES.with_borrow_mut(|pages| pages.push(Rc::downgrade(&page)));
        Ok(page)
    }

    unsafe fn paint(&self) {
        let g = self.site.gtk;
        let pix = (g.gtk_offscreen_window_get_pixbuf)(self.window);
        if pix.is_null() {
            return;
        }
        let w = (g.gdk_pixbuf_get_width)(pix) as usize;
        let h = (g.gdk_pixbuf_get_height)(pix) as usize;
        let stride = (g.gdk_pixbuf_get_rowstride)(pix) as usize;
        let n = (g.gdk_pixbuf_get_n_channels)(pix) as usize;
        let src = (g.gdk_pixbuf_get_pixels)(pix);
        let mut data = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            let row = std::slice::from_raw_parts(src.add(y * stride), w * n);
            for p in row.chunks_exact(n) {
                data.extend_from_slice(&[p[2], p[1], p[0], 255]);
            }
        }
        (g.g_object_unref)(pix);
        let pixels = image::RgbaImage::from_raw(w as u32, h as u32, data).unwrap();
        self.frame
            .replace(Some(Arc::new(RenderImage::new(vec![image::Frame::new(
                pixels,
            )]))));
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        unsafe {
            let g = self.site.gtk;
            for widget in [self.view, self.window] {
                (g.g_signal_handlers_disconnect_matched)(
                    widget,
                    1 << 4,
                    0,
                    0,
                    NIL,
                    NIL,
                    self as *mut Self as Ptr,
                );
            }
            downloads::close(self.view);
            (g.gtk_widget_destroy)(self.window);
        }
    }
}

impl NativeHostBrowser {
    pub(crate) fn is_native_supported() -> bool {
        api().is_some()
    }
    pub(crate) fn supports_routed_pages() -> bool {
        Self::is_native_supported()
    }
    pub(super) fn new_in_session(proxy: Option<(&str, u16)>, session: &BrowserSiteSession) -> Self {
        Self(unsafe { Page::new(proxy, session) })
    }
    pub(super) fn mount(
        &self,
        panel: &HostBrowserPanelState,
        w: &Window,
        cx: &mut Context<NetcattyShell>,
    ) {
        let Ok(p) = &self.0 else { return };
        p.owner.replace(Some(cx.weak_entity()));
        p.slot.set(Arc::as_ptr(&panel.viewport_bounds) as usize);
        p.tab.borrow_mut().clone_from(&panel.active_tab_id);
        p.scale.set(w.scale_factor() as f64);
        if PUMP.replace(true) {
            return;
        }
        let g = p.site.gtk;
        cx.spawn(async move |_, cx| {
            let mut draining_since = None;
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(16))
                    .await;
                // Yield to GPUI even when WebKit continuously queues animations.
                for _ in 0..32 {
                    if unsafe { (g.g_main_context_iteration)(NIL, 0) } == 0 {
                        break;
                    }
                }
                let mut repaint = Vec::new();
                let empty = PAGES.with_borrow_mut(|pages| {
                    pages.retain(|weak| {
                        let Some(page) = weak.upgrade() else {
                            return false;
                        };
                        if !page.hidden.get() && page.dirty.replace(false) {
                            unsafe { page.paint() };
                            repaint.extend(page.owner.borrow().clone());
                        }
                        true
                    });
                    pages.is_empty()
                });
                if empty {
                    // WebKit posts asynchronous process teardown to GLib after destroy.
                    let start = draining_since.get_or_insert_with(std::time::Instant::now);
                    if start.elapsed() >= std::time::Duration::from_secs(1) {
                        break;
                    }
                } else {
                    draining_since = None;
                }
                for shell in repaint {
                    let _ = shell.update(cx, |_, cx| cx.notify());
                }
            }
            PUMP.set(false);
        })
        .detach();
    }
    pub(super) fn bind_window(&self, w: &Window) -> Result<usize, String> {
        self.0.as_ref().map_err(Clone::clone)?;
        Ok(
            (w.window_handle().window_id().as_u64() as usize).rotate_left(32)
                ^ w.scale_factor().to_bits() as usize,
        )
    }
    pub(super) fn set_frame(&self, x: f64, y: f64, w: f64, h: f64) {
        if let Ok(p) = &self.0 {
            use gpui_kit::{point, px};
            p.origin.set(point(px(x as f32), px(y as f32)));
            unsafe {
                let g = p.site.gtk;
                let zoom = p.scale.get() / (g.gtk_widget_get_scale_factor)(p.window) as f64;
                p.zoom.set(zoom);
                (g.webkit_web_view_set_zoom_level)(p.view, zoom);
                // GtkOffscreenWindow follows its child's requisition, not WM resize requests.
                (g.gtk_widget_set_size_request)(
                    p.view,
                    (w * zoom).round().max(1.) as i32,
                    (h * zoom).round().max(1.) as i32,
                );
            }
        }
    }
    pub(super) fn set_hidden(&self, hide: bool) {
        if let Ok(p) = &self.0 {
            unsafe {
                p.hidden.set(hide);
                if hide {
                    (p.site.gtk.gtk_widget_hide)(p.window);
                    p.frame.take();
                } else {
                    (p.site.gtk.gtk_widget_show_all)(p.window);
                    p.dirty.set(true);
                }
            }
        }
    }
    pub(super) fn load_url(&self, url: &str) {
        if let (Ok(p), Ok(uri)) = (&self.0, CString::new(url)) {
            p.error.take();
            unsafe { (p.site.gtk.webkit_web_view_load_uri)(p.view, uri.as_ptr()) }
        }
    }
    pub(super) fn state(&self) -> HostBrowserWebState {
        let Ok(p) = &self.0 else {
            return HostBrowserWebState::default();
        };
        let g = p.site.gtk;
        unsafe {
            let url = text((g.webkit_web_view_get_uri)(p.view));
            HostBrowserWebState {
                favicon_data_url: p.favicon(&url),
                url,
                title: text((g.webkit_web_view_get_title)(p.view)),
                is_loading: (g.webkit_web_view_is_loading)(p.view) != 0,
                can_go_back: (g.webkit_web_view_can_go_back)(p.view) != 0,
                can_go_forward: (g.webkit_web_view_can_go_forward)(p.view) != 0,
                estimated_progress: (g.webkit_web_view_get_estimated_load_progress)(p.view),
                last_error: p.error.borrow().clone(),
            }
        }
    }
    pub(super) fn go_back(&self) {
        if let Ok(p) = &self.0 {
            unsafe { (p.site.gtk.webkit_web_view_go_back)(p.view) }
        }
    }
    pub(super) fn go_forward(&self) {
        if let Ok(p) = &self.0 {
            unsafe { (p.site.gtk.webkit_web_view_go_forward)(p.view) }
        }
    }
    pub(super) fn reload(&self) {
        if let Ok(p) = &self.0 {
            p.error.take();
            unsafe { (p.site.gtk.webkit_web_view_reload)(p.view) }
        }
    }
    pub(super) fn stop_loading(&self) {
        if let Ok(p) = &self.0 {
            unsafe { (p.site.gtk.webkit_web_view_stop_loading)(p.view) }
        }
    }
    pub(super) fn take_requested_tab(&self) -> Option<String> {
        self.0.as_ref().ok()?.requested.take()
    }
    pub(super) fn focus_host(&self) {
        if let Ok(p) = &self.0 {
            p.want_focus.set(false);
        }
    }
    pub(super) fn focus_page(&self) {
        if let Ok(p) = &self.0 {
            p.want_focus.set(true);
        }
    }
    // Shortcuts are captured by the GPUI panel, not a native child window.
    pub(super) fn take_shortcut(&self) -> Option<String> {
        None
    }
    pub(super) fn device_certificate(&self, _: &str, _: Option<&[u8]>) -> bool {
        false
    }
    pub(super) fn refresh_favicon(&self) {
        if let Ok(p) = &self.0 {
            p.icon_dirty.set(true);
        }
    }
    pub(super) fn set_custom_icon_origins(&self, origins: &[String]) {
        if let Ok(p) = &self.0 {
            p.custom_icons.replace(origins.to_vec());
        }
    }
    pub(super) fn snapshot_and_hide(&self) -> bool {
        let Ok(p) = &self.0 else { return false };
        p.snapshot.replace(p.frame.take());
        self.set_hidden(true);
        p.snapshot.borrow().is_some()
    }
    pub(super) fn clear_snapshot(&self) {
        if let Ok(p) = &self.0 {
            p.snapshot.take();
        }
    }
    pub(super) fn take_snapshot_png(&self) -> Option<Vec<u8>> {
        use image::ImageEncoder;
        let frame = self.0.as_ref().ok()?.snapshot.take()?;
        let size = frame.size(0);
        let mut pixels = frame.as_bytes(0)?.to_vec();
        for p in pixels.chunks_exact_mut(4) {
            p.swap(0, 2);
        }
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(
                &pixels,
                size.width.0 as u32,
                size.height.0 as u32,
                image::ExtendedColorType::Rgba8,
            )
            .ok()?;
        Some(png)
    }
}
