use super::super::interactions::drop_files;
use super::*;
use crate::chrome::overlays::{ToastHub, ToastKind};

#[::core::prelude::v1::test]
fn terminal_drop_rejects_compose_directory_after_failed_probe_then_uses_live_osc7() {
    exercise_ssh_sidebar(Scenario::ComposeDrop);
}

#[::core::prelude::v1::test]
fn network_device_drop_skips_rz_and_exec_and_requires_a_live_shell_report() {
    exercise_ssh_sidebar(Scenario::NetworkDrop);
}

pub(super) fn exercise(
    ui: &mut VisualTestContext,
    shell: &Entity<NetcattyShell>,
    tab: &str,
    interactive: async_channel::Receiver<(ChannelId, server::Handle)>,
    probes: async_channel::Receiver<(ChannelId, server::Handle)>,
    listings: async_channel::Receiver<String>,
    network: bool,
) {
    let rt = ui.read(TokioRuntime::handle);
    let (pty, peer) = interactive.try_recv().unwrap();
    let (sid, terminal) = ui.update(|_, cx| {
        let sessions = &shell.read(cx).workspace_controller;
        let sid = sessions.focused_session_id(tab, cx).unwrap();
        let terminal = sessions.sessions.get_session(&sid).unwrap();
        terminal.update(cx, |t, cx| {
            assert!(t.file_drop_policy.uses_source_ssh);
            t.compose.context_chips_enabled = true;
            t.refresh_compose_context(false, cx);
        });
        (sid, terminal)
    });
    // Let Compose receive an actual backend sample. No shell report has
    // established that this is still the interactive directory at drop time.
    until(ui, "Compose directory probe", |_| !probes.is_empty());
    let (id, request) = probes.try_recv().unwrap();
    rt.block_on(async {
        request
            .data(id, bytes::Bytes::from_static(b"/home/compose-only\n"))
            .await
            .unwrap();
        request.eof(id).await.unwrap();
    });
    until(
        ui,
        "Compose sample without live terminal provenance",
        |ui| {
            ui.read(|cx| {
                let t = terminal.read(cx);
                t.live_cwd() == Some("/home/compose-only")
                    && t.trusted_cwd_for_files().is_none()
                    && t.renderer_cwd_for_files().is_none()
            })
        },
    );

    // A directory takes the SFTP route directly instead of trying rz first.
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("drop-folder");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("payload.txt"), "terminal drop").unwrap();
    if network {
        // Switch the saved device profile after Compose sampled its directory.
        // A regular file must now bypass rz as well as the exec probe.
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut host = vault.find_domain_host("alpha").unwrap().clone();
            host.device_type = Some("network".into());
            vault.upsert_host(host.clone()).unwrap();
            terminal.update(cx, |t, _| {
                NetcattyShell::apply_terminal_device_profile(t, Some(&host));
                assert!(t.is_network_device);
                assert_eq!(t.live_cwd(), Some("/home/compose-only"));
            });
        }));
    }
    let target = if network { folder.join("payload.txt") } else { folder };
    let submit = |ui: &mut VisualTestContext| {
        let position = ui
            .debug_bounds("terminal-file-drop-target")
            .unwrap()
            .center();
        drop_files(ui, position, vec![target.clone()]);
    };
    let seen: Vec<_> = ToastHub::global()
        .snapshot()
        .into_iter()
        .map(|t| t.id)
        .collect();
    let unknown = ui
        .read(crate::chrome::i18n::Messages::current)
        .text("terminal.dragDrop.destinationUnknown");
    assert!(probes.is_empty());
    submit(ui);
    if !network {
        until(ui, "strict drop probe", |_| !probes.is_empty());
        let (id, request) = probes.try_recv().unwrap();
        rt.block_on(request.eof(id)).unwrap();
    }
    until(
        ui,
        "unknown destination reported without opening SFTP",
        |_| {
            ToastHub::global().snapshot().iter().any(|t| {
                !seen.contains(&t.id) && t.kind == ToastKind::Error && t.message == unknown
            })
        },
    );
    ui.read(|cx| {
        let s = shell.read(cx);
        assert!(!s.sidebar_files.pending_drops.contains_key(&sid));
        assert!(!s.sidebar_files.tabs.contains_key(&sid));
        assert!(s.sftp_state.transfers.is_empty());
        assert!(terminal.read(cx).file_upload.is_none());
    });
    assert!(listings.is_empty());

    // Send the live directory on the SSH shell channel, not the exec probe.
    rt.block_on(peer.data(
        pty,
        bytes::Bytes::from_static(b"\x1b]7;file://localhost/home/interactive\x07"),
    ))
    .unwrap();
    until(ui, "live OSC 7 on the original terminal", |ui| {
        // The terminal drains parsed side events on its 16 ms frame timer.
        ui.cx.background_executor.advance_clock(Duration::from_millis(16));
        ui.read(|cx| terminal.read(cx).renderer_cwd_for_files() == Some("/home/interactive"))
    });
    submit(ui);
    cross_host::wait_for_listing(ui, shell, &sid, "alpha", "/home/interactive");
    assert_eq!(listings.try_recv().unwrap(), "/home/interactive");
    assert!(probes.is_empty());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let tab = &s.sidebar_files.tabs[&sid];
            assert!(tab.key.contains("#drop="));
            if network {
                let files = s.sftp_controller.session(&tab.key).unwrap();
                let ssh = s.workspace_controller.sessions.get_ssh_connection(&sid).unwrap();
                assert!(!Arc::ptr_eq(&ssh, &files.ssh_connection().unwrap()));
            }
            assert!(
                s.sidebar_files
                    .pending_drops
                    .get(&sid)
                    .is_none_or(|q| q.is_empty())
            );
            s.workspace_controller.close_all(cx);
        })
    });
}
