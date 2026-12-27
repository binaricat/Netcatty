use super::*;
use crate::chrome::side_panel::state::{BookmarkIconDraft, SiteIconEditor};
use gpui_kit::test::TestWindowExt;
use std::rc::Rc;

#[derive(Default)]
struct Fixture {
    browser: HostBrowserPanelState,
    events: Vec<SidePanelAction>,
}

impl Render for Fixture {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.weak_entity();
        let dispatch: SidePanelDispatcher = Rc::new(move |action, _, cx| {
            let _ = weak.update(cx, |panel, cx| {
                if let SidePanelAction::BrowserSiteMenu(menu) = &action {
                    panel.browser.site_icon_menu = menu.clone();
                }
                panel.events.push(action);
                cx.notify();
            });
        });
        let input = UiInputRegistry::ensure("site-fixture-address", "", "", w, cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(render_host_browser_panel(
                &NetcattyTokens::midnight(),
                &self.browser,
                &input,
                760.,
                dispatch,
                w,
                cx,
            ))
    }
}

fn click(ui: &mut VisualTestContext, selector: &'static str) {
    let pt = ui
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"))
        .center();
    ui.simulate_click(pt, Modifiers::default());
    ui.update(|w, cx| w.render_frame(cx));
}

#[::core::prelude::v1::test]
fn browser_site_icon_controls_skip_blank_tabs_and_isolate_bookmark_input() {
    let mut app = TestAppContext::single();
    app.update(|cx| {
        gpui_kit::init(cx);
        UiInputRegistry::init(cx);
    });
    let (view, ui) = app.add_window_view(|_, _| {
        let mut fixture = Fixture::default();
        let browser = &mut fixture.browser;
        browser.route = BrowserRouteStatus::Connected;
        browser.active_tab_id = "blank".into();
        browser.tabs[0].id = "blank".into();
        fixture
    });
    ui.simulate_resize(size(px(760.), px(900.)));
    ui.update(|w, cx| w.render_frame(cx));
    let pt = ui.debug_bounds("hb-tab-blank").unwrap().center();
    ui.simulate_event(MouseDownEvent {
        button: MouseButton::Right,
        position: pt,
        click_count: 1,
        ..Default::default()
    });
    ui.simulate_event(MouseUpEvent {
        button: MouseButton::Right,
        position: pt,
        click_count: 1,
        ..Default::default()
    });
    ui.update(|w, cx| {
        w.render_frame(cx);
        w.render_frame(cx)
    });
    click(ui, "hb-site-edit");
    click(ui, "hb-site-reset");
    ui.update(|w, cx| {
        view.update(cx, |v, cx| {
            assert_eq!(
                v.events,
                [SidePanelAction::BrowserSiteMenu(Some(("blank".into(), pt)))]
            );
            v.events.clear();
            let browser = &mut v.browser;
            browser.site_icon_menu = None;
            browser.tabs[0].url = "https://example.test/".into();
            browser.site_icon_editor = Some(SiteIconEditor {
                tab_id: "blank".into(),
                url: browser.tabs[0].url.clone(),
                saving: false,
                draft: BookmarkIconDraft {
                    mode: BookmarkIconChoice::Text,
                    ..Default::default()
                },
            });
            UiInputRegistry::ensure(BROWSER_BM_GLYPH_KEY, "B", "A", w, cx);
            UiInputRegistry::ensure(BROWSER_SITE_GLYPH_KEY, " ", "A", w, cx);
            cx.notify();
        });
        w.render_frame(cx);
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("hb-site-icon-website").is_none());
    assert!(ui.debug_bounds("hb-site-icon-glyph").is_some());
    assert_eq!(
        ui.debug_bounds("hb-site-dialog").unwrap().size.width,
        px(384.)
    );
    click(ui, "hb-site-save");
    ui.update(|w, cx| {
        assert!(view.read(cx).events.is_empty());
        UiInputRegistry::set_value(BROWSER_SITE_GLYPH_KEY, "D", w, cx);
        UiInputRegistry::focus(BROWSER_SITE_GLYPH_KEY, w, cx);
        view.update(cx, |_, cx| cx.notify());
        w.render_frame(cx);
        w.render_frame(cx);
    });
    ui.simulate_keystrokes("enter");
    click(ui, "hb-site-cancel");
    ui.update(|w, cx| {
        assert_eq!(
            view.read(cx).events,
            [
                SidePanelAction::BrowserSaveSiteIcon,
                SidePanelAction::BrowserCancelSiteIcon
            ]
        );
        assert_eq!(
            UiInputRegistry::value(w.window_handle().window_id(), BROWSER_BM_GLYPH_KEY, cx),
            "B"
        );
    });
}
