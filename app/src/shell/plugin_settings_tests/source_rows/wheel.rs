//! Exercise a result wider and taller than the viewport in the unmodified SQLite sample.
use super::*;

pub(super) fn replay(
    ui: &mut VisualTestContext,
    view: &str,
    editor: &gpui_kit::Entity<TextareaState>,
) {
    let fields = (1..=24)
        .map(|col| format!("'c{col:02}-' || i AS c{col:02}"))
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!("WITH RECURSIVE nums(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM nums WHERE i<120) SELECT {fields} FROM nums");
    let center = ui.read(|cx| editor.read(cx).input_bounds().center());
    ui.simulate_click(center, Modifiers::default());
    ui.update(|w, cx| {
        editor.update(cx, |s, cx| {
            assert!(s.focus_handle(cx).is_focused(w));
            let len = s.value().encode_utf16().count();
            s.replace_text_in_range(Some(0..len), &sql, w, cx);
        })
    });
    until(ui, view, |g, _| g.query.as_deref() == Some(sql.as_str()));
    click(ui, "plugin-button-Cmd/Ctrl + Enter");
    until(ui, view, |g, _| {
        g.marker.is_some() && g.data.len() > 4 && g.has("c01-1")
    });
    let start = grid(ui, view);
    let position = at(ui, &start, 3, 1);
    eprintln!(
        "wheel start {position:?} {:?} {:?}",
        start.data.first(),
        start.data.last()
    );
    assert!(!start.has("c24-1") && !start.has("c01-120"));
    for (dx, dy, target) in [
        (-50000., 0., "c24-1"),
        (-50000., -12000., "c24-120"),
        (12000., -50000., "c01-120"),
        (50000., 50000., "c01-1"),
        (-50000., -30000., "c24-120"),
        (30000., 50000., "c01-1"),
    ] {
        eprintln!("wheel ({dx}, {dy}) -> {target}");
        ui.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
            ..Default::default()
        });
        until(ui, view, |g, _| g.has(target));
        let g = grid(ui, view);
        eprintln!("wheel {:?} {:?}", g.data.first(), g.data.last());
        for corner in ["c01-1", "c24-1", "c24-120", "c01-120"] {
            assert_eq!(g.has(corner), corner == target, "{corner} for ({dx},{dy})");
        }
    }
}

// The read-only query result has no row-select callback. Test the same
// gutter on the editable table after returning from row 500 instead.
pub(super) fn row_selection(ui: &mut VisualTestContext, view: &str) {
    let selected = "Bulk Edit (1)";
    let g = grid(ui, view);
    let position = marker(ui, &g, 3);
    assert!(!g.has(selected));
    ui.simulate_click(position, Modifiers::default());
    until(ui, view, |g, _| g.has(selected));
    let keystroke = gpui_kit::Keystroke::parse("space").unwrap();
    for is_held in [false, true, true] {
        ui.simulate_event(gpui_kit::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held,
            prefer_character_input: false,
        });
        let start = std::time::Instant::now();
        until(ui, view, |g, _| {
            assert!(g.has(selected), "Space toggled on press or repeat");
            start.elapsed() >= std::time::Duration::from_millis(100)
        });
    }
    ui.simulate_event(gpui_kit::KeyUpEvent { keystroke });
    until(ui, view, |g, _| !g.has(selected));
    eprintln!("Gutter selection after scrolling: click selected one, Space press and two repeats kept one, release cleared selection");
}
