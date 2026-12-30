use super::*;

#[cfg(test)]
mod tests {
    use super::{
        KnownHostItem, KnownHostsAction, KnownHostsSortMode, KnownHostsState, KnownHostsTab,
        PendingKnownHostDelete, RdCertItem, format_host_port, truncate_fingerprint,
    };

    #[test]
    fn known_hosts_default_has_zero_demo_fixtures() {
        let state = KnownHostsState::default();
        assert!(state.ssh_hosts.is_empty());
        assert!(state.rd_certs.is_empty());
        assert!(!state.is_scanning);
        assert!(state.pending_delete.is_none());
    }

    #[test]
    fn known_hosts_convert_and_delete() {
        let mut state = KnownHostsState::default();
        state.ssh_hosts.push(KnownHostItem {
            id: "kh-1".into(),
            hostname: "bastion.example.com".into(),
            port: 22,
            key_type: "ssh-ed25519".into(),
            fingerprint: "SHA256:TestFingerprint".into(),
            order: None,
            discovered_at: 0,
            converted_to_host_id: None,
        });
        let converted = state.apply(KnownHostsAction::ConvertToHost("kh-1".into()));
        assert_eq!(converted, Some(("bastion.example.com".into(), 22)));
        state.apply(KnownHostsAction::RequestDeleteSshHost("kh-1".into()));
        assert_eq!(
            state.pending_delete,
            Some(PendingKnownHostDelete::SshHost("kh-1".into()))
        );
        assert_eq!(state.ssh_hosts.len(), 1);
        state.apply(KnownHostsAction::CancelDelete);
        assert!(state.pending_delete.is_none());
        assert_eq!(state.ssh_hosts.len(), 1);
        state.apply(KnownHostsAction::DeleteSshHost("kh-1".into()));
        assert!(state.ssh_hosts.is_empty());
        assert!(state.pending_delete.is_none());
    }

    #[test]
    fn known_hosts_converted_state_tracks_active_hosts() {
        let mut state = KnownHostsState::default();
        state.ssh_hosts.push(KnownHostItem {
            id: "kh-1".into(),
            hostname: "bastion.example.com".into(),
            port: 22,
            key_type: "ssh-ed25519".into(),
            fingerprint: "SHA256:TestFingerprint".into(),
            order: None,
            discovered_at: 0,
            converted_to_host_id: Some("host-uuid-1".into()),
        });
        state.set_active_host_ids(["host-uuid-1"]);
        assert!(state.is_converted(&state.ssh_hosts[0]));
        assert!(state.apply(KnownHostsAction::ConvertToHost("kh-1".into())).is_none());

        state.set_active_host_ids(std::iter::empty::<&str>());
        assert!(!state.is_converted(&state.ssh_hosts[0]));
        assert_eq!(
            state.apply(KnownHostsAction::ConvertToHost("kh-1".into())),
            Some(("bastion.example.com".into(), 22))
        );
    }

    #[test]
    fn known_hosts_tabs_sort_and_clear_certs() {
        let mut state = KnownHostsState::default();
        state.rd_certs.push(RdCertItem {
            id: "rdc-1".into(),
            hostname: "win-prod.local".into(),
            port: 3389,
            subject: "CN=win-prod.local".into(),
            sha256: "AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99".into(),
            expires: "2030-01-01".into(),
            details: Default::default(),
        });
        assert!(!state.list_mode);
        state.apply(KnownHostsAction::SelectTab(
            KnownHostsTab::RemoteDesktopCerts,
        ));
        assert_eq!(state.active_tab, KnownHostsTab::RemoteDesktopCerts);
        state.apply(KnownHostsAction::SetSortMode(KnownHostsSortMode::Az));
        assert_eq!(state.sort_mode, KnownHostsSortMode::Az);
        state.apply(KnownHostsAction::RequestDeleteRdCert("rdc-1".into()));
        assert_eq!(
            state.pending_delete,
            Some(PendingKnownHostDelete::RdCert("rdc-1".into()))
        );
        state.apply(KnownHostsAction::CancelDelete);
        assert_eq!(state.rd_certs.len(), 1);
        state.apply(KnownHostsAction::RequestClearAllRdCerts);
        assert_eq!(
            state.pending_delete,
            Some(PendingKnownHostDelete::ClearAllRdCerts)
        );
        state.apply(KnownHostsAction::ClearAllRdCerts);
        assert!(state.rd_certs.is_empty());
        assert!(state.pending_delete.is_none());
    }

    #[test]
    fn known_hosts_format_host_port_and_truncate_fingerprint_match_official() {
        assert_eq!(format_host_port("win-prod.local", 3389), "win-prod.local:3389");
        assert_eq!(format_host_port("::1", 5901), "[::1]:5901");
        assert_eq!(truncate_fingerprint("AA:BB:CC", 20), "AA:BB:CC");
        assert!(truncate_fingerprint("AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66", 20).contains('\u{2026}'));
    }

    #[test]
    fn known_hosts_live_search_set_and_clear() {
        let mut state = KnownHostsState::default();
        state.apply(KnownHostsAction::SetSearchQuery("ed25519".into()));
        assert_eq!(state.search_query, "ed25519");
        let rev_before = state.search_rev;
        state.apply(KnownHostsAction::ClearSearch);
        assert!(state.search_query.is_empty());
        assert_ne!(state.search_rev, rev_before);
    }

    #[test]
    fn known_hosts_rd_cert_supports_rdp_and_vnc_badges_and_expiry() {
        use super::{CertificateDetails, HostProtocol};
        use netcatty_domain::models::RemoteDesktopCert;
        let mk_cert = |protocol: &str, expires_at: Option<i64>| {
            let cert = RemoteDesktopCert {
                id: format!("{protocol}:[::1]:5901"),
                protocol: protocol.into(),
                hostname: "::1".into(),
                port: 5901,
                subject: "CN=desktop".into(),
                fingerprint_sha256: "AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66".into(),
                trusted_at: 1_700_000_000_000,
                expires_at,
                extras: Default::default(),
            };
            CertificateDetails::from(&cert)
        };

        let rdp = mk_cert("rdp", Some(1_000));
        assert_eq!(rdp.icon(), HostProtocol::Rdp);
        assert_eq!(rdp.badge_label(), "RDP");
        assert!(rdp.expiry.is_some_and(|ts| ts < 1_700_000_000_000));

        let vnc = mk_cert("VNC", Some(9_000_000_000_000));
        assert_eq!(vnc.icon(), HostProtocol::Vnc);
        assert_eq!(vnc.badge_label(), "VNC");
        assert!(vnc.expiry.is_some_and(|ts| ts > 1_700_000_000_000));

        let empty_proto = mk_cert("", None);
        assert_eq!(empty_proto.icon(), HostProtocol::Rdp);
        assert_eq!(empty_proto.badge_label(), "RDP");
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod window_editor_tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn note_source_rows_stay_at_24_px_when_font_size_changes() {
        struct SourceView(f32);
        impl Render for SourceView {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                VaultLiveCodeEditor::new("note.source", "# Heading\nbody", "", "plaintext", &UiTokens::dark_midnight())
                    .font_size(self.0)
            }
        }

        let scheduler = std::sync::Arc::new(test_scheduler::TestScheduler::new(
            test_scheduler::TestSchedulerConfig::with_seed(0),
        ));
        let mut app = TestAppContext::build(TestDispatcher::from_scheduler(scheduler), None);
        app.update(gpui_kit::init);
        let (view, ui) = app.add_window_view(|_, _| SourceView(14.0));
        for size in [14.0, 20.0] {
            ui.update(|window, cx| {
                view.update(cx, |view, cx| {
                    view.0 = size;
                    cx.notify();
                });
                window.draw(cx).clear(cx);
                let owner = window.window_handle().window_id();
                let editor = get_code_editor_entity(owner, "note.source", cx).unwrap();
                assert_eq!(editor.read(cx).line_height(), Some(px(24.0)));
                assert!(editor.read(cx).fold_candidates().is_empty());
            });
        }
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn vault_note_editor_modes_keep_window_drafts_after_another_editor_closes() {
        let scheduler = std::sync::Arc::new(test_scheduler::TestScheduler::new(
            test_scheduler::TestSchedulerConfig::with_seed(0),
        ));
        let mut app = TestAppContext::build(TestDispatcher::from_scheduler(scheduler), None);
        app.update(gpui_kit::init);
        let mut peer_app = app.clone();
        let first = app.add_empty_window();
        let second = peer_app.add_empty_window();
        let register = |w: &mut Window, cx: &mut App, content: &str| {
            VaultEditorRegistry::ensure_textarea("note.plain", content, "", w, cx);
            VaultEditorRegistry::ensure_code_editor("note.source", content, "", "markdown", true, w, cx);
            VaultEditorRegistry::ensure_block_editor("note.preview", content, false, w, cx);
            w.window_handle().window_id()
        };
        let a = first.update(|w, cx| register(w, cx, "first"));
        let b = second.update(|w, cx| register(w, cx, "second"));
        second.update(|_, cx| {
            for key in ["note.plain", "note.source", "note.preview"] {
                assert_eq!(VaultEditorRegistry::value(a, key, cx).as_deref(), Some("first"));
                assert_eq!(VaultEditorRegistry::value(b, key, cx).as_deref(), Some("second"));
            }
            VaultEditorRegistry::remove_prefix(a, "note.", cx);
            assert!(VaultEditorRegistry::get_block_editor(a, "note.preview", cx).is_none());
            assert!(VaultEditorRegistry::get_block_editor(b, "note.preview", cx).is_some());
        });
        first.update(|w, _| w.remove_window());
        second.run_until_parked();
        second.update(|_, cx| {
            assert!(WindowState::<VaultEditorRegistry>::get(a, cx).is_none());
            assert_eq!(VaultEditorRegistry::value(b, "note.preview", cx).as_deref(), Some("second"));
        });
        peer_app.quit();
    }

    #[::core::prelude::v1::test]
    fn notes_block_editor_evicts_stale_note_body_entries_on_switch() {
        let scheduler = std::sync::Arc::new(test_scheduler::TestScheduler::new(
            test_scheduler::TestSchedulerConfig::with_seed(0),
        ));
        let mut app = TestAppContext::build(TestDispatcher::from_scheduler(scheduler), None);
        app.update(gpui_kit::init);
        let win = app.add_empty_window();
        win.update(|w, cx| {
            let owner = w.window_handle().window_id();
            VaultEditorRegistry::ensure_block_editor("vault.notes.body.n1.0.live", "note 1", false, w, cx);
            assert!(VaultEditorRegistry::get_block_editor(owner, "vault.notes.body.n1.0.live", cx).is_some());
            VaultEditorRegistry::ensure_block_editor("vault.notes.body.n2.1.live", "note 2", false, w, cx);
            assert!(VaultEditorRegistry::get_block_editor(owner, "vault.notes.body.n1.0.live", cx).is_none());
            assert!(VaultEditorRegistry::get_block_editor(owner, "vault.notes.body.n2.1.live", cx).is_some());
            VaultEditorRegistry::ensure_block_editor("vault.notes.body.n1.2.live", "note 1 v2", false, w, cx);
            assert!(VaultEditorRegistry::get_block_editor(owner, "vault.notes.body.n2.1.live", cx).is_none());
            assert_eq!(
                VaultEditorRegistry::value(owner, "vault.notes.body.n1.2.live", cx).as_deref(),
                Some("note 1 v2")
            );
        });
        app.quit();
    }
}
