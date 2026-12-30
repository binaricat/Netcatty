use super::*;
use gpui_kit::test::TestWindowExt;

#[::core::prelude::v1::test]
fn sidebar_group_boundaries_are_distinct_from_the_vault_and_host_midpoint() {
    let group = VaultListItem::Group("West".into());
    let host = VaultListItem::Host("A".into());
    let destination = DropTarget::Item(VaultListItem::Group("East".into()));
    let peer = DropTarget::Item(VaultListItem::Host("B".into()));
    let bounds = Bounds::new(point(px(0.), px(50.)), size(px(220.), px(28.)));
    let zone = |from, to, y: f32, sidebar| {
        intent(
            from,
            to,
            false,
            sidebar,
            bounds,
            point(px(50.), px(50. + y)),
        )
    };
    use DropIntent::*;
    for (y, expected) in [(7., Before), (8., Inside), (20., Inside), (21., After)] {
        assert_eq!(zone(&group, &destination, y, true), expected);
        assert_eq!(zone(&host, &destination, y, true), Inside);
        assert_eq!(zone(&group, &peer, y, true), Inside);
    }
    assert_eq!(zone(&group, &destination, 8., false), Before);
    assert_eq!(zone(&group, &destination, 20., false), After);
    assert_eq!(zone(&host, &peer, 13., true), Before);
    assert_eq!(zone(&host, &peer, 14., true), After);
}

#[derive(Default)]
struct Tree {
    drops: Vec<DropRequest>,
}

impl Render for Tree {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = NetcattyTokens::midnight();
        let accept = |tree: &mut Self, action, _: &mut Window, _: &mut Context<Self>| {
            if let VaultAction::DropHostList(request) = action {
                tree.drops.push(request);
            }
        };
        let row = |name: &'static str| {
            div()
                .id(name)
                .debug_selector(move || name.into())
                .w_full()
                .h(px(28.))
        };
        let group = |name: &'static str| {
            sidebar_row(
                row(name),
                DropTarget::Item(VaultListItem::Group(name.into())),
                Some(name.into()),
                true,
                &tokens,
                accept,
                cx,
            )
        };
        let host = |name: &'static str, parent, active| {
            sidebar_host_row(
                parent,
                active,
                row(name),
                DropTarget::Item(VaultListItem::Host(name.into())),
                Some(name.into()),
                true,
                &tokens,
                accept,
                cx,
            )
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(group("West"))
            .child(group("East"))
            .child(host("a", Some("East"), false))
            .child(host("b", Some("East"), false))
            .child(host("current", Some("East"), true))
            .child(host("ungrouped", None, false))
            .child(sidebar_row(
                row("root"),
                DropTarget::Root,
                None,
                true,
                &tokens,
                accept,
                cx,
            ))
    }
}

#[::core::prelude::v1::test]
fn sidebar_group_hover_marks_the_destination_family_and_uses_release_geometry() {
    let mut app = TestAppContext::single();
    app.update(|cx| gpui_kit::init(cx));
    let (tree, ui) = app.add_window_view(|_, _| Tree::default());
    ui.simulate_resize(size(px(220.), px(320.)));
    ui.update(|w, cx| w.render_frame(cx));
    let start = ui.debug_bounds("West").unwrap().center();
    let host = ui.debug_bounds("a").unwrap().center();
    let east = ui.debug_bounds("East").unwrap();
    let ungrouped = ui.debug_bounds("ungrouped").unwrap().center();
    ui.simulate_mouse_down(start, MouseButton::Left, Default::default());
    ui.simulate_mouse_move(
        start + point(px(10.), px(0.)),
        Some(MouseButton::Left),
        Default::default(),
    );
    ui.simulate_mouse_move(host, Some(MouseButton::Left), Default::default());
    ui.update(|w, cx| w.render_frame(cx));
    for id in [
        "vault-drop-indicator-inside-group-East",
        "vault-drop-indicator-inside-host-a",
        "vault-drop-indicator-inside-host-b",
    ] {
        assert!(ui.debug_bounds(id).is_some(), "{id}");
    }
    assert!(ui
        .debug_bounds("vault-drop-indicator-inside-host-current")
        .is_none());
    assert!(ui
        .debug_bounds("vault-drop-indicator-inside-root")
        .is_none());
    ui.simulate_mouse_move(ungrouped, Some(MouseButton::Left), Default::default());
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui
        .debug_bounds("vault-drop-indicator-inside-root")
        .is_some());
    assert!(ui
        .debug_bounds("vault-drop-indicator-inside-group-East")
        .is_none());
    // The pointer crossed into East after the last delivered move.
    ui.simulate_mouse_up(
        east.origin + point(px(50.), px(8.)),
        MouseButton::Left,
        Default::default(),
    );
    ui.read(|cx| {
        let drops = &tree.read(cx).drops;
        assert_eq!(drops.len(), 1);
        assert_eq!(
            drops[0].target,
            DropTarget::Item(VaultListItem::Group("East".into()))
        );
        assert_eq!(drops[0].intent, DropIntent::Inside);
    });
}
