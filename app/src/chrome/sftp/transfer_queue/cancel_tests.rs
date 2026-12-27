use super::*;
use gpui_kit::test::TestWindowExt;

#[derive(Default)]
struct Queue {
    cancellations: usize,
    row_clicks: usize,
}

impl Render for Queue {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = NetcattyTokens::midnight();
        div()
            .id("transfer-parent")
            .size_full()
            .on_click(cx.listener(|this, _, _, _| this.row_clicks += 1))
            .child(tx_ctrl_btn_tone(
                "cancel".into(),
                IconName::X,
                "archive.tar.gz",
                "common.cancel",
                tokens.destructive,
                &tokens,
                SftpAction::CancelTransfer("job".into()),
                |this: &mut Self, action, _, _| {
                    assert!(matches!(action, SftpAction::CancelTransfer(id) if id == "job"));
                    this.cancellations += 1;
                },
                cx,
            ))
    }
}

#[::core::prelude::v1::test]
fn queue_cancel_button_consumes_click_once_without_triggering_parent() {
    let mut app = TestAppContext::single();
    app.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(netcatty_ui::i18n::Messages::for_locale("en"));
    });
    let (handle, queue) = app.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| Queue::default()))
            .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(size(px(400.), px(300.)));
    ui.update(|w, cx| w.render_frame(cx));
    let cancel = ui.debug_bounds("cancel").unwrap();
    ui.simulate_mouse_down(cancel.center(), MouseButton::Left, Modifiers::default());
    ui.read(|cx| assert_eq!(queue.read(cx).cancellations, 0));
    ui.simulate_mouse_up(cancel.center(), MouseButton::Left, Modifiers::default());
    ui.read(|cx| {
        assert_eq!(queue.read(cx).cancellations, 1);
        assert_eq!(queue.read(cx).row_clicks, 0);
    });
    ui.simulate_click(point(px(180.), px(80.)), Modifiers::default());
    ui.read(|cx| assert_eq!(queue.read(cx).row_clicks, 1));
}
