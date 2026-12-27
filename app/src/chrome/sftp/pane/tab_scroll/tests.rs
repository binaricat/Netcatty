use super::*;
use gpui_kit::test::TestWindowExt;

struct Strip(SftpWorkspaceState);

impl Render for Strip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        render_pane_tab_bar(
            &NetcattyTokens::snow(),
            &self.0.left,
            |view: &mut Self, action, _, cx| {
                view.0.apply(action);
                cx.notify();
            },
            cx,
        )
    }
}

#[::core::prelude::v1::test]
fn sftp_tab_overflow_first_frame_padding_manual_scroll_and_resize_masks() {
    let app = TestAppContext::single();
    let (window, panel) = app.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(netcatty_ui::i18n::Messages::for_locale("en"));
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| Strip(SftpWorkspaceState::with_hidden_files(false)))
        })
        .unwrap()
    });
    let mut ui = VisualTestContext::from_window(window, &app);
    ui.simulate_resize(size(px(388.), px(270.)));
    ui.update(|w, cx| {
        w.activate_window();
        w.render_frame(cx);
    });
    let scroll = ui.read(|cx| panel.read(cx).0.left.strip.handle.clone());
    let visible = || fade_edges(&scroll).map(|(show, _, _)| show);
    assert_eq!(visible(), [false, false]);
    ui.update(|w, cx| {
        panel.update(cx, |strip, cx| {
            for _ in 0..10 {
                strip.0.apply(SftpAction::OpenLocalTab(SftpPaneSide::Left));
            }
            cx.notify();
        });
        w.render_frame(cx);
    });
    let last = ui.debug_bounds("sftp-tab-left-10").unwrap();
    assert!(last.right() <= scroll.bounds().right(), "{last:?}");
    assert_eq!(visible(), [true, false]);
    let activate = |ui: &mut VisualTestContext, index: usize| {
        ui.update(|w, cx| {
            panel.update(cx, |strip, cx| {
                let pane = &mut strip.0.left;
                pane.active_tab_id = pane.tabs[index].id.clone();
                cx.notify();
            });
            w.render_frame(cx);
            w.render_frame(cx);
        });
    };
    activate(&mut ui, 2);
    assert_eq!(
        ui.debug_bounds("sftp-tab-left-2").unwrap().left(),
        scroll.bounds().left() + px(8.)
    );
    activate(&mut ui, 7);
    assert_eq!(
        ui.debug_bounds("sftp-tab-left-7").unwrap().right(),
        scroll.bounds().right() - px(8.)
    );
    assert_eq!(visible(), [true, true]);
    let [(_, left, _), (_, right, _)] = fade_edges(&scroll);
    assert_eq!(left.size.width, px(24.));
    assert_eq!(left.left(), scroll.bounds().left());
    assert_eq!(right.size, left.size);
    assert_eq!(
        right.right(),
        ui.debug_bounds("sftp-add-tab-left").unwrap().left()
    );
    scroll.set_offset(point(px(1.) - scroll.max_offset().x, px(0.)));
    ui.update(|w, cx| w.render_frame(cx));
    assert_eq!(visible(), [true, false]);
    scroll.set_offset(point(px(0.), px(0.)));
    ui.update(|w, cx| w.render_frame(cx));
    assert_eq!(visible(), [false, true]);
    ui.simulate_resize(size(px(2100.), px(270.)));
    ui.update(|w, cx| w.render_frame(cx));
    assert_eq!(visible(), [false, false]);
}
