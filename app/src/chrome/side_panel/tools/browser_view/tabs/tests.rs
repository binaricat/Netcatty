use super::*;
use crate::chrome::side_panel::state::SidePanelState;
use gpui_kit::test::TestWindowExt;

#[derive(Default)]
struct Browser(SidePanelState);
impl Render for Browser {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.weak_entity();
        let dispatch: SidePanelDispatcher = Rc::new(move |action, _, cx| {
            let _ = weak.update(cx, |view, cx| {
                view.0.apply(action);
                cx.notify()
            });
        });
        render(
            &self.0.browser,
            &NetcattyTokens::midnight(),
            w.viewport_size().width.as_f32(),
            dispatch,
            w,
            cx,
        )
    }
}

fn frame(ui: &mut VisualTestContext) {
    ui.run_until_parked();
    ui.update(|w, cx| {
        w.render_frame(cx);
        w.render_frame(cx)
    });
}

fn rect(ui: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    ui.debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"))
}

fn click(ui: &mut VisualTestContext, selector: &'static str) {
    let at = rect(ui, selector).center();
    ui.simulate_click(at, Modifiers::default());
    frame(ui);
}

fn fixture(app: &mut TestAppContext) -> (Entity<Browser>, &mut VisualTestContext) {
    app.update(|cx| gpui_kit::init(cx));
    let (view, ui) = app.add_window_view(|_, _| {
        let mut view = Browser::default();
        let browser = &mut view.0.browser;
        browser.route = BrowserRouteStatus::Connected;
        let template = browser.tabs.remove(0);
        for index in 0..7 {
            let mut tab = template.clone();
            tab.id = index.to_string();
            tab.title = format!("Page {index}");
            tab.url = format!("https://test.invalid/{index}");
            browser.tabs.push(tab);
        }
        browser.active_tab_id = "0".into();
        view
    });
    ui.simulate_resize(size(px(380.), px(160.)));
    frame(ui);
    (view, ui)
}

#[::core::prelude::v1::test]
fn browser_tab_strip_scroll_reaches_last_page_and_leaves_add_button_fixed() {
    let mut app = TestAppContext::single();
    let (view, ui) = fixture(&mut app);
    let strip = rect(ui, "hb-tab-strip");
    let plus = rect(ui, "hb-new-tab");
    assert_eq!(strip.size.width, px(338.));
    assert_eq!(rect(ui, "hb-tab-0").size.width, px(90.));
    let position = strip.center();
    ui.simulate_event(MouseMoveEvent {
        position,
        ..Default::default()
    });
    ui.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(-500.), px(0.))),
        ..Default::default()
    });
    frame(ui);
    ui.update(|_, cx| view.update(cx, |_, cx| cx.notify()));
    frame(ui);
    let last = rect(ui, "hb-tab-6");
    assert!(
        last.right() <= strip.right() && last.left() >= strip.left(),
        "{last:?} / {strip:?}"
    );
    assert_eq!(rect(ui, "hb-new-tab"), plus);
    click(ui, "hb-tab-6");
    assert_eq!(
        ui.read(|cx| view.read(cx).0.browser.active_tab_id.clone()),
        "6"
    );
    click(ui, "hb-new-tab");
    assert_eq!(rect(ui, "hb-new-tab"), plus);
    let key = ui.read(|cx| format!("hb-tab-{}", view.read(cx).0.browser.active_tab_id));
    let key = Box::leak(key.into_boxed_str());
    let added = rect(ui, key);
    assert!(
        added.right() <= strip.right() && added.left() >= strip.left(),
        "{added:?} / {strip:?}"
    );
    ui.simulate_keystrokes("space");
    frame(ui);
    assert_eq!(ui.read(|cx| view.read(cx).0.browser.tabs.len()), 9);
}

#[::core::prelude::v1::test]
fn browser_tab_strip_keyboard_and_inactive_close_keep_selection() {
    let mut app = TestAppContext::single();
    let (view, ui) = fixture(&mut app);
    click(ui, "hb-tab-close-1");
    assert_eq!(
        ui.read(|cx| view.read(cx).0.browser.active_tab_id.clone()),
        "0"
    );
    click(ui, "hb-tab-2");
    ui.simulate_keystrokes("tab");
    frame(ui);
    ui.simulate_keystrokes("enter");
    frame(ui);
    let state = ui.read(|cx| view.read(cx).0.browser.clone());
    assert_eq!(state.active_tab_id, "3");
    assert_eq!(state.tabs.len(), 5);
    assert!(state.tabs.iter().all(|tab| tab.id != "2"));
}

#[::core::prelude::v1::test]
fn browser_tab_strip_drag_scrolls_to_overflow_and_inserts_before_target() {
    let mut app = TestAppContext::single();
    let (view, ui) = fixture(&mut app);
    let start = rect(ui, "hb-tab-1").center();
    let strip = rect(ui, "hb-tab-strip");
    let edge = point(strip.right() - px(4.), start.y);
    ui.simulate_event(MouseMoveEvent {
        position: start,
        ..Default::default()
    });
    ui.simulate_event(MouseDownEvent {
        position: start,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    let drag = |ui: &mut VisualTestContext, position: Point<Pixels>| {
        ui.simulate_event(MouseMoveEvent {
            position,
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
    };
    drag(ui, start + point(px(8.), px(0.)));
    drag(ui, edge);
    for _ in 0..40 {
        ui.update(|w, cx| {
            w.simulate_next_frame(cx);
            w.render_frame(cx);
        });
    }
    let target = rect(ui, "hb-tab-6");
    assert!(strip.contains(&target.center()), "{target:?}");
    drag(ui, target.center());
    ui.simulate_event(MouseUpEvent {
        position: target.center(),
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    frame(ui);
    let order = ui.read(|cx| {
        view.read(cx)
            .0
            .browser
            .tabs
            .iter()
            .map(|tab| tab.id.clone())
            .collect::<Vec<_>>()
    });
    assert_eq!(order, ["0", "2", "3", "4", "5", "1", "6"]);
}

#[::core::prelude::v1::test]
fn browser_tab_strip_gutter_reaches_the_end_and_collapses_when_tabs_fit() {
    let mut app = TestAppContext::single();
    let (_, ui) = fixture(&mut app);
    let strip = rect(ui, "hb-tab-strip");
    assert_eq!(rect(ui, "hb-new-tab").top(), strip.top() + px(5.));
    let m = Modifiers::default();
    let start = point(strip.left() + px(10.), strip.bottom() + px(5.));
    let end = point(strip.right() - px(1.), start.y);
    ui.simulate_mouse_move(start, None, m);
    ui.simulate_mouse_down(start, MouseButton::Left, m);
    ui.simulate_mouse_move(end, MouseButton::Left, m);
    ui.simulate_mouse_up(end, MouseButton::Left, m);
    frame(ui);
    assert_eq!(rect(ui, "hb-tab-6").right(), strip.right());
    ui.simulate_resize(size(px(760.), px(160.)));
    frame(ui);
    assert_eq!(rect(ui, "hb-new-tab").top(), rect(ui, "hb-tab-strip").top());
}

#[::core::prelude::v1::test]
fn sidepanel_188_tab_strip_loading_spinner_swaps_icon_and_enter_space_activates_tab() {
    let mut app = TestAppContext::single();
    let (view, ui) = fixture(&mut app);

    // Non-loading tab renders site icon slot; loading tab swaps to animated spinner slot of equal 14x14 size.
    assert!(ui.debug_bounds("hb-tab-icon-0").is_some());
    assert!(ui.debug_bounds("hb-tab-loading-0").is_none());
    let icon_size = rect(ui, "hb-tab-icon-0").size;

    ui.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.0.browser.tabs[0].loading = true;
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("hb-tab-icon-0").is_none());
    assert_eq!(rect(ui, "hb-tab-loading-0").size, icon_size);

    ui.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.0.browser.tabs[0].loading = false;
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("hb-tab-icon-0").is_some());
    assert!(ui.debug_bounds("hb-tab-loading-0").is_none());

    // Enter / Space on focused tab activates it without needing a click.
    click(ui, "hb-tab-2");
    assert_eq!(ui.read(|cx| view.read(cx).0.browser.active_tab_id.clone()), "2");
    ui.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.0.browser.active_tab_id = "0".into();
            cx.notify();
        });
    });
    frame(ui);
    ui.simulate_keystrokes("enter");
    frame(ui);
    assert_eq!(ui.read(|cx| view.read(cx).0.browser.active_tab_id.clone()), "2");
}

