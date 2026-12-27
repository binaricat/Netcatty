use super::*;
use gpui_kit::test::TestWindowExt;
use std::{cell::RefCell, rc::Rc};

struct IconPanel(BookmarkIconDraft, Rc<RefCell<Vec<SidePanelAction>>>);
impl Render for IconPanel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let events = self.1.clone();
        let tokens = NetcattyTokens::midnight();
        div()
            .w(px(340.))
            .flex()
            .flex_col()
            .child(bookmark_icon_preview(
                None,
                Some("A"),
                Some("#123456"),
                &tokens,
            ))
            .child(bookmark_icon_controls(
                &self.0,
                &tokens,
                Rc::new(move |event, _, _| events.borrow_mut().push(event)),
                w,
                cx,
            ))
    }
}

fn drop_two(ui: &mut VisualTestContext) {
    let position = ui.debug_bounds("hb-icon-choose").unwrap().center();
    ui.simulate_event(FileDropEvent::Entered {
        position,
        paths: ExternalPaths(vec!["first.png".into(), "second.png".into()].into()),
    });
    ui.simulate_event(FileDropEvent::Pending { position });
    ui.simulate_event(FileDropEvent::Submit { position });
    ui.simulate_event(FileDropEvent::Ended);
    ui.run_until_parked();
}

#[::core::prelude::v1::test]
fn bookmark_icon_buttons_respect_busy_and_dispatch_first_drop() {
    let mut app = TestAppContext::single();
    app.update(|cx| gpui_kit::init(cx));
    let events = Rc::new(RefCell::new(Vec::new()));
    let (panel, ui) = app.add_window_view(|_, _| {
        IconPanel(
            BookmarkIconDraft {
                mode: BookmarkIconChoice::Image,
                ..Default::default()
            },
            events.clone(),
        )
    });
    ui.simulate_resize(size(px(420.), px(720.)));
    ui.update(|w, cx| w.render_frame(cx));
    assert_eq!(
        ui.debug_bounds("hb-icon-preview").unwrap().size,
        size(px(48.), px(48.))
    );
    assert_eq!(
        ui.debug_bounds("hb-icon-text").unwrap().size.height,
        px(28.)
    );
    assert!(ui.debug_bounds("hb-icon-choose").unwrap().size.height >= px(120.));
    drop_two(ui);
    assert_eq!(
        &*events.borrow(),
        &[SidePanelAction::BrowserDropBookmarkImage(
            "first.png".into()
        )]
    );
    events.borrow_mut().clear();
    ui.update(|w, cx| {
        panel.update(cx, |p, cx| {
            p.0.busy = true;
            cx.notify()
        });
        w.render_frame(cx);
    });
    for id in ["hb-icon-choose", "hb-icon-text", "hb-icon-website"] {
        let pt = ui.debug_bounds(id).unwrap().center();
        ui.simulate_click(pt, Modifiers::default());
    }
    drop_two(ui);
    assert!(events.borrow().is_empty());
    ui.update(|w, cx| {
        panel.update(cx, |p, cx| {
            p.0.busy = false;
            p.0.error = Some("Invalid image".into());
            cx.notify()
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("hb-icon-error").is_some());
    let pt = ui.debug_bounds("hb-icon-text").unwrap().center();
    ui.simulate_click(pt, Modifiers::default());
    ui.simulate_keystrokes("space enter");
    assert_eq!(
        &*events.borrow(),
        &vec![SidePanelAction::BrowserBookmarkIconMode(BookmarkIconChoice::Text); 3]
    );
}

#[::core::prelude::v1::test]
fn bookmark_icon_buttons_saved_image_replaces_and_removes_without_changing_modes() {
    use base64::Engine as _;
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(2, 1, image::Rgba([32, 160, 140, 255]))
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes.get_ref());
    let mut app = TestAppContext::single();
    app.update(|cx| gpui_kit::init(cx));
    let events = Rc::new(RefCell::new(Vec::new()));
    let (panel, ui) = app.add_window_view(|_, _| {
        IconPanel(
            BookmarkIconDraft {
                mode: BookmarkIconChoice::Image,
                image: Some(format!("data:image/png;base64,{encoded}")),
                filename: Some("图片".repeat(60)),
                ..Default::default()
            },
            events.clone(),
        )
    });
    ui.simulate_resize(size(px(420.), px(720.)));
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("hb-icon-filename").is_some());
    for busy in [false, true] {
        ui.update(|w, cx| {
            panel.update(cx, |p, cx| {
                p.0.busy = busy;
                cx.notify()
            });
            w.render_frame(cx);
        });
        for id in ["hb-icon-choose", "hb-icon-remove"] {
            let bounds = ui.debug_bounds(id).unwrap();
            assert!(bounds.right() <= px(340.));
            ui.simulate_click(bounds.center(), Modifiers::default());
        }
        assert_eq!(
            &*events.borrow(),
            &[
                SidePanelAction::BrowserChooseBookmarkImage,
                SidePanelAction::BrowserRemoveBookmarkImage
            ]
        );
    }
}
