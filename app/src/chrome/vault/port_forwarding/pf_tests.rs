use super::*;

#[cfg(test)]
mod tests {
    use super::{ForwardRuleType, PortForwardAction, PortForwardSortMode, PortForwardingState};

    #[test]
    fn port_forward_status_pulse_matches_rule_card_keyframes() {
        use super::{pf_pulse_opacity, PF_PULSE_PERIOD};
        assert_eq!(PF_PULSE_PERIOD.as_millis(), 2000);
        for (phase, expected) in [(0., 1.), (0.25, 0.75), (0.5, 0.5), (0.75, 0.75), (1., 1.)] {
            assert!((pf_pulse_opacity(phase) - expected).abs() < 0.001);
        }
        assert!(pf_pulse_opacity(0.125) > 0.9);
        assert_eq!(pf_pulse_opacity(0.125), pf_pulse_opacity(0.875));
    }

    #[test]
    fn port_forwarding_pending_is_scoped_to_the_rule_and_listener() {
        use netcatty_transport::types::{PortForwardRuntimeState, PortForwardStatus};
        let mut state = PortForwardingState::default();
        state.bulk_pending.insert("other".into());
        assert!(state.pending("other"));
        assert!(!state.pending("local"));
        state.live.insert("local".into(), PortForwardRuntimeState {
            rule_id: "local".into(), generation: 7, status: PortForwardStatus::Connecting,
            error: None, bound_port: None, active_connections: 0, bytes_sent: 0, bytes_received: 0,
        });
        state.pending_start.insert("local".into(), 7);
        assert!(state.pending("local"));
        state.live.get_mut("local").unwrap().status = PortForwardStatus::Error;
        assert!(!state.pending("local"), "an immediate retry must remain possible");
        state.pending_stop.insert("local".into(), Some(7));
        assert!(state.pending("local"));
        state.live.get_mut("local").unwrap().generation = 8;
        assert!(!state.pending("local"), "old stop cannot disable a new listener");
    }

    #[test]
    fn port_forwarding_badges_match_chromium_colors() {
        use crate::theme::{AppearanceStore, ResolvedThemeMode};
        let light = AppearanceStore::new(ResolvedThemeMode::Light).tokens();
        let dark = AppearanceStore::new(ResolvedThemeMode::Dark).tokens();
        for (kind, stopped, running, night) in [
            (ForwardRuleType::Local, 0x0084d1, 0x00a6f4, 0x00bcff),
            (ForwardRuleType::Remote, 0x4f39f6, 0x615fff, 0x7c86ff),
            (ForwardRuleType::Dynamic, 0x7f22fe, 0x8e51ff, 0xa684ff),
        ] {
            assert_eq!(kind.well_colors(false, &light).0, gpui_kit::rgb(stopped).into());
            assert_eq!(kind.well_colors(true, &light).0, gpui_kit::rgb(running).into());
            assert_eq!(kind.well_colors(false, &dark).0, gpui_kit::rgb(night).into());
        }
    }

    #[test]
    fn port_forwarding_search_matches_only_rule_fields_and_sorts_labels_by_locale() {
        let mut state = PortForwardingState::default();
        for label in ["Zoo", "Écho"] {
            state.rules.push(super::PortForwardRuleItem {
                id: label.into(),
                label: label.into(),
                rule_type: ForwardRuleType::Local,
                host_label: "Relay".into(),
                host_id: Some("relay".into()),
                bind_addr: "127.0.0.1".into(),
                local_port: 1080,
                created_at: 1,
                remote_target: Some("DB.Example:5432".into()),
                active: false,
                auto_start: false,
            });
        }
        for query in ["relay", "127.0.0.1", "example:5432", " db", "local "] {
            assert!(state.filtered_rules(query).is_empty(), "{query}");
        }
        for query in ["LoCaL", "108", "db.example", "543", " \u{feff} "] {
            assert_eq!(state.filtered_rules(query).len(), 2, "{query}");
        }
        assert_eq!(state.filtered_rules("écho").len(), 1);
        state.sort_mode = PortForwardSortMode::Az;
        assert_eq!(state.filtered_rules("")[0].label, "Écho");
        state.sort_mode = PortForwardSortMode::Za;
        assert_eq!(state.filtered_rules("")[0].label, "Zoo");
    }

    #[test]
    fn port_forwarding_default_has_zero_demo_fixtures() {
        let state = PortForwardingState::default();
        assert!(state.rules.is_empty());
        assert!(state.rule_auto_reconnect.is_empty());
        assert!(state.draft_host.is_empty());
        assert!(state.known_host_choices().is_empty());
    }

    #[test]
    fn port_forwarding_new_menu_toggles_and_closes_on_dismiss() {
        let mut state = PortForwardingState::default();
        assert!(!state.new_menu_open);
        state.apply(PortForwardAction::ToggleNewMenu);
        assert!(state.new_menu_open);
        state.apply(PortForwardAction::ToggleNewMenu);
        assert!(!state.new_menu_open);
        state.apply(PortForwardAction::ToggleNewMenu);
        state.apply(PortForwardAction::ClosePopovers);
        assert!(!state.new_menu_open);
    }

    #[test]
    fn port_forwarding_bulk_controls_and_create() {
        let mut state = PortForwardingState::default();
        state.apply(PortForwardAction::OpenCreate);
        state.apply(PortForwardAction::SelectDraftType(ForwardRuleType::Dynamic));
        state.hosts.push(("relay".into(), "Relay".into()));
        state.apply(PortForwardAction::SaveDraftWith {
            label: String::new(),
            bind_addr: "127.0.0.1".into(),
            local_port: "1080".into(),
            remote_host: String::new(),
            remote_port: String::new(),
            ssh_host: "relay".into(),
            auto_start: false,
            auto_reconnect: false,
        });
        assert_eq!(state.rules.len(), 1);
        state.apply(PortForwardAction::StartAll);
        assert!(state.rules.iter().all(|r| !r.active));
        state.apply(PortForwardAction::StopAll);
        assert!(state.rules.iter().all(|r| !r.active));
    }

    #[test]
    fn port_forwarding_sort_and_view_toggle() {
        let mut state = PortForwardingState::default();
        assert_eq!(state.sort_mode, PortForwardSortMode::Manual);
        state.apply(PortForwardAction::CycleSortMode);
        assert_eq!(state.sort_mode, PortForwardSortMode::Az);
        state.apply(PortForwardAction::ToggleListMode);
        assert!(state.list_mode);
    }

    #[test]
    fn port_forwarding_save_draft_with_inputs_and_switches() {
        let mut state = PortForwardingState::default();
        state.apply(PortForwardAction::OpenCreateOfType(ForwardRuleType::Local));
        state
            .hosts
            .push(("host-id".into(), "bastion.example.com".into()));
        state.apply(PortForwardAction::SaveDraftWith {
            label: "Redis Cache".into(),
            bind_addr: "127.0.0.1".into(),
            local_port: "16379".into(),
            remote_host: "10.0.1.9".into(),
            remote_port: "6379".into(),
            ssh_host: "host-id".into(),
            auto_start: true,
            auto_reconnect: true,
        });
        assert_eq!(state.rules.len(), 1);
        let created = state.rules.last().unwrap();
        assert_eq!(created.label, "Redis Cache");
        assert_eq!(created.local_port, 16379);
        assert_eq!(created.remote_target.as_deref(), Some("10.0.1.9:6379"));
        assert_eq!(created.host_label, "bastion.example.com");
        assert!(created.auto_start);
        assert_eq!(state.rule_auto_reconnect.get(&created.id), Some(&true));
    }

    #[test]
    fn port_forwarding_new_rule_replaces_editor_picker_and_selects_only_after_save() {
        use PortForwardAction::*;
        let mut state = PortForwardingState::default();
        state.hosts.push(("relay".into(), "Relay".into()));
        let save = |label: &str, port: &str| SaveDraftWith {
            label: label.into(),
            bind_addr: "127.0.0.1".into(),
            local_port: port.into(),
            remote_host: String::new(),
            remote_port: String::new(),
            ssh_host: "relay".into(),
            auto_start: false,
            auto_reconnect: false,
        };
        state.apply(OpenCreateOfType(ForwardRuleType::Dynamic));
        state.apply(save("First", "1080"));
        let first = state.rules[0].id.clone();
        assert_eq!(state.selected_id.as_ref(), Some(&first));
        state.apply(OpenEdit(first.clone()));
        state.apply(save("", "1080"));
        assert!(state.rules[0].label.is_empty());

        state.apply(OpenEdit(first));
        state.apply(OpenHostPicker);
        assert!(state.host_picker.is_some());
        state.apply(OpenCreateOfType(ForwardRuleType::Dynamic));
        assert!(state.host_picker.is_none());
        assert!(state.editing_id.is_none());
        assert!(state.selected_id.is_none());
        state.apply(save("", "0"));
        assert!(state.selected_id.is_none());
        state.apply(save("", "1081"));
        assert_eq!(state.rules.len(), 2);
        assert_eq!(state.rules[1].label, "SOCKS:1081");
        assert_eq!(state.selected_id.as_ref(), Some(&state.rules[1].id));
    }

    #[test]
    fn vault230_pf_status_dot_covers_all_five_states_and_pulse() {
        use netcatty_transport::types::PortForwardStatus;
        let ui = super::to_ui_tokens(
            &crate::theme::AppearanceStore::new(crate::theme::ResolvedThemeMode::Dark).tokens(),
        );
        assert!(!super::pf_status_dot_style(Some(PortForwardStatus::Active), true, true, ui).1);
        assert!(super::pf_status_dot_style(Some(PortForwardStatus::Connecting), false, true, ui).1);
        assert!(super::pf_status_dot_style(Some(PortForwardStatus::Reconnecting), false, true, ui).1);
        assert!(!super::pf_status_dot_style(Some(PortForwardStatus::Error), false, false, ui).1);
        let (unk_col, unk_pulse) =
            super::pf_status_dot_style(Some(PortForwardStatus::Inactive), false, true, ui);
        assert!(unk_pulse);
        assert_eq!(unk_col, ui.muted_foreground.alpha(0.60));
        let (inact_col, inact_pulse) =
            super::pf_status_dot_style(Some(PortForwardStatus::Inactive), false, false, ui);
        assert!(!inact_pulse);
        assert_eq!(inact_col, ui.muted_foreground.alpha(0.40));
    }
}

