use super::*;
use crate::tokio_bridge::TokioRuntime;
use gpui_kit::TestAppContext;
use netcatty_terminal::{default_dark_theme, RecordingByteSink, SessionStatus};

/// Restored local panes start paused. Replace their sinks without opening a PTY.
fn restore(
    controller: &mut LiveWorkspaceController,
    id: &str,
    silent: bool,
    cx: &mut App,
) -> Arc<RecordingByteSink> {
    let layout = RestoredWorkspace::from_single_tab(
        &serde_json::from_value(serde_json::json!({
            "tabId": id, "title": id, "protocol": "local", "address": "localhost"
        }))
        .unwrap(),
    );
    let sid = layout.focused_session_id.clone();
    let spec = TerminalLaunchSpec::Local(Default::default());
    controller
        .open_workspace_layout(
            id,
            &layout,
            [(sid.clone(), spec)].into(),
            None,
            default_dark_theme(),
            cx,
        )
        .unwrap();
    let session = controller.sessions.get_session(&sid).unwrap();
    let sink = RecordingByteSink::new();
    session.update(cx, |s, cx| {
        assert!(s.restore_disconnected);
        s.replace_sink(sink.clone());
        s.set_status(SessionStatus::Connected, cx);
    });
    controller.workspaces.get_mut(id).unwrap().silent = silent;
    controller.refresh_broadcast_members(id, cx);
    sink
}

#[test]
fn workspace_broadcast_hidden_sessions_never_arm_or_receive_standalone_input() {
    let test = TestAppContext::single();
    test.update(|cx| {
        gpui_kit::init(cx);
        TokioRuntime::init(cx);
        let mut tabs = LiveWorkspaceController::default();
        let source = restore(&mut tabs, "one", false, cx);
        let hidden = restore(&mut tabs, "background", true, cx);
        assert!(!tabs.toggle_broadcast("one", cx));
        assert!(!tabs.standalone_compose.has_multiple_members());
        let peer = restore(&mut tabs, "two", false, cx);
        assert!(!tabs.toggle_broadcast("background", cx));
        assert!(tabs.toggle_broadcast("one", cx));
        let group = tabs.global_broadcast();
        assert_eq!(group.scope(), BroadcastScope::Global);
        assert_eq!(group.fan_out_bytes("sess-background", &"ignored".into()), 0);
        assert_eq!(group.fan_out_bytes("sess-one", &"first".into()), 1);
        tabs.set_moved_to_popup("background", true, cx);
        tabs.set_moved_to_popup("background", false, cx);
        let live = tabs.sessions.get_session("sess-one").unwrap();
        live.update(cx, |s, cx| {
            s.paste_text("second", true, cx);
            s.compose.draft = "third".into();
            s.submit_compose(cx);
        });
        assert_eq!(peer.written_utf8(), "firstsecondthird\r");
        assert_eq!(source.written_utf8(), "secondthird\r");
        assert_eq!(hidden.written_utf8(), "");

        // Hiding one visible peer must disarm both switches. Bringing the
        // peer back (or reconnecting a hidden session) never rearms them.
        tabs.set_moved_to_popup("two", true, cx);
        assert_eq!(group.scope(), BroadcastScope::Off);
        assert!(!tabs.standalone_compose.compose_target());
        tabs.set_moved_to_popup("two", false, cx);
        let replacement = RecordingByteSink::new();
        tabs.sessions
            .get_session("sess-background")
            .unwrap()
            .update(cx, |s, _| s.replace_sink(replacement.clone()));
        assert_eq!(group.fan_out_bytes("sess-one", &"ignored".into()), 0);
        tabs.set_broadcast_scope("background", BroadcastScope::Global, cx);
        assert_eq!(group.scope(), BroadcastScope::Off);
        assert!(tabs.toggle_broadcast("one", cx));
        assert_eq!(group.fan_out_interrupt("sess-one"), 1);
        assert_eq!(*peer.interrupts.lock(), 1);
        assert_eq!(hidden.written_utf8(), "");
        assert_eq!(replacement.written_utf8(), "");
        tabs.close_workspace("two", cx);
        assert_eq!(group.scope(), BroadcastScope::Off);
        assert!(!tabs.standalone_compose.compose_target());
    });
}

#[test]
fn workspace_broadcast_move_and_detach_update_both_groups_without_rearming_global() {
    use netcatty_terminal::{SplitDropHint, SplitDropPosition};
    let test = TestAppContext::single();
    test.update(|cx| {
        gpui_kit::init(cx);
        TokioRuntime::init(cx);
        let mut tabs = LiveWorkspaceController::default();
        let first = restore(&mut tabs, "one", false, cx);
        tabs.promote_to_workspace("one", cx);
        tabs.set_broadcast_scope("one", BroadcastScope::Workspace, cx);
        let group = tabs.workspaces["one"].workspace_broadcast.clone();
        assert!(group.compose_target());
        let second = restore(&mut tabs, "two", false, cx);
        let other = restore(&mut tabs, "other", false, cx);
        assert!(tabs.toggle_broadcast("other", cx));
        tabs.get_workspace("one").unwrap().update(cx, |w, _| {
            w.drop_hint = Some(SplitDropHint {
                target_session_id: "sess-one".into(),
                position: SplitDropPosition::Right,
            });
        });
        assert_eq!(
            tabs.move_pane_to_workspace("two", "sess-two", "one", cx),
            Some(true)
        );
        assert_eq!(tabs.global_broadcast().scope(), BroadcastScope::Off);
        assert_eq!(group.scope(), BroadcastScope::Off);
        assert!(!group.compose_target());
        tabs.set_broadcast_scope("one", BroadcastScope::Workspace, cx);
        assert!(group.compose_target());
        let live = tabs.sessions.get_session("sess-one").unwrap();
        live.update(cx, |s, cx| {
            s.compose.draft = "paired".into();
            s.submit_compose(cx);
        });
        assert_eq!(first.written_utf8(), "paired\r");
        assert_eq!(second.written_utf8(), "paired\r");
        assert_eq!(other.written_utf8(), "");
        assert_eq!(
            tabs.detach_pane("one", "sess-two", "detached".into(), cx),
            Some(true)
        );
        assert!(tabs.is_explicit_workspace("one"));
        assert_eq!(tabs.global_broadcast().scope(), BroadcastScope::Off);
        assert!(!tabs.standalone_compose.compose_target());
        assert_eq!(group.scope(), BroadcastScope::Off);
        assert_eq!(group.fan_out_bytes("sess-two", &"removed".into()), 0);
        assert!(tabs.toggle_broadcast("other", cx));
        assert_eq!(
            tabs.global_broadcast()
                .fan_out_bytes("sess-other", &"standalone".into()),
            1
        );
        assert_eq!(first.written_utf8(), "paired\r");
        assert_eq!(second.written_utf8(), "paired\rstandalone");
    });
}

#[test]
fn replacing_workspace_panes_requires_rearming_broadcast() {
    use netcatty_terminal::{SplitDropHint, SplitDropPosition};
    let test = TestAppContext::single();
    test.update(|cx| {
        gpui_kit::init(cx);
        TokioRuntime::init(cx);
        let mut tabs = LiveWorkspaceController::default();
        restore(&mut tabs, "one", false, cx);
        restore(&mut tabs, "two", false, cx);
        let replacement = restore(&mut tabs, "replacement", false, cx);
        tabs.promote_to_workspace("one", cx);
        let move_into_workspace = |tabs: &mut LiveWorkspaceController, source: &str, cx: &mut App| {
            tabs.get_workspace("one").unwrap().update(cx, |view, _| {
                view.drop_hint = Some(SplitDropHint {
                    target_session_id: "sess-one".into(),
                    position: SplitDropPosition::Right,
                });
            });
            assert_eq!(
                tabs.move_pane_to_workspace(source, &format!("sess-{source}"), "one", cx),
                Some(true)
            );
        };
        move_into_workspace(&mut tabs, "two", cx);
        tabs.set_broadcast_scope("one", BroadcastScope::Workspace, cx);
        let group = tabs.workspaces["one"].workspace_broadcast.clone();
        assert_eq!(group.scope(), BroadcastScope::Workspace);
        assert!(tabs.close_pane("one", "sess-two", cx));
        assert_eq!(group.scope(), BroadcastScope::Off);
        assert!(!group.compose_target());
        // Compose All can be enabled independently on a single-pane workspace.
        group.set_compose_target(true);
        move_into_workspace(&mut tabs, "replacement", cx);
        assert_eq!(group.scope(), BroadcastScope::Off);
        assert!(!group.compose_target());
        tabs.sessions.get_session("sess-one").unwrap().update(cx, |s, cx| {
            s.compose.draft = "local".into();
            s.submit_compose(cx);
        });
        assert_eq!(group.fan_out_bytes("sess-one", &"private".into()), 0);
        assert_eq!(replacement.written_utf8(), "");
    });
}

#[test]
fn workspace_broadcast_visible_external_mcp_keeps_ownership_across_move_reconnect_and_detach() {
    use netcatty_terminal::{SplitDropHint, SplitDropPosition};
    let test = TestAppContext::single();
    test.update(|cx| {
        gpui_kit::init(cx);
        TokioRuntime::init(cx);
        let mut tabs = LiveWorkspaceController::default();
        let user = restore(&mut tabs, "user", false, cx);
        let peer = restore(&mut tabs, "peer", false, cx);
        let agent = restore(&mut tabs, "agent", false, cx);
        tabs.mark_external_mcp_owned("sess-agent", cx);
        let other = restore(&mut tabs, "other", false, cx);
        tabs.mark_external_mcp_owned("sess-other", cx);
        assert!(tabs.toggle_broadcast("user", cx));
        let global = tabs.global_broadcast();
        assert_eq!(global.fan_out_bytes("sess-user", &"u".into()), 1);
        assert_eq!(global.fan_out_bytes("sess-agent", &"a".into()), 1);
        let live = tabs.sessions.get_session("sess-agent").unwrap();
        live.update(cx, |s, cx| {
            s.compose.draft = "private".into();
            s.submit_compose(cx);
        });
        assert_eq!(user.written_utf8(), "");
        assert_eq!(peer.written_utf8(), "u");
        assert_eq!(agent.written_utf8(), "private\r");
        assert_eq!(other.written_utf8(), "aprivate\r");

        tabs.get_workspace("user").unwrap().update(cx, |w, _| {
            w.drop_hint = Some(SplitDropHint {
                target_session_id: "sess-user".into(),
                position: SplitDropPosition::Right,
            });
        });
        assert_eq!(
            tabs.move_pane_to_workspace("agent", "sess-agent", "user", cx),
            Some(true)
        );
        tabs.set_broadcast_scope("user", BroadcastScope::Workspace, cx);
        let shared = tabs.workspaces["user"].workspace_broadcast.clone();
        let replacement = RecordingByteSink::new();
        live.update(cx, |s, _| s.replace_sink(replacement.clone()));
        assert_eq!(shared.fan_out_protected("sess-user", &"ignored".into(), true), 0);
        assert_eq!(shared.fan_out_interrupt("sess-agent"), 0);
        assert_eq!(*user.interrupts.lock(), 0);
        assert_eq!(replacement.written_utf8(), "");
        assert_eq!(
            tabs.detach_pane("user", "sess-agent", "detached".into(), cx),
            Some(true)
        );
        assert_eq!(global.fan_out_bytes("sess-peer", &"ignored".into()), 0);
        assert_eq!(global.fan_out_bytes("sess-other", &"back".into()), 1);
        assert_eq!(replacement.written_utf8(), "back");
        assert_eq!(peer.written_utf8(), "u");
    });
}
