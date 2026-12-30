use super::*;
use gpui_kit::test::TestWindowExt;

struct TestTimeline {
    unrecorded: bool,
    count: usize,
}

impl Render for TestTimeline {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let events = (0..self.count)
            .map(|id| TimelineEventItem {
                id: id.to_string(),
                kind: "connected".into(),
                summary: if id == 0 {
                    "Remote connection established through jump host ".repeat(3)
                } else {
                    "Done".into()
                },
                detail: None,
                outcome: None,
                action: None,
                time_label: "10:12:34".into(),
            })
            .collect();
        div()
            .w(px(320.))
            .h(px(400.))
            .flex()
            .flex_col()
            .child(DesktopTimelineList {
                log_id: "session".into(),
                ui: UiTokens::dark_midnight(),
                events: Rc::new(events),
                dispatch: Rc::new(|_, _, _| {}),
                bounded_max_h: self.unrecorded.then_some(360.),
            })
    }
}

#[::core::prelude::v1::test]
fn unrecorded_timeline_wraps_long_summaries_but_video_drawer_keeps_one_line() {
    for (unrecorded, count) in [(true, 2), (true, 12), (false, 2)] {
        let scheduler = Arc::new(test_scheduler::TestScheduler::new(
            test_scheduler::TestSchedulerConfig::with_seed(0),
        ));
        let mut app = TestAppContext::build_with_text_system(
            TestDispatcher::from_scheduler(scheduler),
            None,
            Arc::new(gpui_apple::AppleTextSystem::new()),
        );
        app.update(gpui_kit::init);
        let (_, ui) = app.add_window_view(|_, _| TestTimeline { unrecorded, count });
        ui.update(|window, cx| window.render_frame(cx));
        let long = ui.debug_bounds("log-event-0").unwrap();
        let short = ui.debug_bounds("log-event-1").unwrap_or_else(|| {
            panic!("missing second event, count={count}, unrecorded={unrecorded}, first={long:?}")
        });
        assert_eq!(long.size.height > short.size.height, unrecorded);
        assert!(long.bottom() <= short.top());
    }
}
