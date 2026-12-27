use super::*;
use crate::chrome::overlays::ToastKind;
use gpui_kit::{ExternalPaths, FileDropEvent};
use std::sync::atomic::{AtomicUsize, Ordering};

fn frame(ui: &mut VisualTestContext) {
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}

fn drop_on(ui: &mut VisualTestContext, id: &'static str, path: std::path::PathBuf) {
    let position = ui
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("Missing {id}"))
        .center();
    ui.simulate_event(FileDropEvent::Entered {
        position,
        paths: ExternalPaths(vec![path].into()),
    });
    ui.simulate_event(FileDropEvent::Pending { position });
    ui.simulate_event(FileDropEvent::Submit { position });
    ui.simulate_event(FileDropEvent::Ended);
    frame(ui);
}

#[::core::prelude::v1::test]
fn terminal_drop_reconnect_header_drop_reaches_only_its_pane_and_checks_connection() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = ui_test_support::offline_window(root.path());
    ui.simulate_resize(size(px(1300.), px(850.)));
    let first = ui.update(|w, cx| mount_fixture(&shell, true, w, cx));
    let a = netcatty_terminal::RecordingByteSink::new();
    let b = netcatty_terminal::RecordingByteSink::new();
    let errors = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let second = ui.update(|_, cx| {
        let first_session = first.read(cx).session.clone();
        first_session.update(cx, |s, _| s.replace_sink(a.clone()));
        let ws = shell
            .read(cx)
            .workspace_controller
            .get_workspace("tab-local-lab")
            .unwrap();
        let other = ws.read(cx).panes["sess-other"].clone();
        let sink = errors.clone();
        other.update(cx, |v, _| {
            v.callbacks.on_file_drop = Some(std::rc::Rc::new(move |_, _, error, _, _| {
                sink.borrow_mut().push(error)
            }))
        });
        let session = other.read(cx).session.clone();
        session.update(cx, |s, _| s.replace_sink(b.clone()));
        session
    });
    frame(&mut ui);
    let path = root.path().join("only this pane.txt");
    drop_on(&mut ui, "terminal-topbar-title-sess-other", path.clone());
    assert_eq!(a.written_utf8(), "");
    let inserted = b.written_utf8();
    assert!(inserted.contains("pane.txt"), "{inserted:?}");
    assert_eq!(inserted.matches("pane.txt").count(), 1);
    assert!(!inserted.contains(['\n', '\r']));
    assert!(errors.borrow().is_empty());
    ui.update(|_, cx| {
        second.update(cx, |s, cx| {
            s.set_status(netcatty_terminal::SessionStatus::Disconnected, cx)
        })
    });
    frame(&mut ui);
    drop_on(&mut ui, "terminal-topbar-title-sess-other", path);
    assert_eq!(*errors.borrow(), [Some("terminal.dragDrop.notConnected")]);
    assert_eq!(b.written_utf8(), inserted);
    app.quit();
}

#[::core::prelude::v1::test]
fn terminal_drop_reconnect_context_menu_wins_over_clickable_toast() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = ui_test_support::offline_window(root.path());
    ui.simulate_resize(size(px(1080.), px(720.)));
    let pane = ui.update(|w, cx| mount_fixture(&shell, false, w, cx));
    let retries = Arc::new(AtomicUsize::new(0));
    let count = retries.clone();
    ui.update(|_, cx| {
        netcatty_terminal::view::DisconnectedNoticeMode::publish("notice", cx);
        pane.update(cx, |v, cx| {
            v.callbacks.on_reconnect = Some(Arc::new(move |_| {
                count.fetch_add(1, Ordering::SeqCst);
            }));
            v.session.update(cx, |s, cx| {
                s.set_status(netcatty_terminal::SessionStatus::Disconnected, cx)
            });
            cx.notify();
        });
    });
    frame(&mut ui);
    assert!(ui.debug_bounds("terminal-disconnected-notice").is_some());
    let area = ui.debug_bounds("terminal-file-drop-target").unwrap();
    let at = point(area.right() - px(80.), area.bottom() - px(90.));
    ui.simulate_mouse_down(at, MouseButton::Right, Default::default());
    ui.simulate_mouse_up(at, MouseButton::Right, Default::default());
    frame(&mut ui);
    let clicks = Arc::new(AtomicUsize::new(0));
    let count = clicks.clone();
    let hub = ToastHub::global();
    let item = hub.push(
        ToastKind::Info,
        "Another action is ready to open. ".repeat(21),
        None,
        Some(0),
        Some("Open".into()),
        Some(Arc::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        })),
    );
    let toast_id = Box::leak(format!("toast-item-{}", item.id).into_boxed_str());
    frame(&mut ui);
    ui.cx
        .background_executor
        .advance_clock(Duration::from_millis(220));
    frame(&mut ui);
    let toast = ui.debug_bounds(toast_id).unwrap();
    let row = ui.debug_bounds("terminal-context-Reconnect").unwrap();
    let target = row.center();
    assert!(toast.contains(&target), "{toast:?} {row:?}");
    ui.simulate_click(target, Default::default());
    frame(&mut ui);
    hub.dismiss(&item.id);
    assert_eq!(clicks.load(Ordering::SeqCst), 0);
    assert_eq!(retries.load(Ordering::SeqCst), 1);
    app.quit();
}

#[::core::prelude::v1::test]
fn session_log_split_button_and_disconnected_controls() {
    use netcatty_terminal::{chrome::SessionLogAction as Action, TerminalToolbarLayout};
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = ui_test_support::offline_window(root.path());
    ui.simulate_resize(size(px(1300.), px(850.)));
    let view = ui.update(|w, cx| mount_fixture(&shell, false, w, cx));
    let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let configure = |ui: &mut VisualTestContext, placement: &str, active, available| {
        ui.update(|_, cx| {
            view.update(cx, |v, cx| {
                let actions = events.clone();
                v.callbacks.on_session_log = Some(std::rc::Rc::new(move |_, action, _, _| {
                    actions.borrow_mut().push(action);
                }));
                v.toolbar_layout = TerminalToolbarLayout::load(&serde_json::json!({
                    "order": ["sessionLog", "openSessionLog"],
                    "placement": {"sessionLog": "collapse", "openSessionLog": placement}
                }));
                v.session.update(cx, |s, cx| {
                    s.set_status(netcatty_terminal::SessionStatus::Disconnected, cx);
                    s.set_session_log_status(active, available, cx);
                });
                cx.notify();
            })
        });
        frame(ui);
    };
    configure(&mut ui, "show", false, false);
    assert!(ui.debug_bounds("terminal-toolbar-OpenSessionLog").is_none());
    click(&mut ui, "terminal-toolbar-overflow");
    click(&mut ui, "terminal-context-Start session log");
    assert!(events.borrow().is_empty());
    click(&mut ui, "terminal-toolbar-overflow");
    configure(&mut ui, "show", true, true);
    click(&mut ui, "terminal-toolbar-overflow");
    click(&mut ui, "terminal-context-Stop session log");
    assert_eq!(*events.borrow(), [Action::Toggle]);
    click(&mut ui, "terminal-toolbar-OpenSessionLog");
    assert_eq!(*events.borrow(), [Action::Toggle, Action::Open]);
    for (selector, expected) in [
        ("terminal-context-Show in folder", Action::Reveal),
        ("terminal-context-Open with…", Action::ChooseApplication),
        (
            "terminal-context-Open with system default",
            Action::SystemDefault,
        ),
    ] {
        click(&mut ui, "terminal-toolbar-log-actions");
        assert!(ui.debug_bounds("terminal-context-Open").is_none());
        click(&mut ui, selector);
        assert_eq!(events.borrow().last(), Some(&expected));
        assert!(ui.debug_bounds("terminal-overflow-menu").is_none());
    }
    configure(&mut ui, "collapse", false, true);
    click(&mut ui, "terminal-toolbar-overflow");
    click(&mut ui, "terminal-context-Session log");
    click(&mut ui, "terminal-context-Open");
    assert_eq!(events.borrow().last(), Some(&Action::Open));
    app.quit();
}
