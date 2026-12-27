use super::*;

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use super::*;

    #[derive(Clone)]
    struct FakeConn {
        id: String,
        healthy: Arc<AtomicBool>,
        closed: Arc<AtomicUsize>,
        banner: String,
    }

    impl FakeConn {
        fn new(id: &str) -> Self {
            Self::with_banner(id, "SSH-2.0-OpenSSH_9.6p1")
        }

        fn with_banner(id: &str, banner: &str) -> Self {
            Self {
                id: id.to_string(),
                healthy: Arc::new(AtomicBool::new(true)),
                closed: Arc::new(AtomicUsize::new(0)),
                banner: banner.to_string(),
            }
        }

        fn destroy_socket(&self) {
            self.healthy.store(false, Ordering::Release);
        }

        fn close_count(&self) -> usize {
            self.closed.load(Ordering::Acquire)
        }
    }

    impl PoolConnection for FakeConn {
        fn is_healthy(&self) -> bool {
            self.healthy.load(Ordering::Acquire)
        }

        fn remote_ssh_version(&self) -> String {
            self.banner.clone()
        }

        fn close_connection(&self, _reason: &str) {
            self.healthy.store(false, Ordering::Release);
            self.closed.fetch_add(1, Ordering::AcqRel);
        }
    }

    struct FakeHop {
        closed: Arc<AtomicUsize>,
    }

    impl ChainHopHandle for FakeHop {
        fn close_hop(&self, _reason: &str) {
            self.closed.fetch_add(1, Ordering::AcqRel);
        }
    }

    fn base_endpoint() -> PoolEndpointInput {
        PoolEndpointInput {
            host_id: "host-1".into(),
            hostname: "example.com".into(),
            port: 22,
            username: "alice".into(),
            protocol: "ssh".into(),
            verify_host_keys: true,
            ..Default::default()
        }
    }

    #[test]
    fn default_idle_ttl_is_five_minutes() {
        assert_eq!(DEFAULT_SSH_TRANSPORT_IDLE_TTL_MS, 5 * 60_000);
        assert_eq!(DEFAULT_MAX_IDLE_SSH_TRANSPORTS, 24);
    }

    #[test]
    fn canonical_endpoint_digest_covers_credentials_proxy_jump_and_policy() {
        let ep1 = normalize_endpoint(&base_endpoint()).unwrap();
        let k1 = build_endpoint_key(&ep1);

        // Changing host_id isolates vault profiles.
        let mut ep_other_host = base_endpoint();
        ep_other_host.host_id = "host-2".into();
        assert_ne!(k1, build_endpoint_key(&normalize_endpoint(&ep_other_host).unwrap()));

        // Rotating password changes auth fingerprint.
        let mut ep_pw = base_endpoint();
        ep_pw.auth_method = "password".into();
        ep_pw.password = "secret-a".into();
        let mut ep_pw2 = ep_pw.clone();
        ep_pw2.password = "secret-b".into();
        let n_pw1 = normalize_endpoint(&ep_pw).unwrap();
        let n_pw2 = normalize_endpoint(&ep_pw2).unwrap();
        assert_ne!(n_pw1.auth_fingerprint, n_pw2.auth_fingerprint);
        assert!(!n_pw1.auth_fingerprint.contains("secret-a"));

        // Rotating proxy changes proxy_fingerprint.
        let mut ep_proxy = base_endpoint();
        ep_proxy.proxy = Some(ProxyConfig {
            kind: crate::types::ProxyKind::Http,
            host: "proxy.local".into(),
            port: 8080,
            command: None,
            username: Some("u".into()),
            password: Some("p".into()),
        });
        assert_ne!(k1, build_endpoint_key(&normalize_endpoint(&ep_proxy).unwrap()));

        // Adding jump host changes jump_fingerprint.
        let mut ep_jump = base_endpoint();
        ep_jump.jump_hosts.push(PoolEndpointInput {
            hostname: "bastion.local".into(),
            port: 22,
            username: "jump".into(),
            verify_host_keys: true,
            ..Default::default()
        });
        assert_ne!(k1, build_endpoint_key(&normalize_endpoint(&ep_jump).unwrap()));

        // Keepalive policy change changes endpoint key.
        let mut ep_ka = base_endpoint();
        ep_ka.keepalive_interval_secs = Some(30);
        assert_ne!(k1, build_endpoint_key(&normalize_endpoint(&ep_ka).unwrap()));
    }

    #[test]
    fn jump_keepalive_changes_isolate_existing_and_pending_routes() {
        let pool = SshTransportPool::<FakeConn>::new(0, 4);
        let hop = SshConnectConfig {
            hostname: "bastion.example".into(),
            keepalive_interval_secs: 10,
            keepalive_count_max: 3,
            ..Default::default()
        };
        let config = SshConnectConfig {
            hostname: "target.example".into(),
            jump_chain: vec![hop],
            ..Default::default()
        };
        let original = build_connection_reuse_endpoint(&config, &[], false);
        let original_endpoint = normalize_endpoint(&original).unwrap();
        let DialCoordination::Leader { dial_id, .. } = pool
            .begin_transport_dial(&original, ReuseKind::Channel)
            .unwrap()
        else {
            panic!("expected cold start");
        };
        let variants = [(0, 3), (10, 5), (30, 3)].map(|(interval, count)| {
            let mut changed = config.clone();
            changed.jump_chain[0].keepalive_interval_secs = interval;
            changed.jump_chain[0].keepalive_count_max = count;
            build_connection_reuse_endpoint(&changed, &[], false)
        });
        for changed in &variants {
            let DialCoordination::Leader { dial_id, .. } = pool
                .begin_transport_dial(changed, ReuseKind::Channel)
                .unwrap()
            else {
                panic!("a different bastion keepalive policy joined the old handshake");
            };
            pool.fail_transport_dial(&dial_id, "fixture");
        }
        let transport = pool.create_transport(
            FakeConn::new("route"),
            vec![],
            Some(original_endpoint),
            None,
        );
        assert!(pool.complete_transport_dial(&dial_id, transport.clone()));
        let (_, lease) = pool
            .borrow_transport(&transport.id, LeaseKind::Sftp, None, false, None)
            .unwrap();
        for kind in [ReuseKind::Channel, ReuseKind::Shell] {
            assert!(pool.find_transport_by_endpoint(&original, kind).is_some());
            for changed in &variants {
                assert!(pool.find_transport_by_endpoint(changed, kind).is_none());
            }
        }
        assert!(pool.return_transport(&lease).idle);
        for changed in &variants {
            assert!(pool.find_transport_by_endpoint(changed, ReuseKind::Channel).is_none());
        }
        assert!(pool.find_transport_by_endpoint(&original, ReuseKind::Channel).is_some());
    }

    #[test]
    fn asymmetric_agent_forwarding_and_single_channel_isolation() {
        let mut ep_fwd = base_endpoint();
        ep_fwd.agent_forwarding = true;
        ep_fwd.forwarding_agent_socket = "/tmp/agent-a.sock".into();
        let n_fwd = normalize_endpoint(&ep_fwd).unwrap();

        let mut ep_nofwd = base_endpoint();
        ep_nofwd.agent_forwarding = false;
        let n_nofwd = normalize_endpoint(&ep_nofwd).unwrap();

        // Channel reuse is asymmetric: channel without ForwardAgent MAY reuse a ForwardAgent transport.
        assert!(endpoint_allows_reuse(&n_nofwd, &n_fwd, ReuseKind::Channel));
        // A transport without ForwardAgent NEVER satisfies an agentForwarding=true request.
        assert!(!endpoint_allows_reuse(&n_fwd, &n_nofwd, ReuseKind::Channel));
        // Shell reuse requires exact agentForwarding match.
        assert!(!endpoint_allows_reuse(&n_nofwd, &n_fwd, ReuseKind::Shell));
        assert!(!endpoint_allows_reuse(&n_fwd, &n_nofwd, ReuseKind::Shell));
        assert!(endpoint_allows_reuse(&n_fwd, &n_fwd, ReuseKind::Shell));

        // Different forwarding agent socket blocks shell reuse, allows channel reuse.
        let mut ep_fwd_b = ep_fwd.clone();
        ep_fwd_b.forwarding_agent_socket = "/tmp/agent-b.sock".into();
        let n_fwd_b = normalize_endpoint(&ep_fwd_b).unwrap();
        assert!(!endpoint_allows_reuse(&n_fwd_b, &n_fwd, ReuseKind::Shell));
        assert!(endpoint_allows_reuse(&n_fwd_b, &n_fwd, ReuseKind::Channel));

        // singleChannelSsh never matches reuse.
        let mut ep_single = base_endpoint();
        ep_single.single_channel_ssh = true;
        let n_single = normalize_endpoint(&ep_single).unwrap();
        assert!(!endpoint_allows_reuse(&n_single, &n_nofwd, ReuseKind::Channel));
        assert!(!endpoint_allows_reuse(&n_nofwd, &n_single, ReuseKind::Channel));
    }

    #[test]
    fn identity_file_content_rotation_invalidates_endpoint_key() {
        let dir = tempfile::tempdir().unwrap();
        let key_path = dir.path().join("id_ed25519");
        std::fs::write(&key_path, b"key-material-v1").unwrap();

        let mut ep = base_endpoint();
        ep.auth_method = "key".into();
        ep.identity_file_paths = vec![key_path.to_string_lossy().into_owned()];
        let k1 = build_endpoint_key(&normalize_endpoint(&ep).unwrap());

        std::fs::write(&key_path, b"key-material-v2").unwrap();
        let k2 = build_endpoint_key(&normalize_endpoint(&ep).unwrap());
        assert_ne!(k1, k2);
    }

    #[test]
    fn leases_idle_park_ttl_zero_positive_ttl_and_chain_connections_teardown() {
        let pool = SshTransportPool::<FakeConn>::new(5_000, 24);
        pool.set_test_clock_ms(1_000);
        let conn = FakeConn::new("c1");
        let hop1_closed = Arc::new(AtomicUsize::new(0));
        let hop2_closed = Arc::new(AtomicUsize::new(0));
        let chains: Vec<Box<dyn ChainHopHandle>> = vec![
            Box::new(FakeHop {
                closed: Arc::clone(&hop1_closed),
            }),
            Box::new(FakeHop {
                closed: Arc::clone(&hop2_closed),
            }),
        ];

        let ep = normalize_endpoint(&base_endpoint()).unwrap();
        let mut shell_holder = ConnectionLeaseHolder::new("tab-1", LeaseKind::Shell);
        let handle = pool
            .create_connection_ref(&mut shell_holder, conn.clone(), chains, Some(ep))
            .unwrap();

        // Acquire SFTP lease on the same transport.
        let mut sftp_holder = ConnectionLeaseHolder::new("sftp-1", LeaseKind::Sftp);
        pool.acquire_connection_ref(&mut sftp_holder, &handle.id).unwrap();
        assert_eq!(pool.get_transport_stats().leases, 2);

        // Transfer shell lease to new holder without changing count.
        let mut shell_holder_2 = ConnectionLeaseHolder::new("tab-1-live", LeaseKind::Shell);
        assert!(pool.transfer_connection_ref(&mut shell_holder, &mut shell_holder_2));
        assert_eq!(pool.get_transport_stats().leases, 2);
        assert!(shell_holder.lease_id.is_none());

        // Release shell lease: SFTP lease still active, transport & jump chain stay alive!
        assert!(!pool.release_connection_ref(&mut shell_holder_2));
        assert_eq!(pool.get_transport_stats().leases, 1);
        assert_eq!(conn.close_count(), 0);
        assert_eq!(hop1_closed.load(Ordering::Acquire), 0);
        assert_eq!(hop2_closed.load(Ordering::Acquire), 0);
        // Double release is an idempotent no-op.
        assert!(!pool.release_connection_ref(&mut shell_holder_2));
        assert_eq!(pool.get_transport_stats().leases, 1);

        // Release final SFTP lease: enters idle park (TTL = 5_000 ms), chain still alive.
        assert!(!pool.release_connection_ref(&mut sftp_holder));
        assert_eq!(pool.transport_state(&handle.id), Some(TransportState::Idle));
        assert_eq!(conn.close_count(), 0);
        assert_eq!(hop1_closed.load(Ordering::Acquire), 0);

        // Advance clock past TTL -> transport AND jump chain close exactly once.
        pool.set_test_clock_ms(6_500);
        pool.reap_expired_idle_for_tests();
        assert_eq!(pool.get_transport_stats().transports, 0);
        assert_eq!(conn.close_count(), 1);
        assert_eq!(hop1_closed.load(Ordering::Acquire), 1);
        assert_eq!(hop2_closed.load(Ordering::Acquire), 1);
    }

    #[tokio::test]
    async fn idle_timer_rearms_after_reborrow_and_expires_only_after_last_lease() {
        let pool = SshTransportPool::<FakeConn>::new(6_000, 2);
        let conn = FakeConn::new("shared");
        let mut shell = ConnectionLeaseHolder::new("tab", LeaseKind::Shell);
        let mut sftp = ConnectionLeaseHolder::new("browser", LeaseKind::Sftp);
        let ep = normalize_endpoint(&base_endpoint()).unwrap();
        let handle = pool
            .create_connection_ref(&mut shell, conn.clone(), vec![], Some(ep))
            .unwrap();
        let id = &handle.id;
        pool.acquire_connection_ref(&mut sftp, id).unwrap();
        pool.release_connection_ref(&mut shell);
        assert_eq!(pool.get_transport_stats().leases, 1);
        assert_eq!(pool.transport_state(id), Some(TransportState::Live));
        assert!(pool.inner.lock().transports_by_id[id].idle_timer_cancel.is_none());

        pool.release_connection_ref(&mut sftp);
        assert_eq!(pool.get_transport_stats().leases, 0);
        assert_eq!(pool.transport_state(id), Some(TransportState::Idle));
        let first = {
            let inner = pool.inner.lock();
            let entry = &inner.transports_by_id[id];
            assert_eq!(entry.idle_deadline_ms, Some(entry.idle_since_ms.unwrap() + 6_000));
            entry.idle_timer_cancel.clone().unwrap()
        };
        tokio::task::yield_now().await;
        assert!(!first.is_cancelled());
        pool.acquire_connection_ref(&mut sftp, id).unwrap();
        assert!(first.is_cancelled());
        assert_eq!(pool.transport_state(id), Some(TransportState::Live));
        assert_eq!(conn.close_count(), 0);

        // Exercise the runtime timer, not the synchronous test reaper.
        let start = tokio::time::Instant::now();
        pool.release_connection_ref(&mut sftp);
        assert_eq!(pool.get_transport_stats().leases, 0);
        let second = pool.inner.lock().transports_by_id[id].idle_timer_cancel.clone().unwrap();
        tokio::time::timeout(Duration::from_secs(15), second.cancelled())
            .await
            .expect("idle timer did not retire the transport");
        assert!(start.elapsed() >= Duration::from_secs(6));
        assert_eq!(pool.transport_state(id), None);
        assert_eq!(conn.close_count(), 1);
    }

    #[test]
    fn ttl_zero_parks_until_quit_and_lru_evicts_oldest_idle_only() {
        let pool = SshTransportPool::<FakeConn>::new(0, 2);
        pool.set_test_clock_ms(1_000);
        let mut handles = Vec::new();
        let mut conns = Vec::new();
        for i in 0..3 {
            let mut ep = base_endpoint();
            ep.host_id = format!("h-{i}");
            let conn = FakeConn::new(&format!("c-{i}"));
            let mut holder = ConnectionLeaseHolder::new(format!("s-{i}"), LeaseKind::Shell);
            let h = pool
                .create_connection_ref(&mut holder, conn.clone(), vec![], normalize_endpoint(&ep))
                .unwrap();
            pool.release_connection_ref(&mut holder);
            handles.push(h);
            conns.push(conn);
        }
        // Cap is 2, so c-0 was evicted while c-1 and c-2 remain idle.
        assert_eq!(conns[0].close_count(), 1);
        assert_eq!(conns[1].close_count(), 0);
        assert_eq!(conns[2].close_count(), 0);
        assert_eq!(pool.get_transport_stats().idle, 2);

        // set_default_idle_ttl_ms updates TTL and reschedules idle transports
        // preserving idle_since_ms (1_000): at t=1_500 with TTL=1_000, deadline is 2_000.
        pool.set_test_clock_ms(1_500);
        pool.set_default_idle_ttl_ms(1_000);
        pool.reap_expired_idle_for_tests();
        assert_eq!(pool.get_transport_stats().idle, 2);
        pool.set_test_clock_ms(2_500);
        pool.reap_expired_idle_for_tests();
        assert_eq!(pool.get_transport_stats().transports, 0);
    }

    #[tokio::test]
    #[ignore = "Requires OrbStack SSH lab on 127.0.0.1:22222"]
    async fn live_orbstack_pool_reuse_bounded_exec_and_pooled_sftp() {
        use crate::ssh::bounded_channel::BoundedChannelOpenOptions;
        use crate::ssh::transport_invalidation::invalidate_ssh_transport;
        use crate::ssh::{InMemoryHostKeyStore, SshClientConnection};
        use crate::types::{ExecOneShotOptions, HostKeyPolicy, SshAuthMethod, SshConnectConfig};

        let cfg = SshConnectConfig {
            hostname: "127.0.0.1".into(),
            port: 22222,
            username: "testuser".into(),
            auth_method: SshAuthMethod::Password,
            password: Some("netcatty-test-pw".into()),
            use_ssh_agent: false,
            host_key_policy: HostKeyPolicy::AcceptAll,
            connect_timeout_secs: 15,
            keepalive_interval_secs: 15,
            keepalive_count_max: 3,
            ..Default::default()
        };

        let store = Arc::new(InMemoryHostKeyStore::new());
        let (ev_tx, _ev_rx) = async_channel::bounded(64);
        let pool = SshTransportPool::<Arc<SshClientConnection>>::new(60_000, 24);

        let (conn1, lease1, tid1) = SshClientConnection::connect_or_reuse_on_pool(
            &pool,
            &cfg,
            store.clone(),
            &[],
            ev_tx.clone(),
            false,
            ReuseKind::Shell,
            LeaseKind::Shell,
            "live-tab-1",
            None,
        )
        .await
        .expect("live connect_or_reuse_on_pool must succeed");

        // 1. Bounded exec with stdin + EOF
        let echo = conn1
            .exec_one_shot_with_options(
                "cat",
                ExecOneShotOptions {
                    stdin: Some(b"hello-from-stdin".to_vec()),
                    ..Default::default()
                },
            )
            .await
            .expect("stdin exec must succeed");
        assert_eq!(echo.stdout, "hello-from-stdin");
        assert_eq!(echo.exit_code, 0);

        // 2. Bounded exec enforces output limit
        let limit_err = conn1
            .exec_one_shot_with_options(
                "dd if=/dev/zero bs=1024 count=2 2>/dev/null | tr '\\0' 'a'",
                ExecOneShotOptions {
                    max_output_bytes: Some(256),
                    ..Default::default()
                },
            )
            .await
            .expect_err("output limit must fail");
        assert!(limit_err.to_string().contains("SSH_EXEC_OUTPUT_LIMIT"));

        // 3. Bounded exec enforces run timeout with SIGKILL
        let timeout_err = conn1
            .exec_one_shot_with_options(
                "sleep 30",
                ExecOneShotOptions {
                    run_timeout_ms: Some(150),
                    ..Default::default()
                },
            )
            .await
            .expect_err("run timeout must fail");
        assert!(timeout_err.to_string().contains("SSH_EXEC_RUN_TIMEOUT"));

        // 4. Pooled SFTP channel borrows sftp lease on same transport
        let (sftp_ch, sftp_lease) = crate::ssh::session_sftp_dial::dial_session_sftp_on_pool(
            &pool,
            &tid1,
            "live-sftp-1",
            |c| async move {
                c.open_sftp_channel_bounded(BoundedChannelOpenOptions::sftp())
                    .await
            },
        )
        .await
        .expect("pooled SFTP open must succeed");
        assert_eq!(pool.get_transport_stats().leases, 2);
        let _ = sftp_ch.close().await;
        pool.return_transport(&sftp_lease);
        assert_eq!(pool.get_transport_stats().leases, 1);

        // 5. Return last lease -> idle park, then second connect reuses same transport without redialing!
        let ret = pool.return_transport(&lease1);
        assert!(ret.idle && !ret.ended);
        assert_eq!(pool.transport_state(&tid1), Some(TransportState::Idle));

        let (conn2, lease2, tid2) = SshClientConnection::connect_or_reuse_on_pool(
            &pool,
            &cfg,
            store,
            &[],
            ev_tx,
            false,
            ReuseKind::Shell,
            LeaseKind::Shell,
            "live-tab-2",
            None,
        )
        .await
        .expect("reused connect must succeed");
        assert_eq!(tid1, tid2);
        assert!(Arc::ptr_eq(&conn1, &conn2));
        assert_eq!(pool.transport_state(&tid2), Some(TransportState::Live));

        // 6. Invalidating transport marks it dead and evicts cleanly.
        assert!(invalidate_ssh_transport(&*conn2, "live-test-invalidate"));
        assert!(conn2.is_invalidated());
        pool.discard_transport(&tid2, "live-test-cleanup");
        pool.return_transport(&lease2);
        assert_eq!(pool.get_transport_stats().transports, 0);
    }

    #[tokio::test]
    async fn concurrent_compatible_dials_coalesce_and_share_one_handshake() {
        let pool = SshTransportPool::<FakeConn>::new(60_000, 24);
        let mut ep_fwd = base_endpoint();
        ep_fwd.agent_forwarding = true;
        let mut ep_chan = base_endpoint();
        ep_chan.agent_forwarding = false;

        let leader = pool
            .begin_transport_dial(&ep_fwd, ReuseKind::Shell)
            .unwrap();
        let dial_id = match leader {
            DialCoordination::Leader { dial_id, .. } => dial_id,
            _ => panic!("first caller must be leader"),
        };

        // Channel waiter joins ForwardAgent leader.
        let waiter = pool
            .begin_transport_dial(&ep_chan, ReuseKind::Channel)
            .unwrap();
        assert!(matches!(waiter, DialCoordination::Join { .. }));
        assert_eq!(pool.get_transport_stats().pending_dials, 1);

        let wait_task =
            tokio::spawn(async move { SshTransportPool::wait_for_transport_dial(waiter, None).await });

        let conn = FakeConn::new("shared-1");
        let transport = pool.create_transport(conn.clone(), vec![], normalize_endpoint(&ep_fwd), None);
        assert!(pool.complete_transport_dial(&dial_id, transport.clone()));

        let joined = wait_task.await.unwrap().expect("waiter must receive transport");
        assert_eq!(joined.id, transport.id);
        assert_eq!(joined.connection.id, "shared-1");
        assert_eq!(pool.get_transport_stats().pending_dials, 0);

        // Subsequent caller reuses immediately.
        let reused = pool
            .begin_transport_dial(&ep_chan, ReuseKind::Channel)
            .unwrap();
        assert!(matches!(reused, DialCoordination::Reuse { .. }));
    }

    #[test]
    fn find_transport_prefers_live_over_idle_evicts_destroyed_and_blocks_term_sshd_reuse() {
        let pool = SshTransportPool::<FakeConn>::new(60_000, 24);
        let ep_in = base_endpoint();
        let ep = normalize_endpoint(&ep_in).unwrap();

        // Transport 1: idle
        let c1 = FakeConn::new("idle-conn");
        let mut h1 = ConnectionLeaseHolder::new("s1", LeaseKind::Shell);
        let t1 = pool
            .create_connection_ref(&mut h1, c1.clone(), vec![], Some(ep.clone()))
            .unwrap();
        pool.release_connection_ref(&mut h1);

        // Transport 2: live
        let c2 = FakeConn::new("live-conn");
        let mut h2 = ConnectionLeaseHolder::new("s2", LeaseKind::Shell);
        let t2 = pool
            .create_connection_ref(&mut h2, c2.clone(), vec![], Some(ep.clone()))
            .unwrap();

        let chosen = pool
            .find_transport_by_endpoint(&ep_in, ReuseKind::Shell)
            .unwrap();
        assert_eq!(chosen.id, t2.id);

        // Destroy c2 socket -> lookup evicts c2 and falls back to healthy idle c1.
        c2.destroy_socket();
        let chosen2 = pool
            .find_transport_by_endpoint(&ep_in, ReuseKind::Shell)
            .unwrap();
        assert_eq!(chosen2.id, t1.id);

        // TERM-SSHD: closing last shell while SFTP holds lease sets allow_shell_reuse = false.
        let mut ep_bastion = base_endpoint();
        ep_bastion.host_id = "bastion".into();
        let c_term = FakeConn::with_banner("term-sshd", "SSH-2.0-TERM-SSHD-1.0");
        let mut sh = ConnectionLeaseHolder::new("sh", LeaseKind::Shell);
        let t_term = pool
            .create_connection_ref(&mut sh, c_term, vec![], normalize_endpoint(&ep_bastion))
            .unwrap();
        let mut sftp = ConnectionLeaseHolder::new("sftp", LeaseKind::Sftp);
        pool.acquire_connection_ref(&mut sftp, &t_term.id).unwrap();
        pool.release_connection_ref(&mut sh);

        assert!(pool
            .find_transport_by_endpoint(&ep_bastion, ReuseKind::Shell)
            .is_none());
        assert!(pool
            .find_transport_by_endpoint(&ep_bastion, ReuseKind::Channel)
            .is_some());
    }
}
