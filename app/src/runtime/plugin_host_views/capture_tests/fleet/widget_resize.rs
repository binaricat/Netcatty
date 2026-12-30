//! Keep the same native widget popup and plugin mount alive as the toolbar reflows.
use super::super::{
    checkboxes::{activate, click, expect, released},
    context_menu::send,
};
use super::*;
use gpui_kit::{KeyDownEvent, KeyUpEvent, Keystroke};

pub(super) fn replay(app: &mut HeadlessAppContext, window: AnyWindowHandle, view: &str, zh: bool) {
    let title = if zh { "定制组件" } else { "Widgets" };
    let generation = app.update(|cx| mount(view, cx));
    let focus = |app: &mut HeadlessAppContext| {
        app.update_window(window, |_, w, cx| w.focused(cx).unwrap().downgrade())
            .unwrap()
    };
    let key = |app: &mut HeadlessAppContext, name: &'static str| {
        let keystroke = Keystroke::parse(name).unwrap();
        send(
            app,
            window,
            KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            },
        );
        send(app, window, KeyUpEvent { keystroke });
    };
    let output = PathBuf::from(std::env::var("NETCATTY_BASELINE_OUT").unwrap());
    let resize = |app: &mut HeadlessAppContext, width: u32, expected: &[bool]| {
        let target = size(px(width as f32), px(760.));
        let scale = app
            .update_window(window, |_, w, _| {
                w.resize(target);
                w.scale_factor()
            })
            .unwrap();
        // TestWindow::resize sets the bounds but does not deliver its native
        // resize callback. Trigger it with the current scale, keeping 2x.
        app.simulate_window_scale_factor_change(window, scale);
        expect(app, window, view, title, expected);
        app.update_window(window, |_, w, _| assert_eq!(w.viewport_size(), target))
            .unwrap();
        let frame = app.capture_screenshot(window).unwrap();
        assert_eq!(frame.dimensions(), (width * 2, 1520));
        frame
            .save(output.join(format!("widgets-resized-{width}.png")))
            .unwrap();
        app.update(|cx| assert!(generation.ptr_eq(&mount(view, cx))));
    };
    activate(app, window);
    let all = [true; 7];
    let mut hidden = all;
    hidden[0] = false;
    expect(app, window, view, title, &all);
    let wide = if zh { 742.5 } else { 731.5 };
    click(app, window, wide, 61.5);
    expect(app, window, view, title, &hidden);
    let original = focus(app);
    resize(app, 760, &hidden);
    assert_eq!(focus(app), original);
    key(app, "space");
    expect(app, window, view, title, &all);
    click(app, window, 372.5, 102.5);
    expect(app, window, view, title, &hidden);
    assert_eq!(focus(app), original);
    resize(app, 1100, &hidden);
    assert_eq!(focus(app), original);
    click(app, window, wide + 40., 61.5);
    expect(app, window, view, title, &all);
    key(app, "escape");
    expect(app, window, view, title, &[]);
    released(app, window, &original);
    let trigger = focus(app);
    for name in ["space", "enter"] {
        let keystroke = Keystroke::parse(name).unwrap();
        send(
            app,
            window,
            KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            },
        );
        expect(
            app,
            window,
            view,
            title,
            if name == "enter" { &all[..] } else { &[] },
        );
        send(app, window, KeyUpEvent { keystroke });
        expect(app, window, view, title, &all);
        key(app, "escape");
        expect(app, window, view, title, &[]);
        assert_eq!(focus(app), trigger);
    }
    eprintln!("widget resize 1100 -> 760 -> 1100, keyboard reopen and release passed");
}
