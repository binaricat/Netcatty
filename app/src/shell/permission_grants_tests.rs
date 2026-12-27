use super::ui_test_support::{scroll_click, window};
use super::*;
use crate::chrome::settings::{AiSubTab, SettingsTab, SettingsWindowView};
use crate::ui_bridge::UiInputRegistry;
use gpui_kit::component::input::{InputEvent, InputState};
use netcatty_transport::ai::permission_grants::{
    PermissionGrantRule, new_grant_rule, permission_grants_file_path, read_permission_grants_file,
    write_permission_grants_file,
};

fn file_rules(dir: &std::path::Path) -> Vec<PermissionGrantRule> {
    read_permission_grants_file(&permission_grants_file_path(dir))
}

#[::core::prelude::v1::test]
fn permission_grants_add_edit_reload_and_delete_round_trip_through_the_rules_file() {
    use gpui_kit::test::TestWindowExt;
    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = window(dir.path());
    let (settings, view) = main.update(|w, cx| {
        shell.update(cx, |shell, cx| shell.open_settings(w, cx));
        let settings = shell.read(cx).settings_window(cx).unwrap();
        let view = settings
            .update(cx, |root, _, cx| {
                root.downcast::<gpui_kit::base::Root>()
                    .unwrap()
                    .read(cx)
                    .view()
                    .clone()
                    .downcast::<SettingsWindowView>()
                    .unwrap()
            })
            .unwrap();
        (settings, view)
    });
    let mut ui = VisualTestContext::from_window(settings, &app);
    ui.update(|w, cx| {
        view.update(cx, |view, cx| {
            view.active_tab = SettingsTab::Ai;
            view.state.ai_sub_tab = AiSubTab::Safety;
            cx.notify();
        });
        w.render_frame(cx);
    });

    scroll_click(&mut ui, "ai-grant-add");
    let added = file_rules(dir.path());
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].session_pattern, "*");
    assert_eq!(added[0].note, None);

    ui.update(|w, cx| {
        let owner = w.window_handle().window_id();
        let input = UiInputRegistry::input(owner, "settings.ai.grant.0.note", cx).expect("note input registered");
        input.update(cx, |state: &mut InputState, cx| {
            state.set_value("  backup  ", w, cx);
            cx.emit(InputEvent::Change);
        });
        w.render_frame(cx);
    });
    assert_eq!(file_rules(dir.path())[0].note.as_deref(), Some("backup"));

    let external = vec![new_grant_rule("terminal.execute", 42)];
    write_permission_grants_file(&permission_grants_file_path(dir.path()), &external).unwrap();
    ui.update(|w, cx| w.render_frame(cx));
    let shown = view.read_with(&ui, |view, _| view.state.ai_grants.clone());
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].id, external[0].id);

    scroll_click(&mut ui, "ai-grant-delete-0");
    assert!(file_rules(dir.path()).is_empty());
    assert!(view.read_with(&ui, |view, _| view.state.ai_grants.is_empty()));
}
