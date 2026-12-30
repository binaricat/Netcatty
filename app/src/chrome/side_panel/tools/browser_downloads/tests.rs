use super::*;
use crate::chrome::side_panel::state::SidePanelState;
use gpui_kit::test::TestWindowExt;

struct DownloadWindow {
    state: SidePanelState,
    tokens: NetcattyTokens,
    chosen: Option<(&'static str, String)>,
}
impl Render for DownloadWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let owner = cx.weak_entity();
        let dispatch: SidePanelDispatcher = std::rc::Rc::new(move |action, _, cx| {
            let _ = owner.update(cx, |view, cx| {
                if let SidePanelAction::BrowserDownloadCommand(cmd, id) = &action {
                    view.chosen = Some((*cmd, id.clone()));
                    view.state.browser.download_menu = None;
                }
                view.state.apply(action);
                cx.notify();
            });
        });
        div().size_full().relative().child(panel(
            &self.state.browser,
            &self.tokens,
            dispatch,
            window,
            cx,
        ))
    }
}
#[::core::prelude::v1::test]
fn download_file_actions_float_over_rows_without_shifting_them() {
    let test = TestAppContext::single();
    let (handle, view) = test.update(|cx| {
        gpui_kit::init(cx);
        let appearance = crate::theme::init_appearance(cx);
        let tokens = appearance.read(cx).tokens();
        let mut state = SidePanelState::default();
        for id in ["first", "next"] {
            state.browser.downloads.push(BrowserDownload {
                id: id.into(),
                filename: format!("{id}.pdf"),
                save_path: format!("/{id}.pdf").into(),
                status: "completed".into(),
                received: 32,
                total: 32,
                missing: false,
            });
        }
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| DownloadWindow {
                state,
                tokens,
                chosen: None,
            })
        })
        .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &test);
    let click = |ui: &mut VisualTestContext, id: &'static str| {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        let at = ui
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"))
            .center();
        ui.simulate_click(at, Modifiers::default());
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    };
    ui.update(|w, cx| w.render_frame(cx));
    let row = ui.debug_bounds("hb-dl-more-next").unwrap();
    click(&mut ui, "hb-dl-more-first");
    assert_eq!(
        ui.debug_bounds("hb-download-file-actions")
            .unwrap()
            .size
            .width,
        px(160.)
    );
    assert_eq!(ui.debug_bounds("hb-dl-more-next"), Some(row));
    click(&mut ui, "hb-dl-more-first");
    assert!(ui.debug_bounds("hb-download-file-actions").is_none());
    click(&mut ui, "hb-dl-more-first");
    click(&mut ui, "hb-dl-item-save-as-first");
    assert_eq!(
        ui.read(|cx| view.read(cx).chosen.clone()),
        Some(("save-as", "first".into()))
    );
    assert!(ui.debug_bounds("hb-download-file-actions").is_none());
}

#[::core::prelude::v1::test]
fn download_sizes_round_half_units_like_browser_to_fixed() {
    assert_eq!(bytes(0), "0 B");
    assert_eq!(bytes(1023), "1023 B");
    assert_eq!(bytes(1024), "1.0 KB");
    assert_eq!(bytes(1280), "1.3 KB");
    assert_eq!(bytes(1310720), "1.3 MB");
    assert_eq!(bytes(4194304), "4.0 MB");
    assert_eq!(bytes(1 << 40), "1024.0 GB");
}

fn choose(ui: &mut VisualTestContext, key: &'static str) {
    let at = ui
        .debug_bounds(key)
        .unwrap_or_else(|| panic!("missing {key}"))
        .center();
    ui.simulate_click(at, Modifiers::default());
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}

#[::core::prelude::v1::test]
fn download_browser_dimensions_clear_and_status_actions() {
    let mut test = TestAppContext::single();
    test.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    let (view, ui) = test.add_window_view(|_, _| DownloadWindow {
        state: SidePanelState::default(),
        tokens: NetcattyTokens::midnight(),
        chosen: None,
    });
    ui.simulate_resize(size(px(760.), px(900.)));
    ui.update(|w, cx| w.render_frame(cx));
    let near = |actual: Pixels, want: f32| {
        assert!(
            (actual - px(want)).abs() <= px(1.),
            "got {actual:?}, wanted {want}"
        )
    };
    let empty = ui.debug_bounds("hb-downloads-panel").unwrap();
    near(empty.origin.x, 372.);
    near(empty.origin.y, 68.);
    near(empty.size.height, 143.5);
    assert!(ui.debug_bounds("hb-dl-clear").is_none());
    ui.update(|w, cx| {
        view.update(cx, |view, cx| {
            for (id, status, missing) in [
                ("a", "progressing", false),
                ("b", "completed", false),
                ("c", "completed", true),
                ("d", "cancelled", false),
            ] {
                view.state.browser.downloads.push(BrowserDownload {
                    id: id.into(),
                    filename: format!("{id}.pdf"),
                    save_path: Default::default(),
                    status: status.into(),
                    received: 1310720,
                    total: 4194304,
                    missing,
                });
            }
            cx.notify();
        });
        w.render_frame(cx);
        w.render_frame(cx);
    });
    let panel = ui.debug_bounds("hb-downloads-panel").unwrap();
    near(panel.size.height, 318.5);
    near(
        ui.debug_bounds("hb-download-row-a").unwrap().size.height,
        58.5,
    );
    near(
        ui.debug_bounds("hb-download-row-b").unwrap().size.height,
        50.5,
    );
    near(
        ui.debug_bounds("hb-download-progress-a")
            .unwrap()
            .size
            .width,
        83.125,
    );
    let clear = ui.debug_bounds("hb-dl-clear").unwrap();
    near(clear.size.width, 370.);
    near(clear.size.height, 36.);
    near(clear.center().x, 562.);
    assert!(ui.debug_bounds("hb-download-reveal-b").is_some());
    assert!(ui.debug_bounds("hb-download-reveal-c").is_none());
    choose(ui, "hb-dl-more-c");
    assert!(ui.debug_bounds("hb-dl-item-open-c").is_none());
    assert!(ui.debug_bounds("hb-dl-item-save-as-c").is_none());
    assert!(ui.debug_bounds("hb-dl-item-reveal-c").is_none());
    choose(ui, "hb-dl-item-remove-c");
    assert_eq!(
        ui.read(|cx| view.read(cx).chosen.clone()),
        Some(("remove", "c".into()))
    );
    choose(ui, "hb-dl-more-a");
    assert!(ui.debug_bounds("hb-dl-item-remove-a").is_none());
    choose(ui, "hb-dl-item-cancel-a");
    assert_eq!(
        ui.read(|cx| view.read(cx).chosen.clone()),
        Some(("cancel", "a".into()))
    );
    choose(ui, "hb-dl-clear");
    assert_eq!(
        ui.read(|cx| view.read(cx).chosen.clone()),
        Some(("clear", String::new()))
    );
}

struct NarrowPanel {
    focus: FocusHandle,
    keys: Vec<String>,
    state: SidePanelState,
}
impl Render for NarrowPanel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.weak_entity();
        let dispatch: SidePanelDispatcher = std::rc::Rc::new(move |action, _, cx| {
            let _ = weak.update(cx, |s, cx| {
                s.state.apply(action);
                cx.notify()
            });
        });
        div()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(
                cx.listener(|s, ev: &KeyDownEvent, _, _| s.keys.push(ev.keystroke.key.to_string())),
            )
            .child(div().relative().w(px(300.)).h_full().when(
                self.state.browser.downloads_open,
                |outer| {
                    outer.child(panel(
                        &self.state.browser,
                        &NetcattyTokens::midnight(),
                        dispatch,
                        w,
                        cx,
                    ))
                },
            ))
    }
}

#[::core::prelude::v1::test]
fn download_escape_unwinds_child_then_parent_and_leaves_terminal_keys_alone() {
    let mut app = TestAppContext::single();
    app.update(|cx| gpui_kit::init(cx));
    let (view, ui) = app.add_window_view(|w, cx| {
        let focus = cx.focus_handle();
        focus.focus(w, cx);
        let mut state = SidePanelState::default();
        state.browser.downloads_open = true;
        state.browser.downloads.push(BrowserDownload {
            id: "a".into(),
            filename: "b".repeat(160),
            save_path: Default::default(),
            status: "completed".into(),
            received: 32,
            total: 32,
            missing: false,
        });
        NarrowPanel {
            focus,
            state,
            keys: Vec::new(),
        }
    });
    ui.simulate_resize(size(px(760.), px(600.)));
    ui.update(|w, cx| {
        w.render_frame(cx);
        w.render_frame(cx)
    });
    let bounds = ui.debug_bounds("hb-downloads-panel").unwrap();
    assert!(
        bounds.left() >= px(0.) && bounds.right() <= px(300.),
        "{bounds:?}"
    );
    // A terminal-side pointer press should also dismiss the popover.
    ui.simulate_click(point(px(650.), px(220.)), Modifiers::default());
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("hb-downloads-panel").is_none());
    ui.update(|w, cx| {
        view.update(cx, |s, cx| {
            s.state.apply(SidePanelAction::BrowserToggleDownloads);
            cx.notify();
        });
        w.render_frame(cx);
        w.render_frame(cx);
    });
    let trigger = ui.debug_bounds("hb-dl-more-a").unwrap();
    assert!(trigger.right() <= bounds.right());
    ui.simulate_keystrokes("x shift-escape");
    assert_eq!(ui.read(|cx| view.read(cx).keys.clone()), ["x", "escape"]);
    choose(ui, "hb-dl-more-a");
    assert!(ui.debug_bounds("hb-download-file-actions").is_some());
    ui.simulate_keystrokes("escape");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("hb-download-file-actions").is_none());
    assert!(ui.debug_bounds("hb-downloads-panel").is_some());
    ui.simulate_keystrokes("escape");
    ui.run_until_parked();
    ui.update(|w, cx| {
        w.render_frame(cx);
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("hb-downloads-panel").is_none());
    assert_eq!(ui.read(|cx| view.read(cx).keys.clone()), ["x", "escape"]);
    ui.update(|w, cx| view.read(cx).focus.clone().focus(w, cx));
    ui.simulate_keystrokes("escape");
    assert_eq!(
        ui.read(|cx| view.read(cx).keys.clone()),
        ["x", "escape", "escape"]
    );
}

#[::core::prelude::v1::test]
fn download_short_panel_scrolls_rows_and_keeps_finished_actions_visible() {
    let mut app = TestAppContext::single();
    app.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    let (view, ui) = app.add_window_view(|_, _| {
        let mut state = SidePanelState::default();
        for n in 0..24 {
            let status = match n {
                0 => "progressing",
                1 => "waiting",
                2 => "interrupted",
                _ => "completed",
            };
            state.browser.downloads.push(BrowserDownload {
                id: n.to_string(),
                filename: "large-file".repeat(32),
                save_path: Default::default(),
                status: status.into(),
                received: 1024 * 1024 * 1024,
                total: 0,
                missing: false,
            });
        }
        DownloadWindow {
            state,
            tokens: NetcattyTokens::midnight(),
            chosen: None,
        }
    });
    ui.simulate_resize(size(px(300.), px(320.)));
    let draw = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.update(|w, cx| {
            w.render_frame(cx);
            w.render_frame(cx);
        });
    };
    draw(ui);
    let panel = ui.debug_bounds("hb-downloads-panel").unwrap();
    let list = ui.debug_bounds("hb-download-rows").unwrap();
    let clear = ui.debug_bounds("hb-dl-clear").unwrap();
    assert!(panel.bottom() <= px(320.), "{panel:?}");
    assert!(clear.bottom() <= panel.bottom() && clear.top() >= list.bottom());
    assert!(ui.debug_bounds("hb-download-cancel-1").is_some());
    assert!(ui.debug_bounds("hb-download-reveal-2").is_none());
    let bar = ui.debug_bounds("hb-download-progress-0").unwrap();
    let row = ui.debug_bounds("hb-download-row-0").unwrap();
    // Row padding, file icon, three gaps and two 24px actions.
    assert!((bar.size.width - (row.size.width - px(104.)) * 0.2).abs() <= px(1.));
    assert!((row.size.height - px(58.5)).abs() <= px(1.));
    ui.simulate_mouse_move(list.center(), None, Modifiers::default());
    draw(ui);
    ui.simulate_event(ScrollEvent {
        position: list.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-1500.))),
        modifiers: Default::default(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Pointer,
    });
    draw(ui);
    assert_eq!(ui.debug_bounds("hb-dl-clear"), Some(clear));
    let last = ui.debug_bounds("hb-download-reveal-23").unwrap_or_else(|| {
        panic!(
            "Last action missing after scroll: {list:?}, first={:?}, middle={:?}",
            ui.debug_bounds("hb-download-row-0"),
            ui.debug_bounds("hb-download-row-6")
        )
    });
    assert!(list.contains(&last.center()), "{list:?} {last:?}");
    choose(ui, "hb-download-reveal-23");
    assert_eq!(
        ui.read(|cx| view.read(cx).chosen.clone()),
        Some(("reveal", "23".into()))
    );
    choose(ui, "hb-dl-clear");
    assert_eq!(
        ui.read(|cx| view.read(cx).chosen.clone()),
        Some(("clear", String::new()))
    );
}
