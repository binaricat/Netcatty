//! GPUI initializes OLE on the window thread. Keep all controllers and callbacks on that STA.
use ::windows::{
    core::{Interface, Result as WinResult, BOOL, HSTRING, PCWSTR, PWSTR},
    Win32::{
        Foundation::{E_POINTER, HWND, RECT},
        System::Com::{IStream, STREAM_SEEK_SET},
        UI::Shell::SHCreateMemStream,
    },
};
use base64::{engine::general_purpose::STANDARD, Engine};
use netcatty_transport::host_browser::{
    normalize_browser_url, BrowserDownload, HostBrowserWebState,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
};
use webview2_com::{
    AcceleratorKeyPressedEventHandler, CapturePreviewCompletedHandler, CoTaskMemPWSTR,
    CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, DownloadStartingEventHandler,
    FaviconChangedEventHandler, GetFaviconCompletedHandler, LaunchingExternalUriSchemeEventHandler,
    Microsoft::Web::WebView2::Win32::*, NavigationCompletedEventHandler,
    NavigationStartingEventHandler, NewWindowRequestedEventHandler, StateChangedEventHandler,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, SetFocus, VK_CONTROL};

#[derive(Default)]
pub(super) struct BrowserSiteSession {
    route: RefCell<Option<Rc<Route>>>,
}

#[derive(Default)]
struct Route {
    proxy: Option<String>,
    folder: OnceCell<tempfile::TempDir>,
}

pub(crate) struct NativeHostBrowser(Rc<Page>);

#[derive(Default)]
struct Page {
    route: Rc<Route>,
    parent: Cell<HWND>,
    scale: Cell<f64>,
    frame: Cell<[f64; 4]>,
    visible: Cell<bool>,
    focus: Cell<bool>,
    controller: OnceCell<ICoreWebView2Controller>,
    view: OnceCell<ICoreWebView2>,
    state: RefCell<HostBrowserWebState>,
    tab: Cell<Option<String>>,
    shortcut: Cell<Option<String>>,
    custom: RefCell<Vec<String>>,
    capture: RefCell<Option<Rc<Cell<Option<Vec<u8>>>>>>,
    downloads: RefCell<Option<Destination>>,
    started: Cell<bool>,
}

impl Drop for NativeHostBrowser {
    fn drop(&mut self) {
        if let Some(controller) = self.0.controller.get() {
            unsafe {
                let _ = controller.Close();
            }
        }
    }
}

fn text(read: impl FnOnce(*mut PWSTR) -> WinResult<()>) -> WinResult<String> {
    let mut value = PWSTR::null();
    read(&mut value)?;
    Ok(CoTaskMemPWSTR::from(value).to_string())
}

fn png(stream: &IStream, limit: usize) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    let mut buf = [0u8; 16384];
    unsafe {
        stream.Seek(0, STREAM_SEEK_SET, None).ok()?;
        loop {
            let mut read = 0;
            stream
                .Read(buf.as_mut_ptr().cast(), buf.len() as u32, Some(&mut read))
                .ok()
                .ok()?;
            if read == 0 {
                break;
            }
            if data.len() + read as usize > limit {
                return None;
            }
            data.extend_from_slice(&buf[..read as usize]);
        }
    }
    (!data.is_empty()).then_some(data)
}

impl NativeHostBrowser {
    pub(crate) fn is_native_supported() -> bool {
        static PRESENT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *PRESENT.get_or_init(|| unsafe {
            text(|p| GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), p)).is_ok()
        })
    }
    pub(super) fn supports_routed_pages() -> bool {
        Self::is_native_supported()
    }
    pub(super) fn new_in_session(proxy: Option<(&str, u16)>, session: &BrowserSiteSession) -> Self {
        let proxy = proxy.map(|(host, port)| format!("{host}:{port}"));
        let mut route = session.route.borrow_mut();
        if route.as_ref().is_none_or(|r| r.proxy != proxy) {
            *route = Some(Rc::new(Route {
                proxy,
                folder: OnceCell::new(),
            }));
        }
        Self(Rc::new(Page {
            route: route.as_ref().unwrap().clone(),
            ..Default::default()
        }))
    }
    pub(super) fn bind_window(&self, window: &gpui_kit::Window) -> Result<usize, String> {
        let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window)
            .map_err(|e| e.to_string())?
            .as_raw()
        else {
            return Err("Expected a Win32 window".into());
        };
        let hwnd = HWND(handle.hwnd.get() as _);
        let page = &self.0;
        let old = page.parent.replace(hwnd);
        if page.scale.replace(window.scale_factor() as f64) != page.scale.get() {
            page.resize();
        }
        if old.0.is_null() {
            if let Err(e) = page.start() {
                page.fail(e);
            }
        } else if old != hwnd {
            if let Some(c) = page.controller.get() {
                unsafe {
                    c.SetParentWindow(hwnd).map_err(|e| e.to_string())?;
                }
            }
        }
        Ok(hwnd.0 as usize)
    }
    pub(super) fn set_frame(&self, x: f64, y: f64, w: f64, h: f64) {
        self.0.frame.set([x, y, w, h]);
        self.0.resize();
    }
    pub(super) fn set_hidden(&self, hidden: bool) {
        self.0.visible.set(!hidden);
        if hidden {
            self.0.focus.set(false);
        }
        if let Some(c) = self.0.controller.get() {
            unsafe {
                let _ = c.SetIsVisible(!hidden);
            }
        }
    }
    pub(super) fn focus_page(&self) {
        self.0.focus.set(true);
        self.0.focus_if_requested();
    }
    pub(super) fn focus_host(&self) {
        self.0.focus.set(false);
        unsafe {
            SetFocus(self.0.parent.get().0);
        }
    }
    pub(super) fn load_url(&self, url: &str) {
        let Ok(url) = normalize_browser_url(url) else {
            return;
        };
        self.0.state.borrow_mut().url = url.clone();
        if let Some(view) = self.0.view.get() {
            self.0.navigate(view, &url);
        }
    }
    pub(super) fn go_back(&self) {
        if let Some(v) = self.0.view.get() {
            unsafe {
                let _ = v.GoBack();
            }
        }
    }
    pub(super) fn go_forward(&self) {
        if let Some(v) = self.0.view.get() {
            unsafe {
                let _ = v.GoForward();
            }
        }
    }
    pub(super) fn reload(&self) {
        if let Some(v) = self.0.view.get() {
            unsafe {
                let _ = v.Reload();
            }
        }
    }
    pub(super) fn stop_loading(&self) {
        if let Some(v) = self.0.view.get() {
            unsafe {
                let _ = v.Stop();
            }
        }
    }
    pub(super) fn state(&self) -> HostBrowserWebState {
        let mut state = self.0.state.borrow_mut();
        if let Some(v) = self.0.view.get() {
            unsafe {
                let mut back = BOOL::default();
                let mut forward = BOOL::default();
                let _ = v.CanGoBack(&mut back);
                let _ = v.CanGoForward(&mut forward);
                state.can_go_back = back.as_bool();
                state.can_go_forward = forward.as_bool();
                state.title = text(|p| v.DocumentTitle(p)).unwrap_or_default();
                if let Ok(url) = text(|p| v.Source(p)) {
                    if !state.is_loading && normalize_browser_url(&url).is_ok() {
                        state.url = url;
                    }
                }
            }
        }
        let result = state.clone();
        state.favicon_data_url = None;
        result
    }
    pub(super) fn take_shortcut(&self) -> Option<String> {
        self.0.shortcut.take()
    }
    pub(super) fn take_requested_tab(&self) -> Option<String> {
        self.0.tab.take()
    }
    pub(super) fn set_custom_icon_origins(&self, origins: &[String]) {
        self.0.custom.replace(origins.to_vec());
    }
    pub(super) fn refresh_favicon(&self) {
        self.0.favicon();
    }
    pub(super) fn clear_snapshot(&self) {
        self.0.capture.take();
    }
    pub(super) fn take_snapshot_png(&self) -> Option<Vec<u8>> {
        self.0.capture.borrow().as_ref()?.take()
    }
    pub(super) fn snapshot_and_hide(&self) -> bool {
        let started = self.0.view.get().is_some_and(|v| unsafe {
            let Some(stream) = SHCreateMemStream(None) else {
                return false;
            };
            let target = Rc::new(Cell::new(None));
            self.0.capture.replace(Some(target.clone()));
            let source = stream.clone();
            v.CapturePreview(
                COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
                &stream,
                &CapturePreviewCompletedHandler::create(Box::new(move |result| {
                    if result.is_ok() {
                        target.set(png(&source, 32 * 1024 * 1024));
                    }
                    Ok(())
                })),
            )
            .is_ok()
        });
        self.set_hidden(true);
        started
    }
    // WebView2's ALWAYS_ALLOW is shared by the entire browser profile. Never use it as a tab-local trust anchor.
    pub(super) fn device_certificate(&self, _url: &str, _data: Option<&[u8]>) -> bool {
        false
    }
    pub(super) fn configure_downloads(
        &self,
        profile: &Path,
        host: &str,
        dir: &Path,
        staging: &Path,
    ) {
        self.0.downloads.replace(Some(Destination {
            profile: profile.into(),
            host: host.into(),
            dir: dir.into(),
            staging: staging.into(),
        }));
    }
    pub(super) fn take_download_started(&self) -> bool {
        self.0.started.take()
    }
}

impl Page {
    fn fail(&self, error: impl std::fmt::Display) {
        let mut s = self.state.borrow_mut();
        s.is_loading = false;
        s.last_error = Some(format!("WebView2: {error}"));
    }
    fn resize(&self) {
        let [x, y, w, h] = self.frame.get();
        let px = |n: f64| (n * self.scale.get()).round() as i32;
        if let Some(c) = self.controller.get() {
            unsafe {
                let _ = c.SetBounds(RECT {
                    left: px(x),
                    top: px(y),
                    right: px(x + w),
                    bottom: px(y + h),
                });
            }
        }
    }
    fn focus_if_requested(&self) {
        if let Some(c) = self.controller.get() {
            if self.focus.take() && self.visible.get() {
                unsafe {
                    let _ = c.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
                }
            }
        }
    }
    fn navigate(&self, view: &ICoreWebView2, url: &str) {
        self.state.borrow_mut().is_loading = true;
        if let Err(e) = unsafe { view.Navigate(&HSTRING::from(url)) } {
            self.fail(e);
        }
    }
    fn start(self: &Rc<Self>) -> Result<(), String> {
        if self.route.folder.get().is_none() {
            let root = netcatty_transport::local_pty::safe_netcatty_temp_dir()
                .map_err(|e| e.to_string())?;
            let folder = tempfile::Builder::new()
                .prefix("webview2-")
                .tempdir_in(root)
                .map_err(|e| e.to_string())?;
            let _ = self.route.folder.set(folder);
        }
        let folder = self.route.folder.get().unwrap().path();
        let options: ICoreWebView2EnvironmentOptions =
            CoreWebView2EnvironmentOptions::default().into();
        if let Some(proxy) = &self.route.proxy {
            // Chromium bypasses localhost even with a fixed proxy unless explicitly subtracted.
            let args=format!("--proxy-server=socks5://{proxy} --proxy-bypass-list=<-loopback> --disable-quic --force-webrtc-ip-handling-policy=disable_non_proxied_udp --host-resolver-rules=\"MAP * ~NOTFOUND, EXCLUDE 127.0.0.1\"");
            unsafe {
                options
                    .SetAdditionalBrowserArguments(&HSTRING::from(args))
                    .map_err(|e| e.to_string())?;
            }
        }
        let weak = Rc::downgrade(self);
        let handler =
            CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |status, env| {
                if let Some(page) = weak.upgrade() {
                    if let Err(e) =
                        status.and_then(|_| page.create_controller(env.ok_or(E_POINTER)?))
                    {
                        page.fail(e);
                    }
                }
                Ok(())
            }));
        unsafe {
            CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                &HSTRING::from(folder.as_os_str()),
                &options,
                &handler,
            )
            .map_err(|e| e.to_string())
        }
    }
    fn create_controller(self: &Rc<Self>, env: ICoreWebView2Environment) -> WinResult<()> {
        unsafe {
            let env = env.cast::<ICoreWebView2Environment10>()?;
            let options = env.CreateCoreWebView2ControllerOptions()?;
            options.SetIsInPrivateModeEnabled(true)?;
            let weak = Rc::downgrade(self);
            let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
                move |status, controller| {
                    if let Some(page) = weak.upgrade() {
                        if let Err(e) =
                            status.and_then(|_| page.attach(controller.ok_or(E_POINTER)?))
                        {
                            page.fail(e);
                        }
                    } else if let Some(c) = controller {
                        let _ = c.Close();
                    }
                    Ok(())
                },
            ));
            env.CreateCoreWebView2ControllerWithOptions(self.parent.get(), &options, &handler)
        }
    }
    fn attach(self: &Rc<Self>, controller: ICoreWebView2Controller) -> WinResult<()> {
        unsafe {
            controller.SetIsVisible(false)?;
            let view = controller.CoreWebView2()?;
            let _ = self.controller.set(controller.clone());
            let settings = view.Settings()?;
            settings.SetAreDevToolsEnabled(false)?;
            settings.SetAreDefaultContextMenusEnabled(false)?;
            settings.SetIsWebMessageEnabled(false)?;
            settings.SetAreHostObjectsAllowed(false)?;
            let mut token = 0;
            let weak = Rc::downgrade(self);
            view.add_NavigationStarting(
                &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                    if let Some(a) = args {
                        let url = text(|p| a.Uri(p))?;
                        if normalize_browser_url(&url).is_err() {
                            return a.SetCancel(true);
                        }
                        if let Some(page) = weak.upgrade() {
                            let mut s = page.state.borrow_mut();
                            s.url = url;
                            s.is_loading = true;
                            s.last_error = None;
                            s.favicon_data_url = None;
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            let weak = Rc::downgrade(self);
            view.add_NavigationCompleted(
                &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                    if let (Some(page), Some(a)) = (weak.upgrade(), args) {
                        let mut ok = BOOL::default();
                        a.IsSuccess(&mut ok)?;
                        page.state.borrow_mut().is_loading = false;
                        if !ok.as_bool() {
                            let mut code = COREWEBVIEW2_WEB_ERROR_STATUS::default();
                            a.WebErrorStatus(&mut code)?;
                            if code != COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED {
                                page.fail(format!("Navigation failed ({})", code.0));
                            }
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            let weak = Rc::downgrade(self);
            view.add_NewWindowRequested(
                &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
                    if let Some(a) = args {
                        a.SetHandled(true)?;
                        if let Some(page) = weak.upgrade() {
                            page.tab
                                .set(normalize_browser_url(&text(|p| a.Uri(p))?).ok());
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            view.cast::<ICoreWebView2_18>()?
                .add_LaunchingExternalUriScheme(
                    &LaunchingExternalUriSchemeEventHandler::create(Box::new(|_, a| {
                        if let Some(a) = a {
                            a.SetCancel(true)?;
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;
            let weak = Rc::downgrade(self);
            controller.add_AcceleratorKeyPressed(
                &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                    if let (Some(page), Some(a)) = (weak.upgrade(), args) {
                        let mut key = 0;
                        let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
                        a.VirtualKey(&mut key)?;
                        a.KeyEventKind(&mut kind)?;
                        if kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                            && GetKeyState(VK_CONTROL as i32) < 0
                            && matches!(key, 76 | 84 | 87 | 82)
                        {
                            page.shortcut
                                .set(Some((key as u8 as char).to_ascii_lowercase().to_string()));
                            a.SetHandled(true)?;
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            let weak = Rc::downgrade(self);
            view.cast::<ICoreWebView2_15>()?.add_FaviconChanged(
                &FaviconChangedEventHandler::create(Box::new(move |_, _| {
                    if let Some(page) = weak.upgrade() {
                        page.favicon();
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            let weak = Rc::downgrade(self);
            view.cast::<ICoreWebView2_4>()?.add_DownloadStarting(
                &DownloadStartingEventHandler::create(Box::new(move |_, args| {
                    if let Some(a) = args {
                        a.SetHandled(true)?;
                        if let Some(page) = weak.upgrade() {
                            if let Err(e) = page.download(&a) {
                                page.fail(e);
                                a.SetCancel(true)?;
                            }
                        } else {
                            a.SetCancel(true)?;
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            let _ = self.view.set(view.clone());
            self.resize();
            controller.SetIsVisible(self.visible.get())?;
            self.focus_if_requested();
            let url = self.state.borrow().url.clone();
            if !url.is_empty() {
                self.navigate(&view, &url);
            }
            Ok(())
        }
    }
    fn favicon(self: &Rc<Self>) {
        let Some(view) = self
            .view
            .get()
            .and_then(|v| v.cast::<ICoreWebView2_15>().ok())
        else {
            return;
        };
        let url = self.state.borrow().url.clone();
        let Ok(parsed) = url::Url::parse(&url) else {
            return;
        };
        let origin = parsed.origin().ascii_serialization();
        if self.custom.borrow().contains(&origin) {
            return;
        }
        let weak = Rc::downgrade(self);
        unsafe {
            let _ = view.GetFavicon(
                COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG,
                &GetFaviconCompletedHandler::create(Box::new(move |status, stream| {
                    if let (Ok(()), Some(page), Some(stream)) = (status, weak.upgrade(), stream) {
                        let mut state = page.state.borrow_mut();
                        if state.url == url && !page.custom.borrow().contains(&origin) {
                            state.favicon_data_url = png(&stream, 256 * 1024).map(|data| {
                                format!("data:image/png;base64,{}", STANDARD.encode(data))
                            });
                        }
                    }
                    Ok(())
                })),
            );
        }
    }
}

struct Destination {
    profile: PathBuf,
    host: String,
    dir: PathBuf,
    staging: PathBuf,
}

// The history file is shared with the other platforms. Active COM objects stay on the UI thread.
#[derive(Default)]
struct Downloads {
    rows: Vec<serde_json::Value>,
    active: HashMap<String, ICoreWebView2DownloadOperation>,
}
thread_local! {static DOWNLOADS:RefCell<HashMap<PathBuf,Downloads>>=RefCell::default();}

fn history<T>(profile: &Path, f: impl FnOnce(&mut Downloads) -> T) -> T {
    DOWNLOADS.with_borrow_mut(|stores| {
        let store = stores.entry(profile.into()).or_insert_with(|| {
            let mut downloads = Downloads::default();
            if let Ok(data) = std::fs::read(profile.join("host-browser-downloads.json")) {
                downloads.rows = serde_json::from_slice(&data).unwrap_or_default();
                for row in &mut downloads.rows {
                    if row["status"] == "progressing" || row["status"] == "waiting" {
                        row["status"] = "interrupted".into();
                    }
                }
            }
            downloads
        });
        f(store)
    })
}
impl Downloads {
    fn save(&self, profile: &Path) {
        let result = (|| -> std::io::Result<()> {
            let file = tempfile::NamedTempFile::new_in(profile)?;
            serde_json::to_writer(&file, &self.rows)?;
            file.persist(profile.join("host-browser-downloads.json"))?;
            Ok(())
        })();
        if let Err(e) = result {
            eprintln!("Could not save browser download history: {e}");
        }
    }
}
pub(super) fn browser_download_rows(profile: &Path, host: &str) -> Vec<BrowserDownload> {
    history(profile, |store| {
        store
            .rows
            .iter()
            .filter(|r| r["hostId"] == host)
            .filter_map(|r| {
                let mut row = r.clone();
                let missing =
                    row["status"] == "completed" && !Path::new(row["savePath"].as_str()?).is_file();
                row["missing"] = missing.into();
                if let Some(op) = store.active.get(row["id"].as_str()?) {
                    let mut n = 0;
                    unsafe {
                        let _ = op.BytesReceived(&mut n);
                    }
                    row["received"] = n.max(0).into();
                }
                serde_json::from_value(row).ok()
            })
            .collect()
    })
}
pub(super) fn browser_download_command(profile: &Path, host: &str, command: &str, id: &str) {
    let cancel = history(profile, |store| {
        if command == "cancel"
            && store
                .rows
                .iter()
                .any(|r| r["hostId"] == host && r["id"] == id)
        {
            return store.active.get(id).cloned();
        }
        store.rows.retain(|r| {
            r["hostId"] != host
                || r["status"] == "progressing"
                || !(command == "clear" || command == "remove" && r["id"] == id)
        });
        store.save(profile);
        None
    });
    if let Some(op) = cancel {
        unsafe {
            let _ = op.Cancel();
        }
    }
}

fn publish(stage: &Path, dir: &Path, name: &Path) -> std::io::Result<PathBuf> {
    use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_COPY_ALLOWED};
    std::fs::create_dir_all(dir)?;
    let mut path = dir.join(name);
    let source = HSTRING::from(stage.as_os_str());
    for n in 1.. {
        // Preserve the Windows internet zone stream and never replace an existing file.
        if unsafe {
            MoveFileExW(
                source.as_ptr(),
                HSTRING::from(path.as_os_str()).as_ptr(),
                MOVEFILE_COPY_ALLOWED,
            )
        } != 0
        {
            return Ok(path);
        }
        let error = std::io::Error::last_os_error();
        if error.kind() != std::io::ErrorKind::AlreadyExists {
            return Err(error);
        }
        let mut leaf = name.file_stem().unwrap().to_owned();
        leaf.push(format!(" ({n})"));
        if let Some(ext) = name.extension() {
            leaf.push(".");
            leaf.push(ext);
        }
        path = dir.join(leaf);
    }
    unreachable!()
}
impl Page {
    fn download(
        &self,
        args: &ICoreWebView2DownloadStartingEventArgs,
    ) -> Result<(), Box<dyn std::error::Error>> {
        unsafe {
            let dest = self.downloads.borrow();
            let dest = dest
                .as_ref()
                .ok_or("Missing browser download destination")?;
            let id = uuid::Uuid::new_v4().to_string();
            let suggested = PathBuf::from(text(|p| args.ResultFilePath(p))?);
            let name = PathBuf::from(suggested.file_name().ok_or("Missing download name")?);
            if name.to_string_lossy().contains(':') {
                return Err("Invalid download name".into());
            }
            let dir = dest.dir.clone();
            let profile = dest.profile.clone();
            std::fs::create_dir_all(&dest.staging)?;
            let stage = tempfile::Builder::new()
                .prefix("download-")
                .tempdir_in(&dest.staging)?;
            let path = stage.path().join(&name);
            args.SetResultFilePath(&HSTRING::from(path.as_os_str()))?;
            let op = args.DownloadOperation()?;
            let mut total = 0;
            op.TotalBytesToReceive(&mut total)?;
            let url = text(|p| op.Uri(p))?;
            let row = serde_json::json!({"id":id,"hostId":dest.host,"filename":name,"savePath":"","url":url,"status":"progressing","received":0,"total":total.max(0),"startedAt":now_ms()});
            let mut token = 0;
            let key = id.clone();
            op.add_StateChanged(
                &StateChangedEventHandler::create(Box::new(move |op, _| {
                    let Some(op) = op else { return Ok(()) };
                    let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
                    op.State(&mut state)?;
                    if state == COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS {
                        return Ok(());
                    }
                    let mut received = 0;
                    op.BytesReceived(&mut received)?;
                    let mut reason = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON::default();
                    let _ = op.InterruptReason(&mut reason);
                    history(&profile, |store| {
                        if store.active.remove(&key).is_none() {
                            return;
                        }
                        if let Some(r) = store.rows.iter_mut().find(|r| r["id"] == key) {
                            let status = if state == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED {
                                if let Ok(saved) = publish(&path, &dir, &name) {
                                    r["savePath"] = saved.to_string_lossy().as_ref().into();
                                    r["filename"] = saved
                                        .file_name()
                                        .unwrap()
                                        .to_string_lossy()
                                        .as_ref()
                                        .into();
                                    "completed"
                                } else {
                                    "interrupted"
                                }
                            } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED
                            {
                                "cancelled"
                            } else {
                                "interrupted"
                            };
                            r["status"] = status.into();
                            r["received"] = received.max(0).into();
                            r["endedAt"] = now_ms().into();
                            store.save(&profile);
                        }
                    });
                    let _ = &stage;
                    Ok(())
                })),
                &mut token,
            )?;
            history(&dest.profile, |store| {
                store.rows.insert(0, row);
                store.rows.truncate(500);
                store.active.insert(id, op);
                store.save(&dest.profile);
            });
            self.started.set(true);
            Ok(())
        }
    }
}
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(test)]
#[test]
fn browser_download_keeps_existing_file_and_extension() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("report.csv");
    let stage = dir.path().join("staged");
    std::fs::write(&first, b"original").unwrap();
    std::fs::write(&stage, b"new").unwrap();
    let saved = publish(&stage, dir.path(), Path::new("report.csv")).unwrap();
    assert_eq!(saved, dir.path().join("report (1).csv"));
    assert_eq!(std::fs::read(first).unwrap(), b"original");
    assert_eq!(std::fs::read(saved).unwrap(), b"new");
}
