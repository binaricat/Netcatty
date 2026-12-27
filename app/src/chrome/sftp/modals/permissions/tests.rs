use super::*;
use gpui_kit::test::TestWindowExt;
use std::rc::Rc;

struct Panel {
    mode: u16,
    applied: Option<u16>,
    long_name: bool,
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = cx.weak_entity();
        div().size_full().child(PermissionsDialog {
            request: uuid::Uuid::nil(),
            tokens: if self.long_name {
                NetcattyTokens::snow()
            } else {
                NetcattyTokens::midnight()
            },
            file_name: if self.long_name {
                "a very long file name ".repeat(10)
            } else {
                "file".into()
            },
            mode: self.mode,
            loaded: true,
            busy: false,
            error: None,
            dispatch: Rc::new(move |action, _, cx| {
                panel
                    .update(cx, |panel, cx| {
                        match action {
                            SftpAction::ToggleChmodBit(bit) => panel.mode ^= bit,
                            SftpAction::ApplyChmod => panel.applied = Some(panel.mode),
                            _ => panic!("unexpected permissions action"),
                        }
                        cx.notify();
                    })
                    .unwrap();
            }),
        })
    }
}

#[::core::prelude::v1::test]
fn permissions_dialog_truncates_name_and_keeps_matrix_and_live_preview_in_view() {
    let mut app = TestAppContext::single();
    let (handle, panel) = app.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(Messages::for_locale("en"));
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| Panel {
                mode: 0o640,
                applied: None,
                long_name: false,
            })
        })
        .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(size(px(960.), px(620.)));
    ui.update(|w, cx| w.render_frame(cx));
    let card = ui.debug_bounds("sftp-chmod-dialog").unwrap();
    assert_eq!(card.size.width, px(400.));
    ui.update(|w, cx| {
        panel.update(cx, |p, cx| {
            p.long_name = true;
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert_eq!(ui.debug_bounds("sftp-chmod-dialog"), Some(card));
    for width in [960., 640., 639., 512., 380., 320.] {
        ui.simulate_resize(size(px(width), px(620.)));
        ui.update(|w, cx| w.render_frame(cx));
        let card = ui.debug_bounds("sftp-chmod-dialog").unwrap();
        let expected_width = if width < 640. { width.min(512.) } else { 400. };
        assert_eq!(card.size.width, px(expected_width));
        assert_eq!(card.center().x, px(width / 2.));
        let name = ui.debug_bounds("sftp-chmod-name").unwrap();
        assert!(name.size.height <= px(21.));
        assert_eq!(name.center().x, card.center().x);
        let owner = ui.debug_bounds("sftp-chmod-bit-400").unwrap();
        let group = ui.debug_bounds("sftp-chmod-bit-40").unwrap();
        let other = ui.debug_bounds("sftp-chmod-bit-4").unwrap();
        assert!(owner.top() > name.bottom());
        assert_eq!(group.top() - owner.top(), px(32.));
        assert_eq!(other.top() - group.top(), px(32.));
        let octal = ui.debug_bounds("sftp-chmod-octal").unwrap();
        let symbolic = ui.debug_bounds("sftp-chmod-symbolic").unwrap();
        assert!(octal.top() > other.bottom());
        assert_eq!(octal.top(), symbolic.top());
        let apply = ui.debug_bounds("sftp-chmod-apply").unwrap();
        let cancel = ui.debug_bounds("sftp-chmod-cancel").unwrap();
        assert!(symbolic.bottom() < apply.top());
        assert_eq!(apply.size.height, px(40.));
        if width < 640. {
            assert!(apply.bottom() <= cancel.top());
            assert_eq!(apply.size.width, cancel.size.width);
            assert_eq!(apply.size.width, name.size.width);
        } else {
            assert_eq!(apply.top(), cancel.top());
        }
    }
    let bit = ui.debug_bounds("sftp-chmod-bit-1").unwrap();
    ui.simulate_click(bit.center(), Modifiers::default());
    ui.run_until_parked();
    assert_eq!(ui.read(|cx| panel.read(cx).mode), 0o641);
    let apply = ui.debug_bounds("sftp-chmod-apply").unwrap();
    ui.simulate_click(apply.center(), Modifiers::default());
    ui.run_until_parked();
    assert_eq!(ui.read(|cx| panel.read(cx).applied), Some(0o641));
}
