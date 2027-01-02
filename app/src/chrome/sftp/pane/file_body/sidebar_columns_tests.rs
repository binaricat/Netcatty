use super::*;
use gpui_kit::test::TestWindowExt;

struct Sidebar {
    state: SftpWorkspaceState,
    width: f32,
}

impl Render for Sidebar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (_, browser) = render_sidebar_browser(
            &NetcattyTokens::snow(),
            &self.state,
            "Editor",
            false,
            |_, _, _, _| {},
            cx,
        )
        .unwrap();
        div()
            .w(px(self.width))
            .h(px(500.))
            .flex()
            .flex_col()
            .child(browser)
    }
}

#[::core::prelude::v1::test]
fn sidebar_header_and_file_rows_align_at_all_widths_and_tree_depths() {
    let app = TestAppContext::single();
    let (handle, sidebar) = app.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(netcatty_ui::i18n::Messages::for_locale("ru"));
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| {
                let mut state = SftpWorkspaceState::seeded_for_test();
                let mut tab = state.left.active_tab().unwrap().clone();
                let entries = state.raw_entries(&tab.fs_key, &tab.current_path);
                let configs = entries
                    .iter()
                    .find(|row| row.name == "configs")
                    .unwrap()
                    .clone();
                let file = entries
                    .iter()
                    .find(|row| row.name == "README.md")
                    .unwrap()
                    .clone();
                let mut nested = configs.clone();
                nested.name = "nested".into();
                state.set_directory_entries(
                    &tab.fs_key,
                    &tab.current_path,
                    vec![configs, file.clone()],
                );
                let mut directory = join_posix_path(&tab.current_path, "configs");
                for _ in 0..5 {
                    tab.expanded_tree_paths.insert(directory.clone());
                    state.set_directory_entries(&tab.fs_key, &directory, vec![nested.clone()]);
                    directory = join_posix_path(&directory, "nested");
                }
                tab.expanded_tree_paths.insert(directory.clone());
                state.set_directory_entries(&tab.fs_key, &directory, vec![file]);
                state.sidebar.active_tab_id.clone_from(&tab.id);
                state.sidebar.tabs.push(tab);
                Sidebar { state, width: 540. }
            })
        })
        .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    for (view_mode, density) in [
        (SftpViewMode::List, SftpListDensity::Comfortable),
        (SftpViewMode::List, SftpListDensity::Compact),
        (SftpViewMode::Tree, SftpListDensity::Compact),
    ] {
        for width in [540., 400., 280.] {
            ui.update(|window, cx| {
                sidebar.update(cx, |view, cx| {
                    view.width = width;
                    let tab = view.state.sidebar.active_tab_mut().unwrap();
                    tab.view_mode = view_mode;
                    tab.density = density;
                    cx.notify();
                });
                window.render_frame(cx);
            });
            let header = ui.debug_bounds("sftp-col-header-sidebar").unwrap();
            let headers = [
                "sftp-col-name-sidebar",
                "sftp-col-mod-sidebar",
                "sftp-col-size-sidebar",
                "sftp-col-kind-sidebar",
                "sftp-col-owner-sidebar",
            ]
            .map(|selector| ui.debug_bounds(selector).unwrap());
            assert!(headers.iter().all(|cell| cell.size.width > px(0.)));
            for pair in headers.windows(2) {
                assert!((pair[0].right() - pair[1].left()).abs() < px(0.5));
                assert_eq!(pair[0].top(), pair[1].top());
            }
            assert!(headers[4].right() < header.right());
            let size = ui
                .debug_bounds("sftp-row-size-sidebar-/Users/ops/workspace/README.md")
                .unwrap();
            assert_eq!(size.left(), headers[2].left(), "width {width}");
            assert_eq!(size.right(), headers[2].right(), "width {width}");

            if view_mode == SftpViewMode::Tree {
                let nested_size = ui.debug_bounds(
                    "sftp-row-size-sidebar-/Users/ops/workspace/configs/nested/nested/nested/nested/nested/README.md",
                ).unwrap();
                assert_eq!(nested_size.left(), size.left(), "width {width}");
                assert_eq!(nested_size.right(), size.right(), "width {width}");

                let name = ui.debug_bounds(
                    "sftp-row-name-sidebar-/Users/ops/workspace/configs/nested/nested/nested/nested/nested/README.md",
                ).unwrap();
                assert!(name.size.width >= px(32.), "width {width}, name {name:?}");
                assert!(
                    name.right() <= headers[0].right() + px(0.5),
                    "width {width}, name {name:?}",
                );
            }
        }
    }
}
