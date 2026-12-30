use super::*;
use gpui_kit::{EntityId, Global, SharedString, SystemNotification, WeakEntity};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

struct Source {
    owner: WeakEntity<NetcattyShell>,
    session: String,
    entity: EntityId,
    generation: u64,
    lock_version: u64,
    expires: Instant,
}

// GPUI has one response handler per app, shared by all windows. Only the
// random tag crosses the process boundary alongside the displayed text.
#[derive(Default)]
struct Routes(VecDeque<(SharedString, Source)>);
impl Global for Routes {}

impl NetcattyShell {
    pub(super) fn show_macos_osc(&self, id: &str, title: &str, body: &str, cx: &mut Context<Self>) {
        let sessions = &self.workspace_controller.sessions;
        let lock = self.app_lock_runtime.read(cx);
        if self.app_locked || lock.is_locked() {
            return;
        }
        let (Some(session), Some(generation)) = (sessions.get_session(id), sessions.session_generation(id)) else {
            return;
        };
        let now = Instant::now();
        let source = Source {
            owner: cx.weak_entity(),
            session: id.to_owned(),
            entity: session.entity_id(),
            generation,
            lock_version: lock.version(),
            expires: now + Duration::from_secs(300),
        };
        if cx.try_global::<Routes>().is_none() {
            cx.set_app_identity("com.netcatty.app", "Netcatty");
            cx.set_global(Routes::default());
            cx.on_system_notification_response(|response, cx| {
                let routes = &mut cx.global_mut::<Routes>().0;
                let Some(index) = routes.iter().position(|(tag, _)| *tag == response.tag) else { return };
                let (_, source) = routes.remove(index).unwrap();
                if response.action_id.is_none() && Instant::now() < source.expires {
                    source.activate(cx);
                }
            });
        }
        let tag: SharedString = uuid::Uuid::new_v4().to_string().into();
        let routes = &mut cx.global_mut::<Routes>().0;
        while routes.len() >= 256 || routes.front().is_some_and(|(_, s)| s.expires <= now) {
            routes.pop_front();
        }
        routes.push_back((tag.clone(), source));
        cx.show_system_notification(SystemNotification {
            tag,
            title: title.to_owned().into(),
            body: body.to_owned().into(),
            actions: Vec::new(),
        });
    }
}

impl Source {
    fn activate(self, cx: &mut App) {
        let Some(owner) = self.owner.upgrade() else { return };
        let shell = owner.read(cx);
        let id = &self.session;
        let lock = shell.app_lock_runtime.read(cx);
        let sessions = &shell.workspace_controller.sessions;
        if shell.app_locked || lock.is_locked() || lock.version() != self.lock_version
            || sessions.session_generation(id) != Some(self.generation)
            || sessions.get_session(id).map(|s| s.entity_id()) != Some(self.entity)
        {
            return;
        }
        let Some(tab) = shell.owning_tab_for_session(id, cx) else { return };
        let Some(ws) = shell.workspace_controller.get_workspace(&tab) else { return };
        if !ws.read(cx).panes.contains_key(id) { return; }
        let popup = shell.terminal_popups.get_by_attach_session(id);
        let handle = match popup {
            Some(record) => record.handle,
            None if shell.terminal_popups.is_moved_tab(&tab) => None,
            None => cx.windows().into_iter().find(|w| w.window_id() == shell.input_owner),
        };
        let Some(handle) = handle else { return };
        let detached = popup.is_some();
        let _ = handle.update(cx, |_, window, cx| {
            owner.update(cx, |shell, cx| {
                if let Some(native) = tray::native_window(window) {
                    if native.isMiniaturized() {
                        native.deminiaturize(None);
                    }
                }
                cx.activate(true);
                window.activate_window();
                ws.update(cx, |ws, cx| ws.set_focused(id.clone(), cx));
                if detached {
                    ws.update(cx, |ws, cx| ws.focus_active_pane(window, cx));
                } else {
                    shell.select_tab(tab, window, cx);
                }
            });
        });
    }
}

#[cfg(all(test, feature = "ui-tests"))]
#[::core::prelude::v1::test]
fn macos_osc_click_tracks_popup_and_rejects_stale_sources() {
    use gpui_kit::SystemNotificationResponse;
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = super::ui_test_support::offline_window(root.path());
    let (tab, id, other) = ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
        let tab = s.active_tab_id.clone();
        let id = s.workspace_controller.focused_session_id(&tab, cx).unwrap();
        s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
        (tab, id, s.active_tab_id.clone())
    }));
    super::ui_test_support::wait(&mut ui, "connected", |ui| ui.read(|cx| {
        shell.read(cx).tabs.iter().all(|t| t.status == SessionStatus::Connected)
    }));
    let post = || {
        app.update(|cx| shell.update(cx, |s, cx| s.show_macos_osc(&id, "Lab", "Ready", cx)));
        let note = app.shown_system_notifications().pop().unwrap();
        assert!(uuid::Uuid::parse_str(&note.tag).is_ok());
        SystemNotificationResponse { tag: note.tag, action_id: None }
    };
    let expired = post();
    app.update(|cx| cx.global_mut::<Routes>().0.back_mut().unwrap().1.expires = Instant::now());
    app.simulate_system_notification_response(expired);
    assert_eq!(ui.read(|cx| shell.read(cx).active_tab_id.clone()), other);
    let locked = post();
    let previous = post();
    app.update(|cx| shell.update(cx, |s, cx| s.lock_profile(AppLockReason::Manual, cx)));
    app.simulate_system_notification_response(locked);
    assert_eq!(ui.read(|cx| shell.read(cx).active_tab_id.clone()), other);
    app.update(|cx| shell.update(cx, |s, cx| {
        let snapshot = s.app_lock_runtime.update(cx, |r, _| r.unlock(100));
        s.apply_profile_lock(snapshot, cx);
    }));
    app.simulate_system_notification_response(previous);
    assert_eq!(ui.read(|cx| shell.read(cx).active_tab_id.clone()), other);
    let moved = post();
    let popup = ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.handle_overlay_action(OverlayAction::TabMoveToNewWindow(tab.clone()), w, cx);
        s.terminal_popups.get_by_attach_session(&id).unwrap().clone()
    }));
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    assert_ne!(ui.read(|cx| cx.active_window()), popup.handle);
    app.simulate_system_notification_response(moved.clone());
    ui.run_until_parked();
    assert_eq!(ui.read(|cx| cx.active_window()), popup.handle);
    assert_eq!(ui.read(|cx| shell.read(cx).active_tab_id.clone()), other);
    let in_flight = post();
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.dock_terminal_popup(&popup.popup_id, &tab, w, cx);
        s.select_tab(other.clone(), w, cx);
    }));
    // The real Dock action also closes the detached window hosting the same pane.
    app.update(|cx| popup.handle.unwrap().update(cx, |_, window, _| window.remove_window()).unwrap());
    ui.run_until_parked();
    app.simulate_system_notification_response(moved);
    assert_eq!(ui.read(|cx| shell.read(cx).active_tab_id.clone()), other);
    let check_docked = |response, ui: &mut VisualTestContext| {
        app.simulate_system_notification_response(response);
        ui.run_until_parked();
        ui.update(|w, cx| shell.update(cx, |s, cx| {
            assert_eq!(s.active_tab_id, tab);
            assert_eq!(s.workspace_controller.focused_session_id(&tab, cx).as_ref(), Some(&id));
            s.select_tab(other.clone(), w, cx);
        }));
    };
    check_docked(in_flight, &mut ui);
    let fresh = post();
    app.simulate_system_notification_response(SystemNotificationResponse {
        tag: uuid::Uuid::new_v4().to_string().into(), action_id: None,
    });
    assert_eq!(ui.read(|cx| shell.read(cx).active_tab_id.clone()), other);
    check_docked(fresh, &mut ui);
    let action = post();
    app.simulate_system_notification_response(SystemNotificationResponse {
        action_id: Some("other".into()), ..action.clone()
    });
    assert_eq!(ui.read(|cx| shell.read(cx).active_tab_id.clone()), other);
    app.simulate_system_notification_response(action);
    assert_eq!(ui.read(|cx| shell.read(cx).active_tab_id.clone()), other);

    let tags = || app.update(|cx| cx.global::<Routes>().0.iter()
        .map(|(tag, _)| tag.clone()).collect::<Vec<_>>());
    assert!(tags().is_empty());
    let notes: Vec<_> = (0..256).map(|_| post()).collect();
    assert_eq!(tags(), notes.iter().map(|n| n.tag.clone()).collect::<Vec<_>>());
    let newest = post();
    let retained: Vec<_> = notes[1..].iter().chain(std::iter::once(&newest))
        .map(|n| n.tag.clone()).collect();
    assert_eq!(tags(), retained);
    app.simulate_system_notification_response(notes[0].clone());
    assert_eq!(ui.read(|cx| shell.read(cx).active_tab_id.clone()), other);
    assert_eq!(tags(), retained);
    check_docked(notes[1].clone(), &mut ui);
    check_docked(newest, &mut ui);
    let closed = post();
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.close_tab(&tab, cx);
        assert!(s.reopen_last_closed_tab(cx));
        s.select_tab(other.clone(), w, cx);
    }));
    app.simulate_system_notification_response(closed);
    ui.run_until_parked();
    assert_eq!(ui.read(|cx| shell.read(cx).active_tab_id.clone()), other);
    app.quit();
}
