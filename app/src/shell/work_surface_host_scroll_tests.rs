use super::*;

fn section_y(ui: &mut VisualTestContext) -> Pixels {
    ui.debug_bounds("host-aside-protocol-bar").unwrap().origin.y
}

fn scroll_form(ui: &mut VisualTestContext) {
    let position = ui.debug_bounds("host-aside-protocol-bar").unwrap().center();
    ui.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.), px(-260.))),
        ..Default::default()
    });
    ui.run_until_parked();
}

#[::core::prelude::v1::test]
fn work_editor_preserves_scroll_across_root_tabs_and_resets_on_each_request() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = seed_window(dir.path());
    let terminal = ui.update(|_, cx| shell.read(cx).active_tab_id.clone());
    click(&mut ui, "sidebar-group-Lab");
    menu(&mut ui, "sidebar-host-server");
    click(&mut ui, "host-ctx-edit");
    let top = section_y(&mut ui);
    scroll_form(&mut ui);
    let moved = section_y(&mut ui);
    assert_eq!(top - moved, px(260.));
    select(&mut ui, &shell, SFTP_TAB_ID);
    select(&mut ui, &shell, &terminal);
    let returned = section_y(&mut ui);
    menu(&mut ui, "sidebar-host-server");
    click(&mut ui, "host-ctx-edit");
    let reopened = section_y(&mut ui);
    assert_eq!(
        (returned, reopened),
        (moved, top),
        "return to draft / edit same host again"
    );
    scroll_form(&mut ui);
    click(&mut ui, "host-tree-new-host");
    assert_eq!(section_y(&mut ui), top, "new request starts at the top");
    app.quit();
}
