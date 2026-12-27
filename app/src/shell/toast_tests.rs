use super::ui_test_support::{click, window};
use super::*;
use crate::chrome::overlays::ToastKind;
use gpui_kit::test::TestWindowExt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

#[::core::prelude::v1::test]
fn operation_notices_fit_their_text_and_close_independently() {
    let profile = tempfile::tempdir().unwrap();
    let (app, _, mut ui) = window(profile.path());
    let hub = ToastHub::global();
    let clicks = Arc::new(AtomicUsize::new(0));
    let action = {
        let clicks = clicks.clone();
        Arc::new(move || {
            clicks.fetch_add(1, Ordering::SeqCst);
        })
    };
    let short = hub.push(
        ToastKind::Success,
        "Saved",
        None,
        Some(0),
        Some("Open".into()),
        Some(action.clone()),
    );
    let short_id = Box::leak(format!("toast-item-{}", short.id).into_boxed_str());
    let short_close = Box::leak(format!("toast-close-{}", short.id).into_boxed_str());
    ui.run_until_parked();
    ui.cx
        .background_executor
        .advance_clock(Duration::from_millis(201));
    ui.update(|w, cx| w.render_frame(cx));
    let compact = ui.debug_bounds(short_id).unwrap();
    assert!(
        compact.size.width > px(50.) && compact.size.width < px(384.),
        "{compact:?}"
    );
    click(&mut ui, short_close);
    assert_eq!(clicks.load(Ordering::SeqCst), 0);
    assert!(ui.debug_bounds(short_id).is_none());

    let long = hub.push(
        ToastKind::Info,
        "A longer notification message. ".repeat(18),
        None,
        Some(0),
        Some("Show details".into()),
        Some(action),
    );
    let long_id = Box::leak(format!("toast-item-{}", long.id).into_boxed_str());
    ui.run_until_parked();
    ui.cx
        .background_executor
        .advance_clock(Duration::from_millis(201));
    ui.update(|w, cx| w.render_frame(cx));
    let wide = ui.debug_bounds(long_id).unwrap();
    assert!(
        wide.size.width >= compact.size.width && wide.size.width <= px(384.),
        "{wide:?}"
    );
    assert!(wide.size.height > compact.size.height);
    click(&mut ui, long_id);
    assert_eq!(clicks.load(Ordering::SeqCst), 1);
    assert!(ui.debug_bounds(long_id).is_none());

    let timed = hub.push(
        ToastKind::Warning,
        "Temporary",
        None,
        Some(1200),
        None,
        None,
    );
    let keep = hub.push(ToastKind::Info, "Keep open", None, Some(0), None, None);
    ui.run_until_parked();
    ui.cx
        .background_executor
        .advance_clock(Duration::from_millis(500));
    ui.run_until_parked();
    assert!(hub.snapshot().iter().any(|t| t.id == timed.id));
    ui.cx
        .background_executor
        .advance_clock(Duration::from_millis(701));
    ui.run_until_parked();
    assert!(!hub.snapshot().iter().any(|t| t.id == timed.id));
    assert!(hub.snapshot().iter().any(|t| t.id == keep.id));
    app.quit();
}

#[::core::prelude::v1::test]
fn stacked_notices_reserve_only_the_electron_card_height() {
    let profile = tempfile::tempdir().unwrap();
    let (app, _, mut ui) = window(profile.path());
    let hub = ToastHub::global();
    let clicks = Arc::new(AtomicUsize::new(0));
    let count = clicks.clone();
    let rows = [
        hub.push(ToastKind::Success, "Saved", None, Some(0), None, None),
        hub.push(
            ToastKind::Info,
            "Ready",
            Some("Upload".into()),
            Some(0),
            None,
            None,
        ),
        hub.push(
            ToastKind::Warning,
            "Retry",
            Some("Network".into()),
            Some(0),
            Some("Open".into()),
            Some(Arc::new(move || {
                count.fetch_add(1, Ordering::SeqCst);
            })),
        ),
        hub.push(ToastKind::Error, "Last", None, Some(0), None, None),
    ];
    ui.run_until_parked();
    ui.cx
        .background_executor
        .advance_clock(Duration::from_millis(201));
    ui.update(|w, cx| w.render_frame(cx));
    let bounds = rows.each_ref().map(|row| {
        let selector = Box::leak(format!("toast-item-{}", row.id).into_boxed_str());
        ui.debug_bounds(selector).unwrap()
    });
    let size = ui.update(|w, _| w.viewport_size());
    // Measured with ToastProvider and Tailwind at 1x. The close button
    // sets the minimum height, text-sm uses 20px and text-xs uses 16px.
    assert_eq!(
        bounds.map(|b| b.size.height),
        [px(48.), px(66.), px(86.), px(48.)],
        "{bounds:?}"
    );
    assert_eq!(size.height - bounds[3].bottom(), px(16.));
    for pair in bounds.windows(2) {
        assert_eq!(pair[1].top() - pair[0].bottom(), px(8.));
        assert_eq!(pair[1].left(), pair[0].left());
    }
    let close = Box::leak(format!("toast-close-{}", rows[2].id).into_boxed_str());
    assert_eq!(ui.debug_bounds(close).unwrap().size.height, px(22.));
    click(&mut ui, close);
    assert_eq!(clicks.load(Ordering::SeqCst), 0);
    assert_eq!(hub.snapshot().len(), 3);
    app.quit();
}

#[derive(Default)]
struct DropSurface(usize);

impl Render for DropSurface {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .relative()
            .child(
                div()
                    .size_full()
                    .on_drop(cx.listener(|this, files: &ExternalPaths, _, _| {
                        this.0 += files.0.len();
                    })),
            )
            .child(crate::chrome::overlays::render_toast_stack(
                &crate::theme::NetcattyTokens::midnight(),
                &ToastHub::global().snapshot(),
                |_: &mut Self, _, _, _| {},
                cx,
            ))
    }
}

#[::core::prelude::v1::test]
fn file_drops_reach_exposed_pixels_and_gaps_but_not_notice_cards() {
    let mut app = TestAppContext::single();
    app.update(|cx| gpui_kit::init(cx));
    let hub = ToastHub::global();
    let first = hub.push(
        ToastKind::Info,
        "First",
        Some("Upload".into()),
        Some(0),
        None,
        None,
    );
    hub.push(
        ToastKind::Success,
        "Second",
        Some("Upload".into()),
        Some(0),
        None,
        None,
    );
    let (view, ui) = app.add_window_view(|_, _| DropSurface::default());
    ui.simulate_resize(size(px(640.), px(480.)));
    ui.update(|w, cx| w.render_frame(cx));
    ui.cx
        .background_executor
        .advance_clock(Duration::from_millis(201));
    ui.update(|w, cx| w.render_frame(cx));
    let row = ui
        .debug_bounds(Box::leak(
            format!("toast-item-{}", first.id).into_boxed_str(),
        ))
        .unwrap();
    // Two 66px cards, an 8px gap and 16px bottom inset.
    for (y, expected) in [(322., 1), (346., 1), (394., 2), (420., 2)] {
        let position = point(row.center().x, px(y));
        ui.simulate_event(FileDropEvent::Entered {
            position,
            paths: ExternalPaths(vec!["example.txt".into()].into()),
        });
        ui.simulate_event(FileDropEvent::Pending { position });
        ui.simulate_event(FileDropEvent::Submit { position });
        ui.simulate_event(FileDropEvent::Ended);
        ui.run_until_parked();
        assert_eq!(ui.read(|cx| view.read(cx).0), expected, "y={y} {row:?}");
    }
    app.quit();
}
