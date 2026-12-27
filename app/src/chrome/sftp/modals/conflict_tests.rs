use super::*;
use crate::chrome::sftp::state::SftpPaneSide;
use gpui_kit::test::TestWindowExt;

struct ConflictPreview {
    folder: bool,
}

impl Render for ConflictPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let item = SftpConflictItem {
            transfer_id: if self.folder { "folder" } else { "report" }.into(),
            source_fs_key: "left".into(),
            target_fs_key: "right".into(),
            target_side: SftpPaneSide::Right,
            target_dir: "/dest".into(),
            file_name: "report".into(),
            source_path: "/report".into(),
            target_path: "/dest/report".into(),
            is_directory: self.folder,
            existing_type: Some(if self.folder {
                SftpConflictExistingType::Directory
            } else {
                SftpConflictExistingType::File
            }),
            apply_to_all_count: Some(3),
            existing_size: 200,
            new_size: 120,
            existing_modified: "12/21/2026, 1:17:44 PM".into(),
            new_modified: "12/21/2026, 7:11:02 PM".into(),
        };
        let dialog = ConflictDialog::new(
            NetcattyTokens::midnight(),
            &[item],
            false,
            std::rc::Rc::new(|_, _, _| {}),
        );
        div().size_full().children(dialog)
    }
}

#[::core::prelude::v1::test]
fn conflict_cards_and_split_footer_follow_the_small_window_breakpoint() {
    let mut app = TestAppContext::single();
    app.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(Messages::for_locale("en"));
    });
    let (handle, panel) = app.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| ConflictPreview { folder: false })
        })
        .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    for (width, expected, inset) in [(640., 600., 25.), (639., 512., 21.), (390., 390., 21.)] {
        ui.simulate_resize(size(px(width), px(820.)));
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        let dialog = ui.debug_bounds("sftp-conflict-dialog").unwrap();
        let existing = ui.debug_bounds("sftp-conflict-existing-card").unwrap();
        let incoming = ui.debug_bounds("sftp-conflict-new-card").unwrap();
        let stop = ui.debug_bounds("sftp-conflict-stop").unwrap();
        let skip = ui.debug_bounds("sftp-conflict-skip").unwrap();
        assert_eq!(dialog.size.width, px(expected));
        assert_eq!(existing.left() - dialog.left(), px(inset));
        assert_eq!(existing.left(), stop.left());
        assert!(existing.size.height >= px(108.), "{existing:?}");
        assert_eq!(incoming.top() - existing.bottom(), px(12.));
        assert_eq!(incoming.size.width, existing.size.width);
        assert!(incoming.bottom() <= skip.top());
        if width < 640. {
            assert!(stop.top() >= skip.bottom() + px(12.));
        } else {
            assert_eq!(skip.top(), stop.top());
        }
    }
    ui.update(|w, cx| {
        panel.update(cx, |preview, cx| {
            preview.folder = true;
            cx.notify();
        });
        w.render_frame(cx);
    });
    let warning = ui.debug_bounds("sftp-conflict-dir-warning").unwrap();
    assert!(ui.debug_bounds("sftp-conflict-new-card").is_none());
    assert!(warning.bottom() <= ui.debug_bounds("sftp-conflict-merge").unwrap().top());
    assert!(ui.debug_bounds("sftp-conflict-overwrite").unwrap().bottom()
        <= ui.debug_bounds("sftp-conflict-stop").unwrap().top());
}
