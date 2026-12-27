use super::*;

#[cfg(test)]
mod tests {
    use super::{
        QuickSwitcherItem, TopBarPopover, build_quick_switcher_items, fuzzy_matches,
        opacity_from_slider_x, is_switcher_quick_connect_input,
    };
    use crate::model::{HostProtocol, sample_host_groups, sample_tabs};

    #[test]
    fn quick_switcher_fuzzy_matching_works() {
        assert!(fuzzy_matches("", "prod-eu-01"));
        assert!(fuzzy_matches("pe01", "prod-eu-01"));
        assert!(fuzzy_matches("WIN", "win-jump-01"));
        assert!(!fuzzy_matches("xyz", "prod-eu-01"));
    }

    #[test]
    fn quick_switcher_split_tab_is_a_workspace_row_before_plain_tabs() {
        use crate::chrome::overlays::quick_switcher_catalog;
        use crate::model::{HostEntry, SessionStatus, WorkTabItem, WorkTabKind};
        let hosts: Vec<HostEntry> = Vec::new();
        let tab = |id: &str, title: &str| WorkTabItem {
            id: id.into(),
            title: title.into(),
            kind: WorkTabKind::Local,
            distro: None,
            host_id: None,
            address: None,
            status: SessionStatus::Connected,
        };
        let tabs = vec![tab("tab-a", "Bash"), tab("tab-b", "prod")];
        let titles = vec![("tab-a".to_owned(), "Workspace".to_owned())];
        let rows = |query: &str| {
            quick_switcher_catalog(query, &hosts, &tabs, false, &[], None, &titles, |_| None)
                .into_iter()
                .filter_map(|item| match item {
                    QuickSwitcherItem::SelectTab { title, workspace, .. } => Some((title, workspace)),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            rows(""),
            vec![("Workspace".to_owned(), true), ("prod".to_owned(), false)],
        );
        assert_eq!(rows("prod"), vec![("prod".to_owned(), false)]);
        assert_eq!(rows("Bash"), Vec::<(String, bool)>::new());
        assert_eq!(rows("Workspace"), vec![("Workspace".to_owned(), true)]);
    }

    #[test]
    fn quick_switcher_pane_magnify_row_follows_the_surface_state_and_query() {
        use crate::chrome::overlays::quick_switcher_catalog;
        use crate::model::{HostEntry, WorkTabItem};
        let hosts: Vec<HostEntry> = Vec::new();
        let tabs: Vec<WorkTabItem> = Vec::new();
        let magnify = Some((false, "Magnify Current Pane".to_owned()));
        let row = |query: &str, pane: Option<(bool, String)>| {
            quick_switcher_catalog(query, &hosts, &tabs, false, &[], pane, &[], |_| None)
                .iter()
                .any(|item| matches!(item, QuickSwitcherItem::PaneMagnify { .. }))
        };
        assert!(row("", magnify.clone()));
        assert!(row("zoom", magnify.clone()));
        assert!(!row("nomatch-xyz", magnify.clone()));
        assert!(!row("", None));
    }

    #[test]
    fn quick_switcher_visual_index_counts_section_headers_above_the_row() {
        use super::{QuickSwitcherItem, quick_switcher_visual_index};
        use crate::model::HostProtocol;
        let items = vec![
            QuickSwitcherItem::SelectHost { host_id: "h".into() },
            QuickSwitcherItem::SelectHost { host_id: "i".into() },
            QuickSwitcherItem::BuiltInTab { tab_id: crate::model::VAULT_TAB_ID },
            QuickSwitcherItem::OpenLocal,
        ];
        assert_eq!(quick_switcher_visual_index(&items, 0), 1);
        assert_eq!(quick_switcher_visual_index(&items, 1), 2);
        assert_eq!(quick_switcher_visual_index(&items, 2), 4);
        assert_eq!(quick_switcher_visual_index(&items, 3), 6);
        let quick_connect_first = vec![QuickSwitcherItem::DirectConnect {
            raw_query: "10.9.9.9".into(),
            protocol: HostProtocol::Ssh,
        }];
        assert_eq!(quick_switcher_visual_index(&quick_connect_first, 0), 0);
    }

    #[test]
    fn quick_switcher_live_filtering_and_direct_quick_connect_parsing() {
        let hosts: Vec<_> = sample_host_groups()
            .into_iter()
            .flat_map(|g| g.hosts)
            .collect();
        let tabs = sample_tabs();

        // Direct SSH quick-connect command produces top DirectConnect item
        let items = build_quick_switcher_items("ssh ops@10.0.0.8:2222", &hosts, &tabs, true);
        assert!(matches!(
            items.first(),
            Some(QuickSwitcherItem::DirectConnect {
                protocol: HostProtocol::Ssh,
                raw_query,
            }) if raw_query == "ssh ops@10.0.0.8:2222"
        ));

        // The official switcher accepts remote desktop URIs. Telnet remains available
        // through protocol selection after opening a plain address.
        assert!(!is_switcher_quick_connect_input("telnet://10.0.0.9:2323"));
        assert!(is_switcher_quick_connect_input("vnc://127.0.0.1:5901"));
        assert!(!is_switcher_quick_connect_input("prod"));
        let prod_items = build_quick_switcher_items("prod-eu-01", &hosts, &tabs, true);
        assert!(prod_items.iter().any(|it| matches!(
            it,
            QuickSwitcherItem::SelectHost { host_id } if host_id == "host-prod-eu-01"
        )));
    }

    #[test]
    fn opacity_slider_maps_pointer_coordinates_and_clamps_to_50_100() {
        assert!((opacity_from_slider_x(100.0, 100.0, 200.0) - 0.50).abs() < 1e-4);
        assert!((opacity_from_slider_x(200.0, 100.0, 200.0) - 0.75).abs() < 1e-4);
        assert!((opacity_from_slider_x(300.0, 100.0, 200.0) - 1.00).abs() < 1e-4);
        assert!((opacity_from_slider_x(0.0, 100.0, 200.0) - 0.50).abs() < 1e-4);
        assert!((opacity_from_slider_x(500.0, 100.0, 200.0) - 1.00).abs() < 1e-4);
    }

    #[test]
    fn top_bar_popovers_toggle_closed_on_second_click_and_switch_cleanly() {
        let mut active: Option<TopBarPopover> = None;
        for target in [
            TopBarPopover::QuickControls,
            TopBarPopover::TransferCenter,
            TopBarPopover::SyncStatus,
            TopBarPopover::TabOverflow,
        ] {
            active = TopBarPopover::toggle(active, target);
            assert_eq!(active, Some(target), "first click opens {target:?}");
            active = TopBarPopover::toggle(active, target);
            assert_eq!(active, None, "second click toggles {target:?} closed");
        }
        active = TopBarPopover::toggle(None, TopBarPopover::QuickControls);
        active = TopBarPopover::toggle(active, TopBarPopover::SyncStatus);
        assert_eq!(active, Some(TopBarPopover::SyncStatus));
    }

    #[test]
    fn app_lock_gate_children_and_ready_match_official_tests() {
        use super::{
            AppLockGateInput, AppLockReason, AppLockUnlockError, get_app_lock_error_message_key,
            should_auto_lock_for_idle, should_defer_external_action_while_app_locked,
            should_notify_app_lock_gate_renderer_ready, should_render_app_lock_gate_children,
            should_report_app_lock_gate_renderer_ready,
        };

        // Ported from `components/AppLockGate.test.ts:11-185`
        assert!(!should_render_app_lock_gate_children(AppLockGateInput {
            initialized: true,
            locked: true,
            lock_reason: Some(AppLockReason::Startup),
            has_rendered_children: false,
            force_render_children: false,
        }));
        assert!(should_render_app_lock_gate_children(AppLockGateInput {
            initialized: true,
            locked: false,
            lock_reason: None,
            has_rendered_children: false,
            force_render_children: false,
        }));
        assert!(should_render_app_lock_gate_children(AppLockGateInput {
            initialized: false,
            locked: true,
            lock_reason: Some(AppLockReason::Startup),
            has_rendered_children: false,
            force_render_children: true,
        }));
        for reason in [
            AppLockReason::Idle,
            AppLockReason::Background,
            AppLockReason::Manual,
        ] {
            assert!(!should_render_app_lock_gate_children(AppLockGateInput {
                initialized: true,
                locked: true,
                lock_reason: Some(reason),
                has_rendered_children: false,
                force_render_children: false,
            }));
        }
        assert!(!should_render_app_lock_gate_children(AppLockGateInput {
            initialized: false,
            locked: false,
            lock_reason: None,
            has_rendered_children: false,
            force_render_children: false,
        }));
        for reason in [
            AppLockReason::Manual,
            AppLockReason::Idle,
            AppLockReason::Startup,
        ] {
            assert!(should_render_app_lock_gate_children(AppLockGateInput {
                initialized: true,
                locked: true,
                lock_reason: Some(reason),
                has_rendered_children: true,
                force_render_children: false,
            }));
        }

        assert!(!should_notify_app_lock_gate_renderer_ready(true, false));
        assert!(should_notify_app_lock_gate_renderer_ready(true, true));
        assert!(!should_notify_app_lock_gate_renderer_ready(false, true));
        assert!(!should_report_app_lock_gate_renderer_ready(true, true, false));
        assert!(!should_report_app_lock_gate_renderer_ready(true, false, true));
        assert!(!should_report_app_lock_gate_renderer_ready(false, true, true));
        assert!(should_report_app_lock_gate_renderer_ready(true, true, true));
        assert!(should_defer_external_action_while_app_locked(true));
        assert!(!should_defer_external_action_while_app_locked(false));

        // Ported from `components/AppLockOverlay.test.ts:9-13`
        assert_eq!(
            get_app_lock_error_message_key(Some(AppLockUnlockError::Empty)),
            Some("appLock.error.emptyPassword")
        );
        assert_eq!(
            get_app_lock_error_message_key(Some(AppLockUnlockError::Incorrect)),
            Some("appLock.error.incorrectPassword")
        );
        assert_eq!(get_app_lock_error_message_key(None), None);

        // Idle timeout predicate (`domain/appLock.ts`)
        assert!(!should_auto_lock_for_idle(3600, 0, true, false));
        assert!(!should_auto_lock_for_idle(899, 15, true, false));
        assert!(should_auto_lock_for_idle(900, 15, true, false));
        assert!(!should_auto_lock_for_idle(900, 15, false, false));
        assert!(!should_auto_lock_for_idle(900, 15, true, true));
    }

    #[test]
    fn app_lock_logo_five_click_easter_egg_and_quick_controls_reset() {
        use super::{AppLockOverlayState, QuickControlsState};

        let st = AppLockOverlayState::new(true, 15).reset_prompt;
        assert!(!st.visible.get());
        // 4 rapid clicks do not reveal yet
        for i in 0..4u64 {
            assert!(!st.record_logo_click_at(1000 + i * 200));
        }
        assert!(!st.visible.get());
        // 5th click within 1500ms reveals reset confirmation card
        assert!(st.record_logo_click_at(1800));
        assert!(st.visible.get());

        // Cancel clears state; slow gap > 1500ms restarts counter
        st.cancel();
        assert!(!st.visible.get());
        assert!(!st.record_logo_click_at(5000));
        assert!(!st.record_logo_click_at(7000));
        assert!(!st.record_logo_click_at(7100));
        assert!(!st.record_logo_click_at(7200));
        assert!(!st.record_logo_click_at(7300));
        assert!(st.record_logo_click_at(7400));

        // QuickControls collapses opacity accordion on close
        let mut qc = QuickControlsState::default();
        assert!(!qc.opacity_expanded);
        assert!(qc.show_external_mcp_toggle);
        qc.opacity_expanded = true;
        qc.opacity_dragging = true;
        qc.on_close();
        assert!(!qc.opacity_expanded);
        assert!(!qc.opacity_dragging);
    }

    #[test]
    fn toast_hub_default_durations_persistent_and_action_dismiss() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        use super::{ToastHub, ToastKind};

        let hub = ToastHub::new();
        let t_ok = hub.push(ToastKind::Success, "Saved", None, None, None, None);
        let t_err = hub.push(ToastKind::Error, "Failed", Some("Error".into()), None, None, None);
        let t_warn = hub.push(ToastKind::Warning, "Careful", None, None, None, None);
        let t_info = hub.push(ToastKind::Info, "Heads up", None, Some(0), None, None);

        assert_eq!(t_ok.duration_ms, 3000);
        assert_eq!(t_err.duration_ms, 5000);
        assert_eq!(t_warn.duration_ms, 4000);
        assert_eq!(t_info.duration_ms, 0);
        assert_eq!(hub.snapshot().len(), 4);

        assert!(hub.dismiss(&t_warn.id));
        assert_eq!(hub.snapshot().len(), 3);

        let clicked = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&clicked);
        let t_act = hub.push(
            ToastKind::Info,
            "Open settings",
            None,
            None,
            Some("Configure".into()),
            Some(Arc::new(move || flag.store(true, Ordering::SeqCst))),
        );
        assert!(hub.trigger_click(&t_act.id));
        assert!(clicked.load(Ordering::SeqCst));
        assert!(!hub.snapshot().iter().any(|t| t.id == t_act.id));
    }

    #[test]
    fn app_lock_timeout_normalization_focus_trap_and_activity_throttle_match_official() {
        use std::time::{Duration, Instant};
        use super::{
            APP_LOCK_IDLE_TIMEOUT_OPTIONS_MIN, AppLockOverlayState,
            DEFAULT_APP_LOCK_IDLE_TIMEOUT_MIN, is_app_lock_text_edit_shortcut,
            next_app_lock_focus_index, normalize_app_lock_timeout_minutes,
        };

        // Ported from `domain/appLock.ts:1,55-60`
        for &valid in APP_LOCK_IDLE_TIMEOUT_OPTIONS_MIN {
            assert_eq!(normalize_app_lock_timeout_minutes(valid), valid);
        }
        assert_eq!(
            normalize_app_lock_timeout_minutes(42),
            DEFAULT_APP_LOCK_IDLE_TIMEOUT_MIN
        );
        assert_eq!(
            normalize_app_lock_timeout_minutes(999),
            DEFAULT_APP_LOCK_IDLE_TIMEOUT_MIN
        );

        // Focus trap circular cycling (`components/AppLockOverlay.tsx:152-174`)
        assert_eq!(next_app_lock_focus_index(None, 0, false), None);
        assert_eq!(next_app_lock_focus_index(None, 3, false), Some(0));
        assert_eq!(next_app_lock_focus_index(None, 3, true), Some(0));
        assert_eq!(next_app_lock_focus_index(Some(0), 3, false), Some(1));
        assert_eq!(next_app_lock_focus_index(Some(2), 3, false), Some(0));
        assert_eq!(next_app_lock_focus_index(Some(0), 3, true), Some(2));
        assert_eq!(next_app_lock_focus_index(Some(2), 3, true), Some(1));
        assert_eq!(next_app_lock_focus_index(Some(4), 5, false), Some(0));

        // Throttled 1000ms activity reporting (`useAppLockState.ts:135,165-175`)
        let mut st = AppLockOverlayState::new(false, 15);
        let t0 = st.last_activity_at;
        st.record_activity(t0 + Duration::from_millis(500));
        assert_eq!(st.last_activity_at, t0);
        st.record_activity(t0 + Duration::from_millis(1000));
        assert_eq!(st.last_activity_at, t0 + Duration::from_millis(1000));
        let t1 = st.last_activity_at;
        st.record_activity(t1 + Duration::from_millis(999));
        assert_eq!(st.last_activity_at, t1);
        let _ = Instant::now();

        // Only text-edit shortcuts pass through while locked; app shortcuts are blocked
        assert!(!is_app_lock_text_edit_shortcut("k", true, false));
        assert!(!is_app_lock_text_edit_shortcut(",", true, false));
        assert!(!is_app_lock_text_edit_shortcut("w", true, false));
        assert!(!is_app_lock_text_edit_shortcut("s", true, false));
        assert!(!is_app_lock_text_edit_shortcut("1", true, false));
        #[cfg(target_os = "macos")]
        {
            assert!(is_app_lock_text_edit_shortcut("a", true, false));
            assert!(is_app_lock_text_edit_shortcut("v", true, false));
            assert!(!is_app_lock_text_edit_shortcut("a", false, true));
        }
        #[cfg(not(target_os = "macos"))]
        {
            assert!(is_app_lock_text_edit_shortcut("a", false, true));
            assert!(is_app_lock_text_edit_shortcut("v", false, true));
            assert!(!is_app_lock_text_edit_shortcut("a", true, false));
        }
    }

    #[test]
    fn quick_switcher_input_classification_and_ordering_match_official_tests() {
        use super::{
            QuickSwitcherItem, build_quick_switcher_items, is_switcher_quick_connect_input,
        };
        use crate::model::{HostEntry, HostProtocol, SessionStatus, WorkTabItem, WorkTabKind};

        // Ported from `QuickSwitcher.quickConnect.test.tsx:50-119` & `domain/quickConnect.ts:473-492`
        assert!(is_switcher_quick_connect_input("10.1.1.1"));
        assert!(is_switcher_quick_connect_input("prod.example.com"));
        assert!(is_switcher_quick_connect_input("ops@web01"));
        assert!(is_switcher_quick_connect_input("web01:2222"));
        assert!(is_switcher_quick_connect_input("rdp://10.0.0.5"));
        assert!(is_switcher_quick_connect_input("vnc://10.0.0.5:5901"));
        assert!(is_switcher_quick_connect_input("ssh ops@10.0.0.5"));
        assert!(is_switcher_quick_connect_input("::1"));
        assert!(is_switcher_quick_connect_input("2001:db8::1"));

        // Rejects single-word labels and prose
        assert!(!is_switcher_quick_connect_input(""));
        assert!(!is_switcher_quick_connect_input("lab"));
        assert!(!is_switcher_quick_connect_input("web01"));
        assert!(!is_switcher_quick_connect_input("lab-switch"));
        assert!(!is_switcher_quick_connect_input("connect to production server"));
        assert!(!is_switcher_quick_connect_input("web01:99999"));

        let hosts = vec![HostEntry {
            group: None,
            companion_rdp: false,
            companion_vnc: false,
            vault_index: 0,
            notes: None,
            avatar: None,
            id: "h-1".into(),
            label: "10.1.1.1-prod".into(),
            hostname: "10.1.1.1".into(),
            username: "root".into(),
            port: 22,
            distro: "ubuntu".into(),
            protocol: HostProtocol::Ssh,
            domain: None,
            local_shell_name: None,
            tags: Vec::new(),
            created_at: 0,
        }];
        let tabs = vec![WorkTabItem {
            id: "tab-1".into(),
            title: "192.168.1.9".into(),
            kind: WorkTabKind::Ssh,
            distro: None,
            host_id: None,
            address: Some("192.168.1.9:22".into()),
            status: SessionStatus::Connected,
        }];

        // When no hosts/tabs match, DirectConnect is index 0
        let direct_only = build_quick_switcher_items("10.9.9.9", &hosts, &tabs, false);
        assert!(matches!(
            direct_only.first(),
            Some(QuickSwitcherItem::DirectConnect { raw_query, .. }) if raw_query == "10.9.9.9"
        ));

        // When a host matches, matching host stays at index 0 ahead of DirectConnect
        let with_host = build_quick_switcher_items("10.1.1.1", &hosts, &tabs, false);
        assert!(matches!(
            with_host.first(),
            Some(QuickSwitcherItem::SelectHost { host_id }) if host_id == "h-1"
        ));
        assert!(with_host.iter().any(|it| matches!(it, QuickSwitcherItem::DirectConnect { .. })));

        // When no host matches but an open tab matches, tab stays ahead of DirectConnect
        let with_tab = build_quick_switcher_items("192.168.1.9", &hosts, &tabs, false);
        assert!(matches!(
            with_tab.first(),
            Some(QuickSwitcherItem::SelectTab { tab_id, .. }) if tab_id == "tab-1"
        ));
        assert!(with_tab.iter().any(|it| matches!(it, QuickSwitcherItem::DirectConnect { .. })));
    }

    #[test]
    fn session_reconnect_disabled_predicate_matches_official_tests() {
        use super::is_session_reconnect_disabled;
        use crate::model::SessionStatus;

        // Ported from `SessionTabContextMenuContent.test.ts:10-15`
        assert!(is_session_reconnect_disabled(SessionStatus::Connecting, false));
        assert!(is_session_reconnect_disabled(SessionStatus::Connected, true));
        assert!(is_session_reconnect_disabled(SessionStatus::Disconnected, true));
        assert!(!is_session_reconnect_disabled(SessionStatus::Connected, false));
        assert!(!is_session_reconnect_disabled(SessionStatus::Disconnected, false));
    }
}
