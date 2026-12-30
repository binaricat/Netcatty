use super::*;
use crate::chrome::side_panel::state::SidePanelState;
use gpui_kit::test::TestWindowExt;

fn fixture() -> HistoryPanelState {
    HistoryPanelState {
        scope: HistoryScope::Global,
        workspace: "fixture".into(),
        global_entries: vec![
            HistoryEntry {
                id: "long".into(),
                host_label: "Box A".into(),
                command: "echo one\necho two\necho three\necho four\necho five\necho six".into(),
                timestamp: Some(1700000000000),
            },
            HistoryEntry {
                id: "short".into(),
                host_label: "Box B".into(),
                command: "echo".into(),
                timestamp: None,
            },
        ],
        ..Default::default()
    }
}
#[::core::prelude::v1::test]
fn history_inline_preview_matches_chromium_nowrap_and_preserves_source() {
    for (text, preview) in [
        ("  echo   one\n echo two\t  ", "echo one echo two"),
        ("ls\r\npwd", "ls pwd"),
        ("a\u{a0} b", "a\u{a0} b"),
        ("一\n二", "一 二"),
        ("\t\n ", ""),
        ("x\u{c}y", "x\u{c}y"),
    ] {
        assert_eq!(history_inline_text(text), preview);
    }
    let state = fixture();
    let (rows, _) = history_results(&state, "one\necho", Messages::for_locale("en"));
    assert_eq!(rows.len(), 1);
    assert!(history_inline_text(&rows[0].command).starts_with("echo one echo two"));
    assert_eq!(rows[0].command.lines().count(), 6);
}

#[::core::prelude::v1::test]
fn history_filter_matches_literal_spaces_and_host_labels() {
    let state = fixture();
    for (query, count) in [
        ("  ", 2),
        ("\u{feff}", 2),
        ("\u{85}", 0),
        ("ECHO", 2),
        ("ECHO ", 1),
        (" echo", 0),
        ("Box B", 1),
    ] {
        let (rows, total) = history_results(&state, query, Messages::for_locale("zh-CN"));
        assert_eq!(rows.len(), count, "{query:?}");
        assert_eq!(total.as_deref(), Some("2 条"));
    }
}

#[derive(Default)]
struct Panel {
    parked: bool,
    state: SidePanelState,
    runs: Vec<String>,
    refreshes: usize,
}
impl Render for Panel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.parked {
            return div().size_full().into_any_element();
        }
        let owner = cx.weak_entity();
        let dispatch: SidePanelDispatcher = std::rc::Rc::new(move |action, _, cx| {
            let _ = owner.update(cx, |p, cx| {
                if let SidePanelAction::HistoryRunEntry(id) = &action {
                    p.runs.push(id.clone());
                }
                if matches!(&action, SidePanelAction::HistoryRefresh) {
                    p.refreshes += 1;
                }
                p.state.apply(action);
                cx.notify();
            });
        });
        render_history_panel(
            &NetcattyTokens::midnight(),
            &self.state.history,
            dispatch,
            w,
            cx,
        )
    }
}
fn click(ui: &mut VisualTestContext, key: &'static str) {
    let at = ui
        .debug_bounds(key)
        .unwrap_or_else(|| panic!("missing {key}"))
        .center();
    ui.simulate_click(at, Modifiers::default());
    ui.update(|w, cx| {
        w.render_frame(cx);
        w.render_frame(cx);
    });
}
fn key(ui: &mut VisualTestContext, key: &'static str) {
    let keystroke = Keystroke::parse(key).unwrap();
    ui.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    ui.simulate_event(KeyUpEvent { keystroke });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}
#[::core::prelude::v1::test]
fn history_row_activation_is_separate_from_running_commands() {
    let mut app = TestAppContext::single();
    app.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(Messages::for_locale("zh-CN"));
    });
    let (view, ui) = app.add_window_view(|_, _| {
        let mut p = Panel::default();
        p.state.history = fixture();
        p
    });
    ui.simulate_resize(size(px(380.), px(450.)));
    ui.update(|w, cx| w.render_frame(cx));
    let row = ui.debug_bounds("sp-history-entry-0").unwrap();
    let delete = ui.debug_bounds("sp-history-delete-0").unwrap();
    assert!(delete.right() <= px(380.) && delete.right() <= row.right(), "{row:?} {delete:?}");
    let edge = point(row.origin.x + px(3.), row.center().y);
    ui.simulate_click(edge, Modifiers::default());
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("sp-history-detail-0").is_some());
    click(ui, "sp-history-run-0");
    assert!(ui.debug_bounds("sp-history-detail-0").is_some());
    assert_eq!(ui.read(|cx| view.read(cx).runs.clone()), ["long"]);
    ui.update(|_, cx| view.update(cx, |p, _| p.runs.clear()));
    click(ui, "sp-history-select-0");
    assert!(ui.debug_bounds("sp-history-detail-0").is_none());
    click(ui, "sp-history-select-0");
    let detail = ui.debug_bounds("sp-history-detail-0").unwrap();
    assert!(detail.size.height <= px(102.), "{detail:?}");
    key(ui, "enter");
    assert!(ui.debug_bounds("sp-history-detail-0").is_none());
    key(ui, "space");
    assert!(ui.debug_bounds("sp-history-detail-0").is_some());
    click(ui, "sp-history-global");
    assert!(ui.debug_bounds("sp-history-detail-0").is_some());
    assert!(ui.read(|cx| view.read(cx).runs.is_empty()));
    click(ui, "sp-history-detail-run-0");
    assert_eq!(ui.read(|cx| view.read(cx).runs.clone()), ["long"]);
    click(ui, "sp-history-clear");
    click(ui, "sp-history-cancel-clear");
    assert_eq!(
        ui.read(|cx| view.read(cx).state.history.global_entries.len()),
        2
    );
    click(ui, "sp-history-clear");
    click(ui, "sp-history-confirm-clear");
    ui.read(|cx| {
        let history = &view.read(cx).state.history;
        assert!(history.global_entries.is_empty());
        assert!(history.selected_id.is_none());
        assert!(!history.confirm_clear);
    });
}

#[::core::prelude::v1::test]
fn history_details_use_local_seconds_and_hide_missing_timestamps() {
    use chrono::TimeZone;
    let timestamp = chrono::Local.with_ymd_and_hms(2026, 1, 3, 17, 3, 59).unwrap().timestamp_millis();
    for (locale, expected) in [
        ("zh-CN", "2026/1/3 17:03:59"),
        ("zh-TW", "2026/1/3\u{2009}下午5:03:59"),
        ("ar", "3\u{200f}/1\u{200f}/2026، 5:03:59 م"),
        ("ru", "03.01.2026, 17:03:59"),
        ("es", "3/1/2026, 17:03:59"),
        ("en", "1/3/2026, 5:03:59 PM"),
    ] {
        assert_eq!(history_time(Some(timestamp), locale).as_deref(), Some(expected));
    }
    assert_eq!(history_time(None, "en"), None);
    assert_eq!(history_time(Some(0), "en"), None);
}

#[::core::prelude::v1::test]
fn history_failed_refresh_keeps_cached_rows_and_offers_retry() {
    let mut app = TestAppContext::single();
    app.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(Messages::for_locale("en"));
    });
    let (view, ui) = app.add_window_view(|_, _| {
        let mut p = Panel::default();
        p.state.history = HistoryPanelState {
            session: Some("ssh".into()),
            supported: true,
            entries: fixture().global_entries,
            status_notice: Some("Failed to fetch".into()),
            ..Default::default()
        };
        p
    });
    ui.simulate_resize(size(px(380.), px(450.)));
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("sp-history-entry-0").is_some());
    click(ui, "sp-history-retry");
    assert_eq!(ui.read(|cx| view.read(cx).refreshes), 1);
    ui.update(|w, cx| {
        view.update(cx, |p, cx| {
            p.state.history.status_notice = None;
            p.state.history.loading = true;
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("sp-history-retry").is_none());
    assert!(ui.debug_bounds("sp-history-entry-0").is_some());
    click(ui, "sp-history-refresh");
    assert_eq!(ui.read(|cx| view.read(cx).refreshes), 1);
}

#[::core::prelude::v1::test]
fn history_run_focus_follows_the_command_when_entries_change() {
    let mut app = TestAppContext::single();
    app.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(Messages::for_locale("en"));
    });
    let (view, ui) = app.add_window_view(|_, _| {
        let mut p = Panel::default();
        p.state.history = fixture();
        p
    });
    ui.simulate_resize(size(px(380.), px(450.)));
    ui.update(|w, cx| w.render_frame(cx));
    click(ui, "sp-history-run-0");
    ui.update(|w, cx| {
        view.update(cx, |p, cx| {
            p.state.history.global_entries.swap(0, 1);
            cx.notify();
        });
        w.render_frame(cx);
    });
    key(ui, "enter");
    assert_eq!(ui.read(|cx| view.read(cx).runs.clone()), ["long", "long"]);
    ui.update(|w, cx| {
        view.update(cx, |p, cx| {
            p.state.history.global_entries.remove(1);
            cx.notify();
        });
        w.render_frame(cx);
    });
    key(ui, "enter");
    assert_eq!(ui.read(|cx| view.read(cx).runs.clone()), ["long", "long"]);
}

#[::core::prelude::v1::test]
fn history_expansion_reveals_detail_and_collapse_preserves_scroll() {
    let mut app = TestAppContext::single();
    app.update(gpui_kit::init);
    let (view, ui) = app.add_window_view(|_, _| {
        let mut p = Panel::default();
        p.state.history = fixture();
        let sample = p.state.history.global_entries[0].clone();
        p.state.history.global_entries = (0..40)
            .map(|i| HistoryEntry { id: format!("command-{i}"), ..sample.clone() })
            .collect();
        p
    });
    ui.simulate_resize(size(px(380.), px(300.)));
    ui.update(|w, cx| w.render_frame(cx));
    let before = ui.debug_bounds("sp-history-entry-4").unwrap();
    click(ui, "sp-history-select-4");
    ui.update(|w, cx| {
        w.simulate_next_frame(cx);
        w.render_frame(cx);
    });
    let detail = ui.debug_bounds("sp-history-detail-4").unwrap();
    let after = ui.debug_bounds("sp-history-entry-4").unwrap();
    assert!(detail.bottom() <= px(301.), "{detail:?}");
    assert!(after.top() < before.top());
    // Parking the tool drops its entire list, including the keyed element
    // state. A later mount should restore the exact partially visible row.
    for parked in [true, false] {
        ui.update(|w, cx| {
            view.update(cx, |p, cx| {
                p.parked = parked;
                cx.notify();
            });
            w.render_frame(cx);
            w.render_frame(cx);
        });
        assert_eq!(ui.debug_bounds("sp-history-detail-4").is_none(), parked);
    }
    assert_eq!(ui.debug_bounds("sp-history-entry-4").unwrap().top(), after.top());
    click(ui, "sp-history-select-4");
    assert!(ui.debug_bounds("sp-history-detail-4").is_none());
    assert_eq!(ui.debug_bounds("sp-history-entry-4").unwrap().top(), after.top());
}

#[::core::prelude::v1::test]
fn history_row_keyboard_focus_within_reveals_action_bar_sidepanel_359() {
    let mut app = TestAppContext::single();
    app.update(gpui_kit::init);
    let (_, ui) = app.add_window_view(|_, _| {
        let mut p = Panel::default();
        p.state.history = fixture();
        p
    });
    ui.simulate_resize(size(px(380.), px(450.)));
    ui.update(|w, cx| w.render_frame(cx));

    // Before keyboard focus, the focus-within marker is not active.
    assert!(ui.debug_bounds("sp-history-actions-focused-0").is_none());

    // Focusing row 0 via click/keyboard brings focus within HistoryRow and reveals actions.
    click(ui, "sp-history-entry-0");
    assert!(
        ui.debug_bounds("sp-history-actions-focused-0").is_some(),
        "keyboard focus-within on HistoryRow must reveal action bar (sidepanel-359)"
    );
}


#[::core::prelude::v1::test]
fn history_header_keeps_compact_scopes_and_search_controls_in_a_narrow_pane() {
    let mut app = TestAppContext::single();
    app.update(gpui_kit::init);
    let (_, ui) = app.add_window_view(|_, _| {
        let mut panel = Panel::default();
        panel.state.history = fixture();
        panel.state.history.host_label = "Long host name ".repeat(8);
        panel
    });
    for width in [420., 220.] {
        ui.simulate_resize(size(px(width), px(270.)));
        ui.update(|w, cx| w.render_frame(cx));
        let header = ui.debug_bounds("sp-history-search-bar").unwrap();
        let search = ui.debug_bounds("sp-history-search").unwrap();
        let clear = ui.debug_bounds("sp-history-clear").unwrap();
        let host = ui.debug_bounds("sp-history-host").unwrap();
        let global = ui.debug_bounds("sp-history-global").unwrap();
        assert_eq!(header.size.height, px(32.));
        assert_eq!(search.size.height, px(24.));
        assert_eq!(clear.size, size(px(24.), px(24.)));
        assert_eq!(clear.left() - search.right(), px(6.));
        assert_eq!(host.left(), px(12.));
        assert_eq!(global.left() - host.right(), px(2.));
        assert!(host.size.width <= px(144.));
        assert!(global.right() <= px(width - 68.), "{global:?}");
    }
}
