//! GTK 3 / WebKitGTK 4.1 ABI. The portable binary must also start on desktops
//! without WebKit. Resolve the complete API before constructing any widgets.
use std::ffi::{c_char, c_void};
pub type Ptr = *mut c_void;
pub type Str = *const c_char;
pub const NIL: Ptr = std::ptr::null_mut();

#[repr(C)]
#[derive(Default)]
pub struct TypeQuery {
    pub id: usize,
    pub name: Str,
    pub class_size: u32,
    pub instance_size: u32,
}

macro_rules! library {
    ($($name:ident($($arg:ty),*) $(-> $ret:ty)?;)+) => {
        pub struct Gtk { pub g_signal_emit_by_name: unsafe extern "C" fn(Ptr,Str,...), $(pub $name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)+ }
        impl Gtk {
            unsafe fn load() -> Option<Self> {
                // GTK registers process-global GTypes; never dlclose the library.
                let lib = libc::dlopen(c"libwebkit2gtk-4.1.so.0".as_ptr(), libc::RTLD_NOW);
                if lib.is_null() { return None; }
                let emit = libc::dlsym(lib,c"g_signal_emit_by_name".as_ptr());
                if emit.is_null() { return None; }
                Some(Self { g_signal_emit_by_name: std::mem::transmute::<Ptr,unsafe extern "C" fn(Ptr,Str,...)>(emit), $($name: {
                    let addr = libc::dlsym(lib, concat!(stringify!($name), "\0").as_ptr().cast());
                    if addr.is_null() { return None; }
                    std::mem::transmute::<Ptr, unsafe extern "C" fn($($arg),*) $(-> $ret)?>(addr)
                },)+ })
            }
        }
    }
}

pub fn api() -> Option<&'static Gtk> {
    static API: std::sync::OnceLock<Option<Gtk>> = std::sync::OnceLock::new();
    API.get_or_init(|| unsafe { Gtk::load() }).as_ref()
}

library! {
    gtk_init_check(Ptr, Ptr) -> i32;
    g_get_monotonic_time() -> i64;
    g_main_context_iteration(Ptr,i32) -> i32;
    g_object_ref(Ptr) -> Ptr;
    g_object_unref(Ptr);
    g_object_get_type() -> usize;
    g_type_query(usize,*mut TypeQuery);
    g_type_register_static_simple(usize,Str,u32,unsafe extern "C" fn(Ptr,Ptr),u32,Ptr,u32) -> usize;
    g_object_new_with_properties(usize,u32,Ptr,Ptr) -> Ptr;
    g_object_set_data_full(Ptr,Str,Ptr,unsafe extern "C" fn(Ptr));
    g_object_get_data(Ptr,Str) -> Ptr;
    g_strdup(Str) -> Str;
    webkit_input_method_context_get_type() -> usize;
    webkit_web_view_set_input_method_context(Ptr,Ptr);
    g_signal_connect_data(Ptr,Str,Ptr,Ptr,Ptr,u32) -> libc::c_ulong;
    g_signal_handlers_disconnect_matched(Ptr,u32,u32,u32,Ptr,Ptr,Ptr) -> u32;
    gtk_offscreen_window_new() -> Ptr;
    gtk_offscreen_window_get_pixbuf(Ptr) -> Ptr;
    gtk_container_add(Ptr,Ptr);
    gtk_widget_set_size_request(Ptr,i32,i32);
    gtk_widget_show_all(Ptr);
    gtk_widget_hide(Ptr);
    gtk_widget_destroy(Ptr);
    gtk_widget_grab_focus(Ptr);
    gtk_widget_get_window(Ptr) -> Ptr;
    gtk_widget_get_scale_factor(Ptr) -> i32;
    gtk_widget_event(Ptr,Ptr) -> i32;
    gdk_pixbuf_get_width(Ptr) -> i32;
    gdk_pixbuf_get_height(Ptr) -> i32;
    gdk_pixbuf_get_rowstride(Ptr) -> i32;
    gdk_pixbuf_get_n_channels(Ptr) -> i32;
    gdk_pixbuf_get_pixels(Ptr) -> *const u8;
    gdk_event_new(i32) -> Ptr;
    gdk_event_free(Ptr);
    gdk_event_set_device(Ptr,Ptr);
    gdk_display_get_default() -> Ptr;
    gdk_display_get_default_seat(Ptr) -> Ptr;
    gdk_seat_get_pointer(Ptr) -> Ptr;
    gdk_seat_get_keyboard(Ptr) -> Ptr;
    gdk_unicode_to_keyval(u32) -> u32;
    gdk_keyval_from_name(Str) -> u32;
    webkit_web_context_new_ephemeral() -> Ptr;
    webkit_web_context_set_favicon_database_directory(Ptr,Str);
    webkit_web_view_get_favicon(Ptr) -> Ptr;
    cairo_image_surface_get_width(Ptr) -> i32;
    cairo_image_surface_get_height(Ptr) -> i32;
    cairo_surface_write_to_png_stream(Ptr,unsafe extern "C" fn(Ptr,*const u8,u32)->i32,Ptr) -> i32;
    webkit_web_context_get_website_data_manager(Ptr) -> Ptr;
    webkit_website_data_manager_set_network_proxy_settings(Ptr,i32,Ptr);
    webkit_network_proxy_settings_new(Str,Ptr) -> Ptr;
    webkit_network_proxy_settings_free(Ptr);
    webkit_web_view_new_with_context(Ptr) -> Ptr;
    webkit_web_view_get_settings(Ptr) -> Ptr;
    webkit_settings_set_hardware_acceleration_policy(Ptr,i32);
    webkit_settings_set_enable_webrtc(Ptr,i32);
    webkit_settings_set_enable_dns_prefetching(Ptr,i32);
    webkit_web_view_set_zoom_level(Ptr,f64);
    webkit_web_view_load_uri(Ptr,Str);
    webkit_web_view_get_uri(Ptr) -> Str;
    webkit_web_view_get_title(Ptr) -> Str;
    webkit_web_view_is_loading(Ptr) -> i32;
    webkit_web_view_get_estimated_load_progress(Ptr) -> f64;
    webkit_web_view_can_go_back(Ptr) -> i32;
    webkit_web_view_can_go_forward(Ptr) -> i32;
    webkit_web_view_go_back(Ptr);
    webkit_web_view_go_forward(Ptr);
    webkit_web_view_reload(Ptr);
    webkit_web_view_stop_loading(Ptr);
    webkit_navigation_action_get_request(Ptr) -> Ptr;
    webkit_navigation_policy_decision_get_navigation_action(Ptr) -> Ptr;
    webkit_uri_request_get_uri(Ptr) -> Str;
    webkit_policy_decision_ignore(Ptr);
    webkit_response_policy_decision_is_mime_type_supported(Ptr) -> i32;
    webkit_policy_decision_download(Ptr);
    webkit_download_get_web_view(Ptr) -> Ptr;
    webkit_download_get_request(Ptr) -> Ptr;
    webkit_download_get_response(Ptr) -> Ptr;
    webkit_uri_response_get_content_length(Ptr) -> u64;
    webkit_download_set_destination(Ptr,Str);
    webkit_download_get_received_data_length(Ptr) -> u64;
    webkit_download_cancel(Ptr);
    g_filename_to_uri(Str,Str,Ptr) -> Ptr;
    g_free(Ptr);
}

#[repr(C)]
pub struct Error {
    pub domain: u32,
    pub code: i32,
    pub message: Str,
}

// Public GdkEvent prefixes. GDK allocates and frees the full union, including
// its private device data. Only write the member matching the event type.
#[repr(C)]
pub struct Header {
    pub kind: i32,
    pub window: Ptr,
    pub sent: i8,
    pub time: u32,
}
#[repr(C)]
pub struct Button {
    pub header: Header,
    pub x: f64,
    pub y: f64,
    pub axes: Ptr,
    pub state: u32,
    pub button: u32,
}
#[repr(C)]
pub struct Scroll {
    pub header: Header,
    pub x: f64,
    pub y: f64,
    pub state: u32,
    pub direction: i32,
    pub device: Ptr,
    pub root_x: f64,
    pub root_y: f64,
    pub dx: f64,
    pub dy: f64,
}
#[repr(C)]
pub struct Key {
    pub header: Header,
    pub state: u32,
    pub keyval: u32,
}
