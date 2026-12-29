use super::*;
use gpui_kit::test::TestWindowExt;

#[derive(Default)]
struct Fixture {
    panel: HostBrowserPanelState,
    actions: Vec<SidePanelAction>,
}
impl Render for Fixture {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.weak_entity();
        // Do not open a page, edit persisted bookmarks or contact a server.
        let dispatch: SidePanelDispatcher = Rc::new(move |action, _, cx| {
            let _ = weak.update(cx, |view, cx| {
                if matches!(action, SidePanelAction::BrowserToggleBookmarks) {
                    view.panel.bookmarks_open = !view.panel.bookmarks_open;
                }
                view.actions.push(action);
                cx.notify();
            });
        });
        let addr = UiInputRegistry::ensure("keyboard-fixture-address", "", "", w, cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(super::super::render_host_browser_panel(
                &NetcattyTokens::midnight(),
                &self.panel,
                &addr,
                w.viewport_size().width.as_f32(),
                dispatch,
                w,
                cx,
            ))
    }
}

fn fixture(app: &mut TestAppContext, drawer: bool) -> (Entity<Fixture>, &mut VisualTestContext) {
    app.update(|cx| {
        gpui_kit::init(cx);
        UiInputRegistry::init(cx);
    });
    let (view, ui) = app.add_window_view(|_, _| {
        let mut view = Fixture::default();
        view.panel.route = BrowserRouteStatus::Connected;
        view.panel.bookmarks_open = drawer;
        view.panel.bookmarks = (0..16)
            .map(|i| BrowserBookmark {
                id: format!("b{i}"),
                title: format!("Page {i}"),
                url: format!("https://example.invalid/{i}"),
                glyph: String::new(),
                color: "#247969".into(),
                custom_image: None,
                site_icon_data_url: None,
                site_icon_glyph: None,
                site_icon_color: None,
            })
            .collect();
        view
    });
    ui.simulate_resize(size(px(if drawer { 760. } else { 380. }), px(390.)));
    ui.update(|w, cx| {
        w.render_frame(cx);
        w.render_frame(cx);
    });
    (view, ui)
}

fn click(ui: &mut VisualTestContext, id: &'static str) {
    let pos = ui
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"))
        .center();
    ui.simulate_click(pos, Modifiers::default());
    ui.update(|w, cx| w.render_frame(cx));
}
fn press(ui: &mut VisualTestContext, key: &str) {
    ui.update(|w, cx| w.press(key, cx));
    ui.run_until_parked();
}

fn open(i: usize) -> SidePanelAction {
    SidePanelAction::BrowserOpenBookmark(format!("https://example.invalid/{i}"))
}

#[::core::prelude::v1::test]
fn browser_bookmark_drawer_replaces_only_a_cramped_start_page() {
    let mut app = TestAppContext::single();
    let (view, ui) = fixture(&mut app, true);
    for width in [420., 660., 659.] {
        ui.simulate_resize(size(px(width), px(390.)));
        ui.update(|w, cx| w.render_frame(cx));
        let page = ui.debug_bounds("host-browser-panel").unwrap();
        assert_eq!(page.size.width, px(if width == 660. { 280. } else { 0. }));
        assert_eq!(ui.debug_bounds("hb-speeddial-b0").is_some(), width == 660.);
        assert!(ui.debug_bounds("hb-drawer-open-b0").is_some());
    }
    ui.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.panel.bookmarks.clear();
            cx.notify();
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("hb-add-app-toggle").is_none());
    click(ui, "hb-bookmarks-close");
    assert!(ui.debug_bounds("hb-add-app-toggle").is_some());
    assert_eq!(
        ui.debug_bounds("host-browser-panel").unwrap().size.width,
        px(659.)
    );
}

#[::core::prelude::v1::test]
fn browser_bookmark_keyboard_grid_reveals_virtual_rows_and_reverses() {
    let mut app = TestAppContext::single();
    let (view, ui) = fixture(&mut app, false);
    click(ui, "hb-speeddial-b0");
    assert!(ui.debug_bounds("hb-speeddial-b15").is_none());
    for _ in 0..15 {
        press(ui, "tab");
    }
    assert!(ui.debug_bounds("hb-speeddial-b15").unwrap().center().y < px(390.));
    press(ui, "enter");
    press(ui, "shift-tab");
    press(ui, "space");
    assert_eq!(
        ui.read(|cx| view.read(cx).actions.clone()),
        [open(0), open(15), open(14)]
    );
}

#[::core::prelude::v1::test]
fn browser_bookmark_keyboard_drawer_keeps_open_edit_delete_and_close_separate() {
    let mut app = TestAppContext::single();
    let (view, ui) = fixture(&mut app, true);
    click(ui, "hb-drawer-icon-b0");
    assert!(ui.read(|cx| view.read(cx).actions.is_empty()));
    click(ui, "hb-drawer-open-b0");
    for key in [
        "tab",
        "enter",
        "tab",
        "space",
        "tab",
        "enter",
        "shift-tab",
        "shift-tab",
        "shift-tab",
        "shift-tab",
        "space",
    ] {
        press(ui, key);
    }
    assert_eq!(
        ui.read(|cx| view.read(cx).actions.clone()),
        [
            open(0),
            SidePanelAction::BrowserEditBookmark("b0".into()),
            SidePanelAction::BrowserRemoveBookmark("b0".into()),
            open(1),
            SidePanelAction::BrowserToggleBookmarks
        ]
    );
    assert!(!ui.read(|cx| view.read(cx).panel.bookmarks_open));
    assert!(ui.debug_bounds("hb-bookmarks-close").is_none());
}
