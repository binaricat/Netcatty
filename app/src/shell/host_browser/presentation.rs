use super::*;
use crate::chrome::side_panel::state::BrowserPageSnapshot;
use gpui_kit::{Bounds, Image, ImageFormat};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Presentation {
    Hidden,
    Covered,
    Live(Bounds<Pixels>),
}

pub(super) fn presentation(
    panel: &HostBrowserPanelState,
    visible: bool,
    modal: bool,
) -> Presentation {
    if !visible || panel.route != BrowserRouteStatus::Connected || panel.url.is_empty() {
        return Presentation::Hidden;
    }
    let Some(bounds) =
        (*panel.viewport_bounds.lock()).filter(|b| b.size.width > px(0.) && b.size.height > px(0.))
    else {
        return Presentation::Hidden;
    };
    if modal
        || panel.site_icon_menu.is_some()
        || panel.site_icon_editor.is_some()
        || panel.downloads_open
    {
        Presentation::Covered
    } else {
        Presentation::Live(bounds)
    }
}

pub(super) struct Capture {
    id: uuid::Uuid,
    tab: String,
    url: String,
}

impl Capture {
    fn matches(&self, panel: &HostBrowserPanelState) -> bool {
        self.tab == panel.active_tab_id && self.url == panel.url
    }
}

impl BrowserRuntime {
    pub(super) fn cancel_capture(&mut self) {
        if let Some(page) = self.capture.take().and_then(|req| self.pages.get(&req.tab)) {
            page.web.clear_snapshot();
        }
    }

    // Keep an existing capture when a menu transitions into its dialog, but
    // never reuse another page's pixels. Only a currently visible page can
    // be captured. Hidden, parked and locked pages discard both buffers.
    pub(super) fn present(
        &mut self,
        panel: &mut HostBrowserPanelState,
        mode: Presentation,
        cx: &mut Context<NetcattyShell>,
    ) {
        let covered = mode == Presentation::Covered;
        if !covered || self.capture.as_ref().is_some_and(|c| !c.matches(panel)) {
            self.cancel_capture();
        }
        if panel
            .page_snapshot
            .as_ref()
            .is_some_and(|p| !covered || p.tab_id != panel.active_tab_id || p.url != panel.url)
        {
            panel.page_snapshot = None;
            cx.notify();
        }
        if self
            .shown
            .as_ref()
            .is_some_and(|tab| tab != &panel.active_tab_id)
            || mode == Presentation::Hidden
        {
            self.hide();
            return;
        }
        if !covered {
            return;
        }
        let Some(tab) = self.shown.take() else {
            return;
        };
        let Some(page) = self.pages.get(&tab) else {
            return;
        };
        if page.url != panel.url {
            page.web.set_hidden(true);
            return;
        }
        if !page.web.snapshot_and_hide() {
            return;
        }
        let id = uuid::Uuid::new_v4();
        self.capture = Some(Capture {
            id,
            tab,
            url: panel.url.clone(),
        });
        cx.spawn(async move |shell, cx| {
            // Poll only while the matching one-shot WebKit capture is pending.
            for attempt in 0..90 {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(16))
                    .await;
                let pending = shell.update(cx, |shell, cx| {
                    let live = &mut shell.host_browsers.live;
                    let panel = &mut shell.side_panel_state.browser;
                    let Some(req) = live.capture.as_ref().filter(|r| r.id == id) else {
                        return false;
                    };
                    if shell.app_locked || !req.matches(panel) || live.shown.is_some() {
                        live.cancel_capture();
                        return false;
                    }
                    let Some(bytes) = live
                        .pages
                        .get(&req.tab)
                        .and_then(|p| p.web.take_snapshot_png())
                    else {
                        if attempt == 89 {
                            live.cancel_capture();
                        }
                        return true;
                    };
                    panel.page_snapshot = Some(BrowserPageSnapshot {
                        tab_id: req.tab.clone(),
                        url: req.url.clone(),
                        image: Arc::new(Image::from_bytes(ImageFormat::Png, bytes)),
                    });
                    live.capture = None;
                    cx.notify();
                    false
                });
                if !matches!(pending, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }
}

impl NetcattyShell {
    pub(in crate::shell) fn schedule_host_browser_layout(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let live = &self.host_browsers.live;
        let panel = &self.side_panel_state.browser;
        if live.pages.is_empty()
            && live.tunnel.is_none()
            && panel.page_snapshot.is_none()
            && !(self.side_panel_state.open
                && self.side_panel_state.has_tool(SidePanelTool::HostBrowser))
        {
            return;
        }
        *panel.viewport_bounds.lock() = None;
        let this = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            let _ = this.update(cx, |shell, cx| shell.sync_native_host_browser(window, cx));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn browser_presentation_separates_drawer_modal_and_hidden_frames() {
        let mut panel = HostBrowserPanelState::default();
        panel.route = BrowserRouteStatus::Connected;
        panel.url = "https://example.test".into();
        let mode = |p: &HostBrowserPanelState| presentation(p, true, false);
        assert_eq!(mode(&panel), Presentation::Hidden);
        let bounds = Bounds::new(point(px(3.), px(50.)), size(px(11.), px(300.)));
        *panel.viewport_bounds.lock() = Some(bounds);
        panel.bookmarks_open = true;
        assert_eq!(mode(&panel), Presentation::Live(bounds));
        assert_eq!(presentation(&panel, true, true), Presentation::Covered);
        panel.downloads_open = true;
        assert_eq!(mode(&panel), Presentation::Covered);
        assert_eq!(presentation(&panel, false, true), Presentation::Hidden);
        panel.route = BrowserRouteStatus::Disconnected;
        assert_eq!(mode(&panel), Presentation::Hidden);
        panel.route = BrowserRouteStatus::Connected;
        panel.viewport_bounds.lock().as_mut().unwrap().size.width = px(0.);
        assert_eq!(mode(&panel), Presentation::Hidden);
        let request = Capture {
            id: uuid::Uuid::new_v4(),
            tab: panel.active_tab_id.clone(),
            url: panel.url.clone(),
        };
        assert!(request.matches(&panel));
        panel.url.push('/');
        assert!(!request.matches(&panel));
        panel.url.pop();
        panel.active_tab_id.push('2');
        assert!(!request.matches(&panel));
    }
}
