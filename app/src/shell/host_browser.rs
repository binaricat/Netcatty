use super::*;
mod presentation;
mod certificate;
mod vault;
mod route;
#[cfg(all(test, feature = "ui-tests"))]
mod route_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod route_live_tests;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use self::windows as platform;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub(crate) use linux::viewport;
#[cfg(target_os = "linux")]
use self::linux as platform;
#[cfg(target_os = "macos")]
use netcatty_transport::host_browser as platform;
pub(super) use platform::NativeHostBrowser;
use presentation::Presentation;
use crate::chrome::side_panel::state::{BrowserRouteStatus, HostBrowserPanelState};
use netcatty_transport::host_browser::HostBrowserWebState;

#[derive(Default)]
pub(super) struct BrowserSessions {
    #[cfg(all(test, feature = "ui-tests"))]
    pub(super) simulate_local_webview: bool,
    #[cfg(all(test, feature = "ui-tests"))]
    routed_webview: Option<bool>,
    // The compact popup's Browser and file tools use this session in the home panel.
    pub(super) forwarded: Option<String>,
    current: Option<String>,
    pub(super) live: BrowserRuntime,
    pub(super) parked: HashMap<String, (HostBrowserPanelState, BrowserRuntime)>,
    poll_pending: bool,
}

// Browser's transient layout leaves the displayed tab's existing split panes intact.
const FORWARDED_BROWSER_PANEL: &str = "terminal-popup-browser-panel";

#[derive(Default)]
pub(super) struct BrowserRuntime {
    pages: HashMap<String, BrowserPage>,
    sites: platform::BrowserSiteSession,
    shown: Option<String>,
    pub(super) focus_page: Option<String>,
    capture: Option<presentation::Capture>,
    tunnel: Option<Arc<HostBrowserTunnel>>,
    opening: Option<tokio_util::sync::DropGuard>,
    pending_route: Option<uuid::Uuid>,
    route_requested: bool,
}

struct BrowserPage {
    web: NativeHostBrowser,
    icon_policy: Option<uuid::Uuid>,
    last_error: Option<String>,
    url: String,
    host_view: Option<usize>,
    bounds: Option<gpui_kit::Bounds<Pixels>>,
}

impl BrowserPage {
    fn sync_icon_policy(&mut self, panel: &HostBrowserPanelState) {
        let cache = panel.bookmark_sites.as_ref();
        let revision = cache.map(|cache| cache.request);
        if self.icon_policy == revision {
            return;
        }
        let custom = cache.into_iter()
            .flat_map(|cache| cache.icons.values())
            .filter(|icon| icon.mode == "custom")
            .map(|icon| icon.origin.clone())
            .collect::<Vec<_>>();
        self.web.set_custom_icon_origins(&custom);
        self.icon_policy = revision;
    }
}

impl BrowserRuntime {
    pub(super) fn downloads(profile: &std::path::Path, host: &str) -> Vec<netcatty_transport::host_browser::BrowserDownload> {
        platform::browser_download_rows(profile, host)
    }

    pub(super) fn take_download_starts(&self) -> bool {
        let mut started = false;
        // Coalesce simultaneous downloads across the tabs of this browser.
        for page in self.pages.values() {
            while page.web.take_download_started() {
                started = true;
            }
        }
        started
    }

    fn hide(&mut self) {
        self.cancel_capture();
        if let Some(page) = self.shown.take().and_then(|id| self.pages.get(&id)) {
            page.web.set_hidden(true);
        }
    }

    fn update_route(&mut self) {
        self.hide();
        self.pages.clear();
    }
}

impl NetcattyShell {
    pub(super) fn follows_popup_session(tool: SidePanelTool) -> bool {
        matches!(tool, SidePanelTool::HostBrowser | SidePanelTool::Sftp | SidePanelTool::Notes)
    }

    pub(super) fn forward_browser_from_popup(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        if !self.terminal_popups.get_by_attach_session(id).is_some_and(|popup| popup.owns_session_lifetime) {
            return false;
        }
        if self.host_browsers.forwarded.as_deref().is_some_and(|owner| owner != id) {
            self.release_forwarded_browser();
        }
        self.host_browsers.forwarded = Some(id.to_owned());
        // Switch the panel projection only. The home terminal, editor, Vault or SFTP
        // remains the current work surface and keeps its own input target.
        self.side_panel_state.switch_active_tab(FORWARDED_BROWSER_PANEL);
        self.side_panel_state.open_tool(SidePanelTool::HostBrowser);
        let main = self.input_owner;
        let focus = self.focus_handle.clone();
        cx.defer(move |cx| {
            if let Some(handle) = cx.windows().into_iter().find(|handle| handle.window_id() == main) {
                let _ = handle.update(cx, |_, window, cx| {
                    window.activate_window();
                    focus.focus(window, cx);
                });
            }
        });
        cx.notify();
        true
    }

    pub(super) fn forwarded_browser_tab(&self) -> Option<&WorkTabItem> {
        let id = self.host_browsers.forwarded.as_deref()?;
        let popup = self.terminal_popups.get_by_attach_session(id)?;
        self.tabs.iter().find(|tab| tab.id == popup.tab_id)
    }

    pub(super) fn release_forwarded_browser(&mut self) {
        if self.host_browsers.forwarded.take().is_some() {
            self.side_panel_state.apply(SidePanelAction::ClosePanel);
            self.side_panel_state.notes.open_by_tab.remove(FORWARDED_BROWSER_PANEL);
            self.side_panel_state.switch_active_tab(self.active_tab_id.clone());
        }
    }

    pub(super) fn select_browser_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.host_browsers.forwarded.is_some() && (self.forwarded_browser_tab().is_none()
            || !self.side_panel_state.open
            || !self.side_panel_state.focused_tool().is_some_and(Self::follows_popup_session)) {
            self.release_forwarded_browser();
        }
        self.unmount_closed_browsers(window, cx);
        let sessions = &self.workspace_controller.sessions;
        self.host_browsers
            .parked
            .retain(|id, _| sessions.get_session(id).is_some());
        let next = self.host_browsers.forwarded.clone()
            .or_else(|| self.workspace_controller.focused_session_id(&self.active_tab_id, cx));
        if self.host_browsers.current == next {
            return;
        }
        self.host_browsers.live.focus_page = None;
        self.host_browsers.live.hide();
        self.side_panel_state.browser.page_snapshot = None;
        self.side_panel_state.browser.certificate_retry = false;
        self.side_panel_state.browser.site_icon_menu = None;
        self.side_panel_state.browser.site_icon_editor = None;
        let panel = std::mem::take(&mut self.side_panel_state.browser);
        let runtime = std::mem::take(&mut self.host_browsers.live);
        if let Some(old) = self
            .host_browsers
            .current
            .take()
            .filter(|id| sessions.get_session(id).is_some())
        {
            self.host_browsers.parked.insert(old, (panel, runtime));
        }
        if let Some((panel, runtime)) = next
            .as_ref()
            .and_then(|id| self.host_browsers.parked.remove(id))
        {
            self.side_panel_state.browser = panel;
            self.host_browsers.live = runtime;
        }
        self.host_browsers.current = next;
        // The drawer and popovers belong to the mounted browser, not its history.
        self.side_panel_state.apply(SidePanelAction::BrowserCancelBookmark);
        self.side_panel_state.browser.bookmarks_open = false;
        self.side_panel_state.browser.downloads_open = false;
        self.side_panel_state.browser.download_menu = None;
        self.sync_browser_address_input(window, cx);
    }

    fn mosh_browser_ssh_config(
        &self,
        owner: &str,
        mosh: &netcatty_transport::MoshConfig,
        cx: &App,
    ) -> Option<netcatty_transport::SshConnectConfig> {
        let mut config = mosh.ssh.as_deref().cloned().or_else(|| {
            let host_id = self
                .workspace_controller
                .sessions
                .get_session(owner)
                .and_then(|s| s.read(cx).host_id.clone())?;
            let (host, _) = self.find_host_with_group(&host_id)?;
            self.sftp_ssh_config(host, "")
        })?;
        config.session_id = owner.to_owned();
        Some(config)
    }

    pub(super) fn project_browser_route(&mut self, cx: &App) {
        if !self.side_panel_state.open
            || !self.side_panel_state.has_tool(SidePanelTool::HostBrowser)
        {
            return;
        }
        let sessions = &self.workspace_controller.sessions;
        let owner = self.host_browsers.current.as_deref();
        let spec = owner.and_then(|id| sessions.session_launch_spec(id));
        let status = owner
            .and_then(|id| sessions.get_session(id))
            .map(|s| s.read(cx).status);
        let live = &self.host_browsers.live;
        let local_supported = NativeHostBrowser::is_native_supported();
        #[cfg(all(test, feature = "ui-tests"))]
        let local_supported = local_supported || self.host_browsers.simulate_local_webview;
        let routed_supported = NativeHostBrowser::supports_routed_pages();
        #[cfg(all(test, feature = "ui-tests"))]
        let routed_supported = self.host_browsers.routed_webview.unwrap_or(routed_supported);
        self.side_panel_state.browser.route = match spec {
            Some(TerminalLaunchSpec::Local(_)) if local_supported => {
                BrowserRouteStatus::Connected
            }
            Some(TerminalLaunchSpec::Local(_)) => BrowserRouteStatus::Unsupported,
            Some(TerminalLaunchSpec::Ssh(_) | TerminalLaunchSpec::Mosh(_)) if !routed_supported => {
                BrowserRouteStatus::Unsupported
            }
            Some(TerminalLaunchSpec::Ssh(_) | TerminalLaunchSpec::Mosh(_))
                if live.tunnel.as_ref().is_some_and(|t| t.is_active()) =>
            {
                BrowserRouteStatus::Connected
            }
            Some(TerminalLaunchSpec::Ssh(_) | TerminalLaunchSpec::Mosh(_))
                if live.pending_route.is_some()
                    || (!live.route_requested
                        && matches!(
                            status,
                            Some(
                                netcatty_terminal::SessionStatus::Connecting
                                    | netcatty_terminal::SessionStatus::Reconnecting
                                    | netcatty_terminal::SessionStatus::Connected
                            )
                        )) =>
            {
                BrowserRouteStatus::Connecting
            }
            Some(TerminalLaunchSpec::Ssh(_) | TerminalLaunchSpec::Mosh(_)) => {
                BrowserRouteStatus::Disconnected
            }
            _ => BrowserRouteStatus::NeedsSession,
        };
    }

    pub(super) fn handle_live_browser_action(
        &mut self,
        action: &SidePanelAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if matches!(action, SidePanelAction::BrowserChooseCertificate) {
            self.choose_device_certificate(cx);
            return true;
        }
        if matches!(action, SidePanelAction::BrowserNewTab | SidePanelAction::BrowserCloseTab(_)
            | SidePanelAction::BrowserSelectTab(_) | SidePanelAction::BrowserReorderTab{..}
            | SidePanelAction::BrowserReload | SidePanelAction::BrowserStop | SidePanelAction::BrowserBack
            | SidePanelAction::BrowserForward | SidePanelAction::BrowserNavigateUrl(_)
            | SidePanelAction::BrowserOpenBookmark(_)) {
            self.side_panel_state.browser.status_notice = None;
            self.side_panel_state.browser.certificate_retry = false;
        }
        if let SidePanelAction::BrowserDownloadCommand(command, id) = action {
            self.run_browser_download_command(command, id, cx);
            cx.notify();
            return true;
        }
        if matches!(
            action,
            SidePanelAction::BrowserNavigateUrl(_) | SidePanelAction::BrowserOpenBookmark(_)
        ) && self.side_panel_state.browser.route != BrowserRouteStatus::Connected
        {
            if self.side_panel_state.browser.route == BrowserRouteStatus::Disconnected {
                self.side_panel_state.browser.status_notice = Some("Reconnect to the host before opening a page".into());
            }
            cx.notify();
            return true;
        }
        if matches!(action, SidePanelAction::BrowserFocusAddress) {
            self.host_browsers.live.focus_page = None;
            if let Some(page) = self
                .host_browsers
                .live
                .pages
                .get(&self.side_panel_state.browser.active_tab_id)
            {
                page.web.focus_host();
            }

            self.browser_address_input.update(cx, |field, cx| {
                field.focus_handle(cx).focus(window, cx);
                field.select_all(window, cx);
            });
            return true;
        }
        if matches!(action, SidePanelAction::BrowserToggleSocks5) {
            self.start_browser_route(cx);
            return true;
        }
        let panel = &self.side_panel_state.browser;
        let Some(page) = self.host_browsers.live.pages.get(&panel.active_tab_id) else {
            return false;
        };
        match action {
            SidePanelAction::BrowserBack => page.web.go_back(),
            SidePanelAction::BrowserForward => page.web.go_forward(),
            SidePanelAction::BrowserReload => page.web.reload(),
            SidePanelAction::BrowserStop => page.web.stop_loading(),
            SidePanelAction::BrowserNavigateUrl(raw)
            | SidePanelAction::BrowserOpenBookmark(raw)
                if netcatty_transport::host_browser::normalize_browser_url(raw)
                    .ok()
                    .as_ref()
                    == Some(&page.url) =>
            {
                self.host_browsers.live.focus_page = Some(panel.active_tab_id.clone());
                page.web.reload();
            }
            _ => return false,
        }
        self.sync_browser_address_input(window, cx);
        cx.notify();
        true
    }

    fn run_browser_download_command(&mut self, command: &str, id: &str, cx: &mut Context<Self>) {
        let panel = &mut self.side_panel_state.browser;
        panel.download_menu = None;
        let dir = dirs::download_dir();
        let item = panel
            .downloads
            .iter()
            .find(|entry| entry.id == id && entry.status == "completed" && !entry.missing);
        match command {
            "open-folder" => {
                if let Some(dir) = dir {
                    if let Err(error) =
                        std::fs::create_dir_all(&dir).and_then(|()| open::that_detached(dir))
                    {
                        panel.status_notice = Some(error.to_string());
                    }
                }
            }
            "open" | "reveal" | "save-as" => {
                let Some(item) = item else { return };
                if command == "reveal" {
                    cx.reveal_path(&item.save_path);
                } else if command == "open" {
                    if let Err(error) = open::that_detached(&item.save_path) {
                        panel.status_notice = Some(error.to_string());
                    }
                } else if let Some(dir) = dir {
                    let source = item.save_path.clone();
                    let chooser = cx.prompt_for_new_path(&dir, Some(&item.filename));
                    cx.spawn(async move |shell, cx| {
                        let Ok(Ok(Some(path))) = chooser.await else {
                            return;
                        };
                        let result = cx
                            .background_executor()
                            .spawn(async move {
                                // Copy through a sibling and publish only once the full file is durable.
                                let parent = path.parent().ok_or_else(|| {
                                    std::io::Error::other("Missing destination folder")
                                })?;
                                let mut input = std::fs::File::open(source)?;
                                let mut output = tempfile::NamedTempFile::new_in(parent)?;
                                std::io::copy(&mut input, &mut output)?;
                                output.as_file().sync_all()?;
                                output.persist(path)?;
                                Ok::<(), std::io::Error>(())
                            })
                            .await;
                        if let Err(error) = result {
                            let _ = shell.update(cx, |_, _| {
                                crate::chrome::overlays::toast_error(error.to_string(), None)
                            });
                        }
                    })
                    .detach();
                }
            }
            "cancel" | "remove" | "clear" => {
                if let (Some(profile), Some(host)) =
                    (self.vault_runtime.as_ref(), panel.bookmark_owner.as_deref())
                {
                    platform::browser_download_command(
                        profile.root_dir(),
                        host,
                        command,
                        id,
                    );
                }
            }
            _ => {}
        }
    }

    pub(super) fn sync_native_host_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let has_browser = self.side_panel_state.has_tool(SidePanelTool::HostBrowser);
        let sessions = &self.workspace_controller.sessions;
        let owner = self.host_browsers.current.as_deref();
        let local = owner
            .and_then(|id| sessions.session_launch_spec(id))
            .is_some_and(|launch| matches!(launch, TerminalLaunchSpec::Local(_)));
        let remote = owner.and_then(|id| sessions.session_launch_spec(id))
            .is_some_and(|spec| matches!(spec, TerminalLaunchSpec::Ssh(_) | TerminalLaunchSpec::Mosh(_)));
        if self.side_panel_state.open && has_browser && remote && !self.app_locked
            && self.side_panel_state.browser.route == BrowserRouteStatus::Connecting
            && !self.host_browsers.live.route_requested
            && owner.and_then(|id| sessions.get_session(id))
                .is_some_and(|s| s.read(cx).status == netcatty_terminal::SessionStatus::Connected)
        {
            self.start_browser_route(cx);
        }
        let route_ready = local || (remote && self.host_browsers.live.tunnel.as_ref().is_some_and(|t| t.is_active()));
        let modal = self.quick_switcher_open || self.top_bar_popover.is_some()
            || self.tab_context_menu.is_some() || self.host_context_menu.is_some()
            || self.quick_connect.open || !self.plugin_prompts.is_empty()
            || self.host_probe_auth.visible_modal().is_some()
            || self.port_auth.visible_modal().is_some()
            || self.editor_state.unsaved_prompt.pending.is_some()
            || netcatty_ui::overlay::has_window_dialog(window, cx)
            || self.side_panel_state.toolbar_popover.is_some();
        let visible = route_ready && self.host_browsers.current.is_some()
            && self.side_panel_state.open && has_browser && !self.app_locked;
        let panel = &mut self.side_panel_state.browser;
        let live = &mut self.host_browsers.live;
        let tab = panel.active_tab_id.clone();
        live.pages
            .retain(|id, _| panel.tabs.iter().any(|t| &t.id == id));
        for page in live.pages.values_mut() {
            page.sync_icon_policy(panel);
        }
        let mode = presentation::presentation(panel, visible, modal);
        let focus_page = live.focus_page.take().as_ref() == Some(&tab);
        live.present(panel, mode, cx);
        let Presentation::Live(bounds) = mode else {
            if panel
                .downloads
                .iter()
                .any(|item| matches!(item.status.as_str(), "waiting" | "progressing"))
            {
                self.poll_host_browser(cx);
            }
            return;
        };
        let download_owner = panel
            .bookmark_owner
            .as_deref()
            .zip(self.vault_runtime.as_ref());
        {
            let Ok(_handle) = raw_window_handle::HasWindowHandle::window_handle(window) else {
                live.hide();
                return;
            };
            #[cfg(target_os = "macos")]
            let raw_window_handle::RawWindowHandle::AppKit(host) = _handle.as_raw() else {
                live.hide();
                return;
            };
            {
                let page = live
                    .pages
                    .entry(tab.clone())
                    .or_insert_with(|| BrowserPage {
                        web: NativeHostBrowser::new_in_session(
                            live.tunnel
                                .as_ref()
                                .map(|t| (t.socks_host(), t.socks_port())),
                            &live.sites,
                        ),
                        url: String::new(),
                        icon_policy: None,
                        last_error: None,
                        host_view: None,
                        bounds: None,
                    });
                page.sync_icon_policy(panel);
                #[cfg(target_os = "linux")]
                page.web.mount(panel, window, cx);
                if let Some((host, profile)) = download_owner {
                    if let Some(dir) = dirs::download_dir() {
                        page.web.configure_downloads(
                            profile.root_dir(),
                            host,
                            &dir,
                            &netcatty_transport::local_pty::netcatty_temp_dir()
                                .join("browser-downloads"),
                        );
                    }
                }
                #[cfg(target_os = "macos")]
                let host_ptr = host.ns_view.as_ptr() as usize;
                #[cfg(not(target_os = "macos"))]
                let host_ptr = match page.web.bind_window(window) {
                    Ok(host) => host,
                    Err(error) => {
                        if report_browser_error(panel, &mut page.last_error, Some(error)) {
                            cx.notify();
                        }
                        live.hide();
                        return;
                    }
                };
                if page.host_view != Some(host_ptr) {
                    page.host_view = Some(host_ptr);
                    page.bounds = None;
                }
                #[cfg(target_os = "macos")]
                unsafe {
                    page.web.bind_host_view(host.ns_view);
                }
                if page.bounds != Some(bounds) {
                    page.web.set_frame(
                        f32::from(bounds.origin.x) as f64,
                        f32::from(bounds.origin.y) as f64,
                        f32::from(bounds.size.width) as f64,
                        f32::from(bounds.size.height) as f64,
                    );
                    page.bounds = Some(bounds);
                }
                if live.shown.as_ref() != Some(&tab) {
                    page.web.set_hidden(false);
                    live.shown = Some(tab);
                }
                if focus_page {
                    page.web.focus_page();
                }
                if page.url != panel.url {
                    page.web.load_url(&panel.url);
                    page.url = panel.url.clone();
                } else {
                    if let Some(key) = page.web.take_shortcut() {
                        let action = match key.as_str() {
                            "l" => Some(SidePanelAction::BrowserFocusAddress),
                            "t" => Some(SidePanelAction::BrowserNewTab),
                            "w" => Some(SidePanelAction::BrowserCloseTab(
                                panel.active_tab_id.clone(),
                            )),
                            "r" => Some(SidePanelAction::BrowserReload),
                            _ => None,
                        };
                        if let Some(action) = action {
                            self.handle_side_panel_action(action, window, cx);
                            cx.notify();
                            return;
                        }
                    }
                    if let Some(url) = page.web.take_requested_tab() {
                        self.side_panel_state.apply(SidePanelAction::BrowserNewTab);
                        self.side_panel_state
                            .apply(SidePanelAction::BrowserNavigateUrl(url));
                        self.sync_browser_address_input(window, cx);
                        cx.notify();
                        return;
                    }
                    let mut snapshot = page.web.state();
                    if report_browser_error(panel, &mut page.last_error, snapshot.last_error.take()) {
                        panel.certificate_retry = page.web.device_certificate(&panel.url, None);
                        cx.notify();
                    }
                    if !snapshot.url.is_empty() {
                        let address = self.browser_address_input.read(cx);
                        let update_address = panel.url != snapshot.url
                            && (address.value().as_ref() == panel.url.as_str()
                                || !address.focus_handle(cx).is_focused(window));
                        page.url = snapshot.url.clone();
                        let favicon = snapshot.favicon_data_url.take();
                        let changed = apply_snapshot(panel, snapshot);
                        if let Some(image) = favicon {
                            self.accept_browser_favicon(image,cx);
                        }
                        if update_address {
                            self.sync_browser_address_input(window, cx);
                        }
                        if changed {
                            cx.notify();
                        }
                    }
                }
            }
            self.poll_host_browser(cx);
        }
    }
    pub(super) fn refresh_tab_favicon(&mut self, id:&str) {
        if let Some(page) = self.host_browsers.live.pages.get_mut(id) {
            page.sync_icon_policy(&self.side_panel_state.browser);
            page.web.refresh_favicon();
        }
    }

    fn poll_host_browser(&mut self, cx: &mut Context<Self>) {
        if !self.host_browsers.poll_pending {
            self.host_browsers.poll_pending = true;
            let timer = cx
                .background_executor()
                .timer(std::time::Duration::from_millis(160));
            cx.spawn(async move |this, cx| {
                timer.await;
                let _ = this.update(cx, |shell, cx| {
                    shell.host_browsers.poll_pending = false;
                    cx.notify();
                });
            })
            .detach();
        }
    }
}

fn apply_snapshot(panel: &mut HostBrowserPanelState, state: HostBrowserWebState) -> bool {
    let Some(tab) = panel.active_tab_mut() else {
        return false;
    };
    let before = tab.clone();
    tab.url = state.url.clone();
    if !state.title.is_empty() {
        tab.title = state.title;
    }
    tab.loading = state.is_loading;
    tab.can_go_back = state.can_go_back;
    tab.can_go_forward = state.can_go_forward;
    let changed = *tab != before;
    panel.url = state.url;
    panel.loading = state.is_loading;
    changed
}

// WebKit retains its last error between polls. Closing the message should
// not make it reappear, but a later failure with the same text must show.
fn report_browser_error(
    panel: &mut HostBrowserPanelState,
    previous: &mut Option<String>,
    next: Option<String>,
) -> bool {
    if *previous == next {
        return false;
    }
    *previous = next;
    if let Some(error) = previous.as_ref() {
        panel.status_notice = Some(error.clone());
        return true;
    }
    false
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn browser_dismissed_error_stays_hidden_until_another_failure() {
    let mut panel = HostBrowserPanelState::default();
    let mut previous = None;
    let failed = Some("Page failed to load".to_string());
    assert!(report_browser_error(&mut panel, &mut previous, failed.clone()));
    panel.status_notice = None;
    assert!(!report_browser_error(&mut panel, &mut previous, failed.clone()));
    assert!(panel.status_notice.is_none());
    assert!(!report_browser_error(&mut panel, &mut previous, None));
    assert!(report_browser_error(&mut panel, &mut previous, failed.clone()));
    assert_eq!(panel.status_notice, failed);
}
