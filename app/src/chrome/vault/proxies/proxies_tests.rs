use super::*;

#[cfg(test)]
mod tests {
    use super::{
        PendingProxyDelete, ProxiesAction, ProxiesState, ProxyIdentityOption, ProxyKind,
        ProxyProfileItem, ProxyValidationError, format_proxy_card_summary,
        has_incomplete_proxy_identity, has_missing_proxy_identity,
        has_unreadable_proxy_credential, is_valid_proxy_port, validate_proxy_draft,
    };

    #[test]
    fn openvpn_requires_local_file_instead_of_port_and_keeps_path_out_of_cards() {
        let validate = |s: &str| validate_proxy_draft("Office", ProxyKind::OpenVpn, s, "", "", None, "", "", &[]);
        let path = std::env::temp_dir().join("private office.OVPN").display().to_string();
        assert_eq!(validate(&path).unwrap(), path);
        assert_eq!(validate("office.ovpn"), Err(ProxyValidationError::InvalidVpnFile));
        assert_eq!(validate(&format!("{path}.txt")), Err(ProxyValidationError::InvalidVpnFile));
        let profile = ProxyProfileItem {
            id: "office".into(), name: "Office".into(), kind: ProxyKind::OpenVpn,
            endpoint: path, has_auth: false, is_global_default: false,
        };
        assert_eq!(format_proxy_card_summary(&profile), "OpenVPN");
    }

    #[test]
    fn proxy_numeric_ports_and_search_use_the_original_config_fields() {
        let validate = |port| validate_proxy_draft("A", ProxyKind::Http, "::1", port, "", None, "", "", &[]);
        for raw in ["", "0"] {
            assert_eq!(validate(raw), Err(ProxyValidationError::Required));
        }
        for raw in ["65536", "1.5", "NaN", "1e900"] {
            assert_eq!(validate(raw), Err(ProxyValidationError::InvalidPort));
        }
        assert_eq!(validate("80.0").unwrap(), "::1:80");
        let mut item = ProxyProfileItem {
            id: "a".into(),
            name: "Office".into(),
            kind: ProxyKind::Http,
            endpoint: validate("8.123e3").unwrap(),
            has_auth: false,
            is_global_default: false,
        };
        assert_eq!(item.endpoint, "::1:8123");
        assert!(item.matches_query("::1"));
        assert!(item.matches_query("office"));
        assert!(item.matches_query("http"));
        assert!(!item.matches_query("8123"));
        item.kind = ProxyKind::ProxyCommand;
        item.endpoint = "nc %h:8123".into();
        assert!(item.matches_query("8123"));
        assert!(item.matches_query("command"));
        assert!(!item.matches_query("proxy"));
    }

    #[test]
    fn proxies_default_has_zero_demo_fixtures() {
        let state = ProxiesState::default();
        assert!(state.profiles.is_empty());
        assert!(state.profile_usernames.is_empty());
        assert!(state.profile_passwords.is_empty());
        assert!(state.profile_identity_ids.is_empty());
    }

    #[test]
    fn proxy_port_validation_and_command_summary_privacy_match_official() {
        assert!(is_valid_proxy_port(1));
        assert!(is_valid_proxy_port(65535));
        assert!(!is_valid_proxy_port(0));
        assert!(!is_valid_proxy_port(65536));

        let cmd_profile = ProxyProfileItem {
            id: "cmd-1".into(),
            name: "Tunnel Proxy".into(),
            kind: ProxyKind::ProxyCommand,
            endpoint: "cloudflared access ssh --hostname %h --token secret".into(),
            has_auth: false,
            is_global_default: false,
        };
        let summary = format_proxy_card_summary(&cmd_profile);
        assert_eq!(summary, "ProxyCommand");
        assert!(!summary.contains("secret"));
        assert!(!summary.contains("cloudflared"));

        // SaveDraftWith must reject out-of-range ports and keep the aside open with error message
        let mut state = ProxiesState::default();
        state.apply(ProxiesAction::OpenCreate);
        state.apply(ProxiesAction::SelectDraftKind(ProxyKind::Http));
        state.apply(ProxiesAction::SaveDraftWith {
            name: "Bad Port".into(),
            host: "127.0.0.1".into(),
            port: "70000".into(),
            username: String::new(),
            password: String::new(),
            command: String::new(),
            is_global_default: false,
        });
        assert!(state.profiles.is_empty());
        assert!(state.aside_open);
        assert_eq!(
            state.validation_error,
            Some(ProxyValidationError::InvalidPort)
        );

        // Blank name / blank host / blank ProxyCommand rejected
        assert_eq!(
            validate_proxy_draft("", ProxyKind::Http, "127.0.0.1", "8080", "", None, "", "", &[]),
            Err(ProxyValidationError::Required)
        );
        assert_eq!(
            validate_proxy_draft("Test", ProxyKind::ProxyCommand, "", "", "   ", None, "", "", &[]),
            Err(ProxyValidationError::Required)
        );
    }

    #[test]
    fn proxy_identity_validation_and_selection_match_official() {
        // Ported from `ProxyProfilesManager.test.tsx:122-225` & `domain/proxyProfiles.ts`
        let complete = ProxyIdentityOption {
            id: "ident-ok".into(),
            label: "Corp Proxy User".into(),
            username: "proxyuser".into(),
            password: Some("s3cr3t".into()),
        };
        let incomplete = ProxyIdentityOption {
            id: "ident-nopass".into(),
            label: "Key Only".into(),
            username: "proxyuser".into(),
            password: None,
        };
        let unreadable = ProxyIdentityOption {
            id: "ident-enc".into(),
            label: "Locked".into(),
            username: "proxyuser".into(),
            password: Some("enc:v1:djEwdGVzdAAAAAAAAAAAAAAAAA==".into()),
        };
        let list = vec![complete, incomplete, unreadable];

        assert!(has_missing_proxy_identity(Some("ident-gone"), &list));
        assert!(!has_missing_proxy_identity(Some("ident-ok"), &list));
        assert!(has_incomplete_proxy_identity(Some("ident-nopass"), &list));
        assert!(!has_incomplete_proxy_identity(Some("ident-ok"), &list));
        assert!(has_unreadable_proxy_credential(Some("ident-enc"), None, None, &list));
        assert!(!has_unreadable_proxy_credential(Some("ident-ok"), None, None, &list));

        let mut state = ProxiesState::default();
        state.available_identities = list;
        state.apply(ProxiesAction::OpenCreate);
        state.apply(ProxiesAction::SelectDraftKind(ProxyKind::Socks5));
        state.apply(ProxiesAction::SelectDraftIdentity(Some("ident-ok".into())));
        state.apply(ProxiesAction::SaveDraftWith {
            name: "Corp SOCKS".into(),
            host: "10.0.0.2".into(),
            port: "1080".into(),
            username: "stale-user".into(),
            password: "stale-password".into(),
            command: String::new(),
            is_global_default: false,
        });
        assert_eq!(state.profiles.len(), 1);
        let id = state.profiles[0].id.clone();
        assert_eq!(state.profile_identity_ids.get(&id).map(String::as_str), Some("ident-ok"));
        // Stale manual credentials must be stripped when identityId is set
        assert!(!state.profile_usernames.contains_key(&id));
        assert!(!state.profile_passwords.contains_key(&id));
    }

    #[test]
    fn proxy_delete_confirmation_and_duplicate() {
        let mut state = ProxiesState::default();
        state.apply(ProxiesAction::OpenCreate);
        state.apply(ProxiesAction::SelectDraftKind(ProxyKind::Http));
        state.apply(ProxiesAction::SaveDraftWith {
            name: "Edge Proxy".into(),
            host: "10.0.0.5".into(),
            port: "8080".into(),
            username: "alice".into(),
            password: "pw".into(),
            command: String::new(),
            is_global_default: true,
        });
        let id = state.profiles[0].id.clone();
        state.profile_usage_counts.insert(id.clone(), 3);

        // Duplicate clears global default on copy
        state.apply(ProxiesAction::Duplicate{id:id.clone(),copy_name:"Edge Proxy Copy".into()});
        assert_eq!(state.profiles.len(), 2);
        assert_eq!(state.profiles[1].name, "Edge Proxy Copy");
        assert!(!state.profiles[1].is_global_default);

        // Delete requires confirmation and carries usage count
        state.apply(ProxiesAction::RequestDelete(id.clone()));
        assert_eq!(
            state.pending_delete,
            Some(PendingProxyDelete {
                id: id.clone(),
                name: "Edge Proxy".into(),
                usage_count: 3,
            })
        );
        state.apply(ProxiesAction::CancelDelete);
        assert_eq!(state.profiles.len(), 2);

        state.apply(ProxiesAction::RequestDelete(id));
        state.apply(ProxiesAction::ConfirmPendingDelete);
        assert_eq!(state.profiles.len(), 1);
        assert!(state.profiles.iter().all(|p| !p.is_global_default));
    }

    #[test]
    fn proxy_default_switch_and_create() {
        let mut state = ProxiesState::default();
        state.apply(ProxiesAction::OpenCreate);
        state.apply(ProxiesAction::SelectDraftKind(ProxyKind::Http));
        state.apply(ProxiesAction::SaveDraftWith {
            name: "Test".into(),
            host: "example.invalid".into(),
            port: "8080".into(),
            username: String::new(),
            password: String::new(),
            command: String::new(),
            is_global_default: false,
        });
        assert_eq!(state.profiles.len(), 1);
        let first_id = state.profiles[0].id.clone();
        state.apply(ProxiesAction::SetGlobalDefault(first_id));
        assert_eq!(
            state
                .profiles
                .iter()
                .filter(|p| p.is_global_default)
                .count(),
            1
        );
    }

    #[test]
    fn proxy_view_mode_and_search_cycle() {
        let mut state = ProxiesState::default();
        assert!(!state.list_mode);
        state.apply(ProxiesAction::ToggleListMode);
        assert!(state.list_mode);
        state.apply(ProxiesAction::SetSearchQuery("socks5".into()));
        assert_eq!(state.search_query, "socks5");
        state.apply(ProxiesAction::ClearSearch);
        assert!(state.search_query.is_empty());
    }

    #[test]
    fn proxy_save_draft_with_custom_inputs_updates_and_creates() {
        let mut state = ProxiesState::default();
        state.apply(ProxiesAction::OpenCreate);
        state.apply(ProxiesAction::SelectDraftKind(ProxyKind::Socks5));
        state.apply(ProxiesAction::SaveDraftWith {
            name: "Office Proxy".into(),
            host: "10.0.0.5".into(),
            port: "1088".into(),
            username: "alice".into(),
            password: "secret".into(),
            command: String::new(),
            is_global_default: true,
        });
        assert_eq!(state.profiles.len(), 1);
        let created = state.profiles.last().unwrap();
        assert_eq!(created.name, "Office Proxy");
        assert_eq!(created.endpoint, "10.0.0.5:1088");
        assert!(created.has_auth);
        assert!(created.is_global_default);
        assert_eq!(
            state.profile_passwords.get(&created.id).map(String::as_str),
            Some("secret")
        );
    }

    #[test]
    fn proxy_aside_title_matches_draft_label_or_new_title() {
        assert_eq!(
            super::proxy_aside_title("", "New Proxy Profile"),
            "New Proxy Profile"
        );
        assert_eq!(
            super::proxy_aside_title("Corp SOCKS", "New Proxy Profile"),
            "Corp SOCKS"
        );
    }
}
