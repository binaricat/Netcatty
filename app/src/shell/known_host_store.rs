use super::*;
use netcatty_domain::models::KnownHost;
use netcatty_transport::{
    ssh::{normalize_known_host_key, HostKeyStore},
    types::KnownHostRecord,
};
use std::collections::HashMap;

pub(super) struct TrustedHostKeys {
    // A present selector without a usable record is disputed, not new.
    records: parking_lot::RwLock<HashMap<(String, u16, String), Option<KnownHostRecord>>>,
    saved: async_channel::Sender<KnownHostRecord>,
}
impl TrustedHostKeys {
    pub(super) fn from_vault(
        vault: Option<&VaultRuntime>,
        cx: &mut Context<NetcattyShell>,
    ) -> Arc<Self> {
        let (saved, rx) = async_channel::unbounded();
        let cache = Arc::new(Self {
            records: Default::default(),
            saved,
        });
        if let Some(v) = vault {
            cache.load(&v.payload().known_hosts);
        }
        cx.spawn(async move |shell, cx| {
            while let Ok(record) = rx.recv().await {
                if shell
                    .update(cx, |s, cx| {
                        if let Some(vault) = s.vault_runtime.as_mut() {
                            match vault.remember_ssh_host_key(&record) {
                                Ok(()) => {
                                    let projected = vault.to_ui_subpages().known_hosts;
                                    s.vault_subpages.known_hosts.ssh_hosts = projected.ssh_hosts;
                                    s.vault_subpages.known_hosts.active_host_ids =
                                        projected.active_host_ids;
                                }
                                Err(e) => {
                                    s.trusted_host_keys.load(&vault.payload().known_hosts);
                                    s.vault_subpages.known_hosts.notice = Some(e.to_string());
                                }
                            }
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cache
    }
    pub(super) fn load(&self, hosts: &[KnownHost]) {
        use base64::{Engine, engine::general_purpose::STANDARD_NO_PAD};
        use netcatty_transport::ssh::system_known_hosts::{fingerprint_from_public_key, get_known_host_fingerprint};
        let mut records = self.records.write();
        records.clear();
        for h in hosts {
            let key = normalize_known_host_key(&h.hostname, h.port, &h.key_type);
            if key.0.is_empty() || key.0 == "(hashed)" || matches!(records.get(&key), Some(None)) {
                continue;
            }
            let mut record = KnownHostRecord {
                hostname: h.hostname.clone(),
                port: h.port,
                key_type: h.key_type.clone(),
                fingerprint_sha256: h.fingerprint.clone().unwrap_or_default(),
                public_key_openssh: h.public_key.clone(),
            };
            let fp = get_known_host_fingerprint(&record);
            record.fingerprint_sha256 = format!("SHA256:{fp}");
            // Wire bytes stored as text cannot be hashed after UTF-8 replacement.
            // The verifier checks that text against the actual packet as well as the pin.
            let material = &record.public_key_openssh;
            let valid = if material.is_empty() || material.starts_with('\0') {
                STANDARD_NO_PAD.decode(&fp).is_ok_and(|bytes| bytes.len() == 32)
            } else {
                !fp.is_empty() && fp == fingerprint_from_public_key(material)
            };
            // Never let insertion order resolve conflicting history, including
            // a third matching row after two disagreeing ones.
            if !valid {
                records.insert(key, None);
                continue;
            }
            if let Some(Some(prior)) = records.get(&key) {
                let saved = &prior.public_key_openssh;
                let consistent = saved.is_empty() || material.is_empty() || saved == material
                    || (!saved.starts_with('\0') && !material.starts_with('\0')
                        && saved.split_whitespace().take(2).eq(material.split_whitespace().take(2)));
                if !consistent || prior.fingerprint_sha256 != record.fingerprint_sha256 {
                    records.insert(key, None);
                    continue;
                }
                if !saved.is_empty() {
                    continue;
                }
            }
            records.insert(key, Some(record));
        }
    }
}
impl HostKeyStore for TrustedHostKeys {
    fn records_for_reuse(&self) -> Vec<KnownHostRecord> {
        self.records.read().values().flatten().cloned().collect()
    }

    fn has_conflict(&self, h: &str, p: u16, k: &str) -> bool {
        matches!(self.records.read().get(&normalize_known_host_key(h, p, k)), Some(None))
    }

    fn lookup(&self, h: &str, p: u16, k: &str) -> Option<KnownHostRecord> {
        self.records
            .read()
            .get(&normalize_known_host_key(h, p, k))
            .and_then(Option::as_ref)
            .cloned()
    }
    fn lookup_by_host_port(&self, h: &str, p: u16) -> Vec<KnownHostRecord> {
        let want_host = netcatty_transport::ssh::normalize_known_host_hostname(h);
        self.records
            .read()
            .iter()
            .filter(|((host, port, _), _)| host == &want_host && *port == p)
            .filter_map(|(_, record)| record.clone())
            .collect()
    }
    fn save(&self, r: KnownHostRecord) {
        self.records.write().insert(
            normalize_known_host_key(&r.hostname, r.port, &r.key_type),
            Some(r.clone()),
        );
        let _ = self.saved.try_send(r);
    }
}

#[cfg(all(test, feature = "ui-tests"))]
pub(crate) struct FixtureSystemKnownHostsPaths(pub Vec<PathBuf>);
#[cfg(all(test, feature = "ui-tests"))]
impl Global for FixtureSystemKnownHostsPaths {}

#[cfg(test)]
fn system_known_hosts_paths(_cx: &App) -> Vec<PathBuf> {
    #[cfg(feature = "ui-tests")]
    if let Some(fixture) = _cx.try_global::<FixtureSystemKnownHostsPaths>() {
        return fixture.0.clone();
    }
    // Even a test that visits this page incidentally must never scan the user's files.
    Vec::new()
}

#[cfg(not(test))]
fn system_known_hosts_paths(_: &App) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(home) = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
    {
        paths.push(home.join(".ssh").join("known_hosts"));
    }
    #[cfg(windows)]
    {
        let program_data = std::env::var_os("ProgramData")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
        paths.push(program_data.join("ssh").join("known_hosts"));
    }
    #[cfg(not(windows))]
    {
        paths.push(PathBuf::from("/etc/ssh/ssh_known_hosts"));
    }
    paths
}

fn read_system_known_hosts_files(paths: &[PathBuf]) -> Result<Option<String>, String> {
    let mut combined = String::new();
    let mut last_err: Option<String> = None;
    for path in paths {
        match VaultRuntime::read_known_hosts_text(path) {
            Ok(content) => {
                if !content.trim().is_empty() {
                    if !combined.is_empty() && !combined.ends_with('\n') {
                        combined.push('\n');
                    }
                    combined.push_str(&content);
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => last_err = Some(err.to_string()),
        }
    }
    if !combined.trim().is_empty() {
        Ok(Some(combined))
    } else if let Some(err) = last_err {
        Err(err)
    } else {
        Ok(None)
    }
}

impl NetcattyShell {
    pub(super) fn sync_known_hosts_active_hosts(&mut self) {
        let ids: Vec<String> = self
            .groups
            .iter()
            .flat_map(|g| g.hosts.iter())
            .chain(self.ungrouped_hosts.iter())
            .map(|h| h.id.clone())
            .collect();
        self.vault_subpages
            .known_hosts
            .set_active_host_ids(ids.iter().map(String::as_str));
    }

    pub(super) fn auto_import_known_hosts_enabled(&self) -> bool {
        let Some(settings) = &self.settings_runtime else { return false; };
        let Some(vault) = &self.vault_runtime else { return false; };
        if self.app_locked || settings.root_dir() != vault.root_dir() {
            return false;
        }
        let enabled = |sr: &SettingsRuntime| {
            sr.settings().extras.get("appearancePrefs")
                .and_then(|prefs| prefs.get("autoImportKnownHosts"))
                .is_none_or(|value| value.as_bool() == Some(true))
        };
        // A settings window may have opted out before its change notification arrives.
        // Only an absent preference defaults to enabled. Do not turn load errors into opt-in.
        enabled(settings) && SettingsRuntime::open_in_dir(settings.root_dir().into())
            .is_ok_and(|disk| enabled(&disk))
    }

    /// One silent system scan on first mount or subsequent opt-in.
    pub(super) fn maybe_auto_import_system_known_hosts(&mut self, cx: &mut Context<Self>) {
        if !self.known_hosts_mounted
            || self.known_hosts_auto_imported
            || self.vault_subpages.known_hosts.is_scanning
            || !self.auto_import_known_hosts_enabled()
        {
            return;
        }
        let Some(profile) = self.vault_runtime.as_ref().map(|v| v.root_dir().to_path_buf()) else {
            return;
        };
        self.known_hosts_auto_imported = true;
        let lock_epoch = self.app_lock_runtime.read(cx).version();
        let paths = system_known_hosts_paths(cx);
        cx.spawn(async move |shell, cx| {
            let scan_result = cx
                .background_executor()
                .spawn(async move { read_system_known_hosts_files(&paths) })
                .await;
            if let Ok(Some(content)) = scan_result {
                let _ = shell.update(cx, |shell, cx| {
                    shell.finish_auto_known_hosts_scan(&profile, lock_epoch, &content, cx);
                });
            }
        })
        .detach();
    }

    fn finish_auto_known_hosts_scan(
        &mut self,
        profile: &std::path::Path,
        lock_epoch: u64,
        content: &str,
        cx: &mut Context<Self>,
    ) {
        if self.app_lock_runtime.read(cx).version() != lock_epoch
            || !self.auto_import_known_hosts_enabled()
        {
            return;
        }
        let Some(vault) = self.vault_runtime.as_mut().filter(|v| v.root_dir() == profile) else {
            return;
        };
        // import_known_hosts_str parses once and merges against the current trust store.
        if vault.import_known_hosts_str(content).is_ok_and(|count| count > 0) {
            self.trusted_host_keys.load(&vault.payload().known_hosts);
            let projected = vault.to_ui_subpages().known_hosts;
            self.vault_subpages.known_hosts.ssh_hosts = projected.ssh_hosts;
            self.vault_subpages.known_hosts.active_host_ids = projected.active_host_ids;
            cx.notify();
        }
    }

    pub(super) fn refresh_desktop_certificates(&mut self, cx: &App) {
        use crate::chrome::remote_desktop_pane::known_certs::app_known_certs;
        use crate::chrome::vault::known_hosts::PendingKnownHostDelete;
        let store = app_known_certs(cx).read();
        let state = &mut self.vault_subpages.known_hosts;
        if state.cert_revision == Some(store.revision) {
            return;
        }
        state.cert_revision = Some(store.revision);
        state.cert_menu = None;
        state.copied_cert = None;
        state.rd_certs = store.list().into_iter().map(Into::into).collect();
        state.inspecting = None;
        if matches!(state.pending_delete, Some(PendingKnownHostDelete::RdCert(_) | PendingKnownHostDelete::ClearAllRdCerts)) {
            state.pending_delete = None;
        }
    }

    pub(super) fn apply_known_hosts_action(
        &mut self,
        action: &KnownHostsAction,
        cx: &mut Context<Self>,
    ) -> bool {
        let messages = netcatty_ui::i18n::Messages::current(cx);
        let title = Some(messages.text("vault.nav.knownHosts").into());
        match action {
            KnownHostsAction::CopyCertificate(id) => {
                let state = &mut self.vault_subpages.known_hosts;
                state.cert_menu = None;
                let Some(cert) = state.rd_certs.iter().find(|cert| cert.id == *id) else {
                    return true;
                };
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(cert.sha256.clone()));
                let token = uuid::Uuid::new_v4();
                state.copied_cert = Some((id.clone(), token));
                let timer = cx.background_executor().timer(std::time::Duration::from_millis(1800));
                cx.spawn(async move |view, cx| {
                    timer.await;
                    let _ = view.update(cx, |v, cx| {
                        let copied = &mut v.vault_subpages.known_hosts.copied_cert;
                        if copied.as_ref().is_some_and(|(_, stamp)| *stamp == token) {
                            *copied = None;
                            cx.notify();
                        }
                    });
                }).detach();
                cx.notify();
                true
            }
            KnownHostsAction::ImportOpenSshKnownHosts => {
                self.scan_system_known_hosts(cx);
                true
            }
            KnownHostsAction::ImportFile => {
                self.choose_known_hosts_file(cx);
                true
            }
            KnownHostsAction::ConvertToHost(id) => {
                self.convert_known_host_to_host(id, cx);
                true
            }
            KnownHostsAction::ReorderSsh { source, target, after } => {
                use crate::chrome::vault::known_hosts::{KnownHostsSortMode, KnownHostsTab};
                let state = &mut self.vault_subpages.known_hosts;
                if state.active_tab != KnownHostsTab::SshKeys || !state.search_query.trim().is_empty() || source == target {
                    return true;
                }
                if let Some(vault) = self.vault_runtime.as_mut() {
                    if let Err(error) = vault.reorder_known_host_keys(source, target, *after) {
                        state.notice = Some(error.to_string());
                        toast_error(error.to_string(), title);
                        return true;
                    }
                    let updated = vault.to_ui_subpages().known_hosts;
                    state.ssh_hosts = updated.ssh_hosts;
                    state.active_host_ids = updated.active_host_ids;
                    state.sort_mode = KnownHostsSortMode::Manual;
                }
                true
            }
            KnownHostsAction::DeleteSshHost(id) => {
                if let Some(v) = self.vault_runtime.as_mut() {
                    if let Err(e) = v.forget_ssh_host_key(id) {
                        let msg = e.to_string();
                        self.vault_subpages.known_hosts.notice = Some(msg.clone());
                        toast_error(msg, title);
                        return true;
                    }
                    self.trusted_host_keys.load(&v.payload().known_hosts);
                }
                self.vault_subpages
                    .known_hosts
                    .apply(KnownHostsAction::DeleteSshHost(id.clone()));
                self.persist_vault();
                true
            }
            KnownHostsAction::DeleteRdCert(_) | KnownHostsAction::ClearAllRdCerts => {
                use crate::chrome::remote_desktop_pane::known_certs::app_known_certs;
                let mut store = app_known_certs(cx).write();
                let state = &mut self.vault_subpages.known_hosts;
                state.pending_delete = None;
                // A confirmation opened before a replacement must not revoke the new pin.
                if state.cert_revision.is_some_and(|rev| rev != store.revision) {
                    drop(store);
                    self.refresh_desktop_certificates(cx);
                    cx.notify();
                    return true;
                }
                if let KnownHostsAction::DeleteRdCert(id) = action {
                    if let Some(row) = state.rd_certs.iter().find(|c| c.id == *id) {
                        if store.remove_by_key(id) {
                            let endpoint = crate::chrome::vault::known_hosts::format_host_port(
                                &row.hostname, row.port,
                            );
                            toast_success(messages.text("knownHosts.certs.toast.revoked"), Some(endpoint));
                        }
                    }
                } else {
                    let total = store.clear_all();
                    if total > 0 {
                        toast_success(
                            messages.format("knownHosts.certs.toast.clearedAll",
                                &[("count", &total.to_string())]),
                            title,
                        );
                    }
                }
                drop(store);
                self.refresh_desktop_certificates(cx);
                cx.refresh_windows();
                true
            }
            _ => false,
        }
    }

    pub(super) fn convert_known_host_to_host(&mut self, id: &str, cx: &mut Context<Self>) {
        let messages = netcatty_ui::i18n::Messages::current(cx);
        let title = Some(messages.text("vault.nav.knownHosts").into());
        if let Some(vault) = self.vault_runtime.as_mut() {
            match vault.convert_known_host_to_host(id) {
                Ok(Some(host)) => {
                    let mut groups = vault.to_ui_host_groups();
                    self.ungrouped_hosts = groups
                        .iter()
                        .find(|g| g.path.is_empty())
                        .map(|g| g.hosts.clone())
                        .unwrap_or_default();
                    groups.retain(|g| !g.path.is_empty());
                    self.groups = groups;
                    let projected = vault.to_ui_subpages().known_hosts;
                    self.vault_subpages.known_hosts.ssh_hosts = projected.ssh_hosts;
                    self.vault_subpages.known_hosts.active_host_ids = projected.active_host_ids;
                    let msg = format!(
                        "Converted {}:{} to a Vault Host.",
                        host.hostname,
                        host.port.unwrap_or(22)
                    );
                    self.vault_subpages.known_hosts.notice = Some(msg.clone());
                    toast_success(msg, title);
                }
                Ok(None) => {}
                Err(err) => {
                    let msg = err.to_string();
                    self.vault_subpages.known_hosts.notice = Some(msg.clone());
                    toast_error(msg, title);
                }
            }
            return;
        }
        let Some(idx) = self
            .vault_subpages
            .known_hosts
            .ssh_hosts
            .iter()
            .position(|h| h.id == id)
        else {
            return;
        };
        if self
            .vault_subpages
            .known_hosts
            .is_converted(&self.vault_subpages.known_hosts.ssh_hosts[idx])
        {
            return;
        }
        let new_id = uuid::Uuid::new_v4().to_string();
        let item = &mut self.vault_subpages.known_hosts.ssh_hosts[idx];
        let hostname = item.hostname.clone();
        let port = item.port;
        item.converted_to_host_id = Some(new_id.clone());
        self.vault_subpages
            .known_hosts
            .active_host_ids
            .get_or_insert_with(Default::default)
            .insert(new_id.clone());
        self.ungrouped_hosts.push(HostEntry {
            group: None,
            companion_rdp: false,
            companion_vnc: false,
            vault_index: usize::MAX,
            notes: None,
            avatar: None,
            id: new_id,
            label: hostname.clone(),
            hostname: hostname.clone(),
            username: String::new(),
            port,
            distro: "linux".into(),
            protocol: HostProtocol::Ssh,
            domain: None,
            local_shell_name: None,
            tags: Vec::new(),
            created_at: chrono::Utc::now().timestamp_millis().max(0) as u64,
        });
        let msg = format!("Converted {hostname}:{port} to a Vault Host.");
        self.vault_subpages.known_hosts.notice = Some(msg.clone());
        toast_success(msg, title);
    }

    pub(super) fn scan_system_known_hosts(&mut self, cx: &mut Context<Self>) {
        if self.vault_subpages.known_hosts.is_scanning {
            return;
        }
        let messages = netcatty_ui::i18n::Messages::current(cx);
        let title = Some(messages.text("vault.nav.knownHosts").into());
        let Some(profile) = self.vault_runtime.as_ref().map(|v| v.root_dir().to_owned()) else {
            let msg = messages.text("knownHosts.toast.scanUnavailable").to_string();
            self.vault_subpages.known_hosts.notice = Some(msg.clone());
            toast_error(msg, title);
            cx.notify();
            return;
        };
        let paths = system_known_hosts_paths(cx);
        self.vault_subpages.known_hosts.is_scanning = true;
        cx.notify();
        cx.spawn(async move |shell, cx| {
            let scan_result = cx
                .background_executor()
                .spawn(async move { read_system_known_hosts_files(&paths) })
                .await;
            let _ = shell.update(cx, |shell, cx| {
                shell.finish_system_known_hosts_scan(&profile, scan_result, cx);
            });
        })
        .detach();
    }

    fn finish_system_known_hosts_scan(
        &mut self,
        profile: &std::path::Path,
        scan_result: Result<Option<String>, String>,
        cx: &mut Context<Self>,
    ) {
        self.vault_subpages.known_hosts.is_scanning = false;
        let messages = netcatty_ui::i18n::Messages::current(cx);
        let title = Some(messages.text("vault.nav.knownHosts").into());
        let Some(vault) = self
            .vault_runtime
            .as_mut()
            .filter(|v| v.root_dir() == profile)
        else {
            cx.notify();
            return;
        };
        match scan_result {
            Err(error) => {
                let msg = messages.text("knownHosts.toast.scanFailed").to_string();
                self.vault_subpages.known_hosts.notice = Some(format!("{msg} ({error})"));
                toast_error(msg, title);
                cx.notify();
            }
            Ok(None) => {
                let msg = messages.text("knownHosts.toast.scanNoFile").to_string();
                self.vault_subpages.known_hosts.notice = Some(msg.clone());
                toast_info(msg, title);
                cx.notify();
            }
            Ok(Some(content)) => {
                match vault.import_known_hosts_with_counts(&content) {
                    Ok(result) if result.parsed == 0 => {
                        let msg = messages.text("knownHosts.toast.scanNoEntries").to_string();
                        self.vault_subpages.known_hosts.notice = Some(msg.clone());
                        toast_info(msg, title);
                        cx.notify();
                    }
                    Ok(result) => {
                        self.finish_known_hosts_import(Ok(result.added), cx);
                        if result.filtered > 0 {
                            let msg = messages.format("knownHosts.toast.scanFiltered",
                                &[("count", &result.filtered.to_string())]);
                            toast_info(msg, title);
                        }
                    }
                    Err(error) => self.finish_known_hosts_import(Err(error), cx),
                }
            }
        }
    }

    pub(super) fn finish_known_hosts_import(
        &mut self,
        result: Result<usize, netcatty_domain::DomainError>,
        cx: &mut Context<Self>,
    ) {
        let messages = netcatty_ui::i18n::Messages::current(cx);
        let title = Some(messages.text("vault.nav.knownHosts").into());
        let notice = match result {
            Ok(count) => {
                if let Some(vault) = &self.vault_runtime {
                    self.trusted_host_keys.load(&vault.payload().known_hosts);
                    let projected = vault.to_ui_subpages().known_hosts;
                    self.vault_subpages.known_hosts.ssh_hosts = projected.ssh_hosts;
                    self.vault_subpages.known_hosts.active_host_ids = projected.active_host_ids;
                }
                if count == 0 {
                    let msg = messages.text("knownHosts.toast.scanNoNew").to_string();
                    toast_info(msg.clone(), title);
                    msg
                } else {
                    let msg = messages
                        .format("knownHosts.toast.scanImported", &[("count", &count.to_string())]);
                    toast_success(msg.clone(), title);
                    msg
                }
            }
            Err(error) => {
                let msg = error.to_string();
                toast_error(msg.clone(), title);
                msg
            }
        };
        self.vault_subpages.known_hosts.notice = Some(notice);
        cx.notify();
    }

    pub(super) fn choose_known_hosts_file(&self, cx: &mut Context<Self>) {
        let Some(profile) = self.vault_runtime.as_ref().map(|v| v.root_dir().to_owned()) else { return };
        let chooser = cx.prompt_for_paths(PathPromptOptions {
            files: true, directories: false, multiple: false,
            prompt: Some(netcatty_ui::i18n::Messages::current(cx).text("knownHosts.action.importFile").into()),
        });
        cx.spawn(async move |shell, cx| {
            let Ok(Ok(Some(paths))) = chooser.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let content = cx.background_executor().spawn(async move { VaultRuntime::read_known_hosts_text(&path) }).await;
            let _ = shell.update(cx, |shell, cx| {
                let Some(vault) = shell.vault_runtime.as_mut().filter(|v| v.root_dir() == profile.as_path()) else { return };
                let result = match content {
                    Ok(text) => vault.import_known_hosts_str(&text),
                    Err(error) => Err(netcatty_domain::DomainError::Storage(error.to_string())),
                };
                shell.finish_known_hosts_import(result, cx);
            });
        }).detach();
    }
}

#[cfg(all(test, feature = "ui-tests"))]
#[path = "known_host_store_tests.rs"]
mod tests;

#[cfg(all(test, feature = "ui-tests"))]
#[path = "known_host_reorder_tests.rs"]
mod reorder_tests;
