use super::*;

pub(super) fn reject_changed_route(
    ui: &mut VisualTestContext,
    shell: &Entity<NetcattyShell>,
    sid: &str,
    root: &std::path::Path,
) {
    // Keep the authenticated alpha shell, but point its saved record at
    // beta's port and force a new file login, as on a single-channel device.
    let path = root.join("drop.txt");
    std::fs::write(&path, "original destination only").unwrap();
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        let vault = s.vault_runtime.as_mut().unwrap();
        let mut changed = vault.find_domain_host("alpha").unwrap().clone();
        changed.device_type = Some("network".into());
        changed.port = vault.find_domain_host("beta").unwrap().port;
        vault.upsert_host(changed.clone()).unwrap();
        let entry = crate::runtime::vault_runtime::domain_host_to_ui(&changed);
        let sessions = &s.workspace_controller.sessions;
        let attempt = sessions.get_script_output_buffer(sid).unwrap();
        let connection = sessions.get_ssh_connection(sid).unwrap();
        assert_ne!(connection.peer_endpoint().1, changed.port.unwrap());
        assert!(s.queue_terminal_drop(
            sid, &entry, &attempt, Some(std::sync::Arc::downgrade(&connection)),
            "/home".into(), vec![path.to_string_lossy().into_owned()], Default::default(), false, cx,
        ));
    }));
    until(ui, "changed dedicated SSH route rejected before upload", |ui| ui.read(|cx| {
        let s = shell.read(cx);
        let files = &s.sidebar_files;
        files.pending_drops.get(sid).is_none_or(|q| q.is_empty())
            && files.tabs.get(sid).is_some_and(|tab| {
                !tab.attached && tab.state.status_notice.as_deref()
                    .is_some_and(|text| text.contains("SSH route changed"))
            })
    }));
}
