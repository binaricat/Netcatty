use super::*;
use gpui_kit::test::TestWindowExt;

#[derive(Default)]
struct Fixture {
    added: Vec<String>,
    reordered: bool,
}

impl Render for Fixture {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = NetcattyTokens::midnight();
        let row = |name: &'static str, item: VaultListItem| {
            sidebar_row(
                div().id(name),
                DropTarget::Item(item),
                Some(name.into()),
                false,
                &tokens,
                |f: &mut Self, _, _, _| f.reordered = true,
                cx,
            )
            .debug_selector(move || name.into())
            .size(px(85.))
            .child(name)
        };
        let owner = cx.weak_entity();
        div()
            .size_full()
            .flex()
            .child(row("host", VaultListItem::Host("lab".into())))
            .child(row("group", VaultListItem::Group("Lab".into())))
            .child(focus_sidebar_target(
                div().size(px(200.)).bg(tokens.background),
                tokens.primary,
                move |id, _, cx| {
                    owner
                        .update(cx, |f, cx| {
                            f.added.push(id);
                            cx.notify();
                        })
                        .unwrap();
                },
            ))
    }
}

#[::core::prelude::v1::test]
fn filtered_tree_drag_appends_a_host_once_but_rejects_groups() {
    let mut app = TestAppContext::single();
    app.update(|cx| {
        gpui_kit::init(cx);
    });
    let (fixture, ui) = app.add_window_view(|_, _| Fixture::default());
    ui.simulate_resize(size(px(560.), px(420.)));
    ui.update(|w, cx| w.render_frame(cx));
    for source in ["group", "host"] {
        let start = ui.debug_bounds(source).unwrap().center();
        let end = ui
            .debug_bounds("workspace-focus-host-drop")
            .unwrap()
            .center();
        ui.simulate_mouse_down(start, MouseButton::Left, Default::default());
        ui.simulate_mouse_move(
            start + point(px(10.), px(0.)),
            Some(MouseButton::Left),
            Default::default(),
        );
        ui.simulate_mouse_move(end, Some(MouseButton::Left), Default::default());
        ui.update(|w, cx| w.render_frame(cx));
        ui.simulate_mouse_up(end, MouseButton::Left, Default::default());
        ui.update(|w, cx| w.render_frame(cx));
    }
    ui.read(|cx| {
        assert_eq!(fixture.read(cx).added, ["lab"]);
        assert!(!fixture.read(cx).reordered);
    });
}

#[::core::prelude::v1::test]
fn workspace_tab_target_appends_saved_host_and_ignores_group_drag() {
    #[derive(Default)]
    struct TabFixture {
        appended: Vec<String>,
    }

    impl Render for TabFixture {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let tokens = NetcattyTokens::midnight();
            let row = |name: &'static str, item: VaultListItem| {
                sidebar_row(
                    div().id(name),
                    DropTarget::Item(item),
                    Some(name.into()),
                    false,
                    &tokens,
                    |_: &mut Self, _, _, _| {},
                    cx,
                )
                .debug_selector(move || name.into())
                .size(px(85.))
                .child(name)
            };
            let owner = cx.weak_entity();
            div()
                .size_full()
                .flex()
                .child(row("tab-host", VaultListItem::Host("prod-1".into())))
                .child(row("tab-group", VaultListItem::Group("Prod".into())))
                .child(workspace_tab_target(
                    div()
                        .id("ws-drop-tab")
                        .debug_selector(|| "ws-drop-tab".into())
                        .w(px(180.))
                        .h(px(28.))
                        .bg(tokens.top_tabs_active_bg),
                    tokens.ring,
                    move |id, _, cx| {
                        owner
                            .update(cx, |f, cx| {
                                f.appended.push(id);
                                cx.notify();
                            })
                            .unwrap();
                    },
                ))
        }
    }

    let mut app = TestAppContext::single();
    app.update(|cx| {
        gpui_kit::init(cx);
    });
    let (fixture, ui) = app.add_window_view(|_, _| TabFixture::default());
    ui.simulate_resize(size(px(560.), px(240.)));
    ui.update(|w, cx| w.render_frame(cx));
    for source in ["tab-group", "tab-host"] {
        let start = ui.debug_bounds(source).unwrap().center();
        let end = ui.debug_bounds("ws-drop-tab").unwrap().center();
        ui.simulate_mouse_down(start, MouseButton::Left, Default::default());
        ui.simulate_mouse_move(
            start + point(px(10.), px(0.)),
            Some(MouseButton::Left),
            Default::default(),
        );
        ui.simulate_mouse_move(end, Some(MouseButton::Left), Default::default());
        ui.update(|w, cx| w.render_frame(cx));
        ui.simulate_mouse_up(end, MouseButton::Left, Default::default());
        ui.update(|w, cx| w.render_frame(cx));
    }
    ui.read(|cx| {
        assert_eq!(fixture.read(cx).appended, ["prod-1"]);
    });
}
