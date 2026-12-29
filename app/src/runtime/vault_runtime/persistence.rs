use super::*;

impl VaultRuntime {
    /// Use the shared vault and credential store when attached at startup.
    pub fn open_default() -> Result<Self, DomainError> {
        let store = FileVaultStore::default_isolated()?;
        let secrets = store.vault_secrets(Arc::new(netcatty_domain::storage::ProfileSecrets::current("vault")));
        Self::open_with_provider_keys(store,secrets,crate::chrome::settings::tab_ai::default_credential_store())
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn export_electron_vault() -> Result<PathBuf, DomainError> {
        use crate::runtime::settings_runtime::SettingsRuntime;
        let blocked = || DomainError::Storage("Cannot verify the complete vault".into());
        let store = FileVaultStore::default_isolated()?;
        let root = store.root_dir();
        if root.canonicalize().map_err(|_| blocked())? != root
            || !root.join("settings.json").symlink_metadata().is_ok_and(|m| m.is_file())
            || !store.vault_file_path().symlink_metadata().is_ok_and(|m| m.is_file())
            || root.join(".electron-first-window").try_exists().map_err(|_| blocked())?
        { return Err(blocked()); }
        let lock = fs::File::options().create(true).truncate(false).write(true)
            .open(root.join("settings.lock")).map_err(|_| blocked())?;
        lock.try_lock().map_err(|_| blocked())?;
        let settings = SettingsRuntime::open_in_dir(root.to_owned())?;
        if settings.settings().app_lock_enabled || settings.app_lock_verifier().is_some() { return Err(blocked()); }
        let revision = fs::read(store.vault_file_path()).map_err(|_| blocked())?;
        // Ordinary startup repairs records and runs pending deletions. Export must do neither.
        let snapshot = SharedSnapshot::from(store.load_snapshot()?);
        if !snapshot.pending_host_password_deletions.is_empty() { return Err(blocked()); }
        let vault = Self {
            store,
            secrets: Arc::new(netcatty_domain::storage::ProfileSecrets::current("vault")),
            provider_keys: crate::chrome::settings::tab_ai::default_credential_store(),
            last_saved: parking_lot::Mutex::new(snapshot.clone()), snapshot,
        };
        let _credentials = vault.host_credential_lock()?;
        let payload = vault.payload_for_export_locked(false)?;
        vault.store.export_electron_vault(payload, &revision)
    }

    /// Open a `VaultRuntime` rooted at a custom directory (ideal for tests & isolated runs).
    pub fn open_in_dir(dir: PathBuf, use_memory_secrets: bool) -> Result<Self, DomainError> {
        if use_memory_secrets {
            return Self::open_with_store(FileVaultStore::with_dir(dir), Arc::new(MemorySecretStore::default()));
        }
        if netcatty_domain::profile_directory::profile_directory().as_ref()==Some(&dir) {
            return Self::open_default();
        }
        use netcatty_domain::storage::{Device, ProfileSecrets};
        let device = Device::new(dir.clone(), Arc::new(KeyringSecretStore::with_service("netcatty-gpui.local.v1")));
        Self::open_with_provider_keys(FileVaultStore::with_device(dir, device.clone()),
            Arc::new(ProfileSecrets::new(device.clone(),"vault")),
            Arc::new(ProfileSecrets::new(device,"ai")))
    }

    pub(super) fn open_with_store(
        store: FileVaultStore,
        secrets: Arc<dyn SecretStore>,
    ) -> Result<Self, DomainError> {
        Self::open_with_provider_keys(store,secrets.clone(),secrets)
    }

    pub(super) fn open_with_provider_keys(store:FileVaultStore,secrets:Arc<dyn SecretStore>,provider_keys:Arc<dyn SecretStore>)->Result<Self,DomainError>{
        let is_brand_new = !store.shares_desktop() && !store.vault_file_path().exists();
        if !is_brand_new && !store.shares_desktop() {
            let _ = secret_seal::quarantine_legacy_keys_on_disk(&store);
        }
        let mut snapshot = match store.load_snapshot() {
            Ok(snapshot)=>snapshot,
            Err(error)=>chat_mirror::recover_if_chat_field_malformed(&store)?.ok_or(error)?,
        };
        if is_brand_new {
            snapshot = store.initialize_if_absent(initial_snapshot())?;
        }
        if store.shares_desktop() {
            // Opening a window must not rewrite the user's original records.
            netcatty_domain::models::repair_duplicate_note_ids(&mut snapshot.payload.notes);
            netcatty_domain::credentials::normalize_known_hosts(&mut snapshot.payload.known_hosts);
            snapshot.shell_history.retain(|row| super::super::command_history::recordable(&row.command));
        } else {
            chat_mirror::restore_missing(&store,&mut snapshot)?;
            Self::repair_local_snapshot(&store, &mut snapshot)?;
        }
        snapshot.payload.port_forwarding_rules =
            netcatty_domain::credentials::migrate_port_forwarding_rules_from_storage(
                &snapshot.payload.port_forwarding_rules,
            );
        if !store.shares_desktop() {
            secret_seal::hydrate_snapshot_from_secrets(&*secrets, &mut snapshot);
        }
        let snapshot = SharedSnapshot::from(snapshot);
        let mut vault = Self { store, secrets, provider_keys, last_saved: parking_lot::Mutex::new(snapshot.clone()), snapshot };
        if !vault.store.shares_desktop() {
            let _ = vault.finish_host_secret_deletions();
        }
        Ok(vault)
    }

    fn repair_local_snapshot(store: &FileVaultStore, snapshot: &mut VaultSnapshot) -> Result<(), DomainError> {
        let mut seen_ids = BTreeSet::new();
        if snapshot.payload.notes.iter().any(|note| !seen_ids.insert(&note.id)) {
            // Recheck inside the write lock. Another window may have repaired
            // the vault since our initial read. Preserve unrelated raw fields.
            *snapshot = store.edit_snapshot_fields(|json| {
                if let Some(notes) = json["payload"]["notes"].as_array_mut() {
                    let ids = notes.iter().map(|note| note["id"].as_str().unwrap_or_default());
                    for (index, new_id) in netcatty_domain::models::duplicate_note_id_repairs(ids) {
                        notes[index]["id"] = new_id.into();
                    }
                }
                Ok(())
            })?;
        }
        let normalized_keys = netcatty_domain::credentials::normalize_known_hosts(&mut snapshot.payload.known_hosts);
        if normalized_keys || snapshot.shell_history.iter().any(|row| !super::super::command_history::recordable(&row.command)) {
            store.edit_snapshot(|current| {
                netcatty_domain::credentials::normalize_known_hosts(&mut current.payload.known_hosts);
                current.shell_history.retain(|row| super::super::command_history::recordable(&row.command));
                snapshot.clone_from(current);
                Ok(())
            })?;
        }
        if snapshot.connection_logs.iter().any(|log| log.terminal_data.is_some()) {
            // Migrate legacy inline native replays once. Keep the original inline
            // snapshot readable if the side store or metadata commit fails. Do
            // not prune during this migration.
            if let Ok(latest) = store.edit_snapshot_if_changed(|latest| {
                if !latest.connection_logs.iter().any(|log| log.terminal_data.is_some()) {
                    return Ok(false);
                }
                secret_seal::write_connection_log_blobs_and_project(
                    store.root_dir(), &mut latest.connection_logs,
                )?;
                Ok(true)
            }) {
                snapshot.connection_logs = latest.connection_logs;
            }
        }
        Ok(())
    }

    pub fn reopen(&self)->Result<Self,DomainError>{
        Self::open_with_provider_keys(self.store.clone(),self.secrets.clone(),self.provider_keys.clone())
    }

    /// Apply only the device override, without materializing inherited connection fields.
    pub(crate) fn enable_network_device(&mut self, expected: &Host) -> Result<bool, DomainError> {
        let mut applied = false;
        self.store.edit_snapshot_if_changed(|latest| {
            let Some(host) = latest.payload.hosts.iter_mut().find(|h| h.id == expected.id) else {
                return Ok(false);
            };
            let current = netcatty_domain::host_tree::resolve_effective_host(
                host, &latest.payload.group_configs, None,
            ).host;
            if current.hostname != expected.hostname || current.port != expected.port
                || current.username != expected.username
                || !netcatty_domain::protocol::suggest_network_device_mode(&current) {
                return Ok(false);
            }
            host.device_type = Some("network".into());
            applied = true;
            Ok(true)
        })?;
        if applied {
            for snapshot in [&mut self.snapshot, &mut *self.last_saved.lock()] {
                if let Some(h) = snapshot.payload.hosts.iter_mut().find(|h| h.id == expected.id) {
                    h.device_type = Some("network".into());
                }
            }
        }
        Ok(applied)
    }

    pub fn note_detected_distro(&mut self,id:&str,distro:&str)->Result<(),DomainError>{
        let distro=netcatty_domain::host_tree::normalize_distro_id(Some(distro));
        if distro.is_empty() || self.find_domain_host(id).is_some_and(|host|host.distro.as_deref()==Some(distro)){return Ok(());}
        self.update_host_marks(id,|host|host.distro=Some(distro.to_owned()))
    }

    pub fn note_host_connected(&mut self,id:&str)->Result<(),DomainError>{
        let now=chrono::Utc::now().timestamp_millis();
        self.update_host_marks(id,|h|h.last_connected_at=Some(now.max(h.last_connected_at.unwrap_or(0))))
    }

    /// Rename or remove a shared host tag in one write, including hosts saved by other windows.
    pub fn change_host_tag(&mut self, old: &str, new: Option<&str>) -> Result<(), DomainError> {
        self.save()?;
        let mut updated = None;
        self.store.edit_snapshot(|latest| {
            for host in &mut latest.payload.hosts {
                if !host.tags.iter().any(|tag| tag == old) {
                    continue;
                }
                if let Some(new) = new {
                    let mut seen = std::collections::HashSet::new();
                    for tag in &mut host.tags {
                        if tag == old {
                            *tag = new.to_owned();
                        }
                    }
                    host.tags.retain(|tag| seen.insert(tag.clone()));
                } else {
                    host.tags.retain(|tag| tag != old);
                }
            }
            updated = Some(latest.clone());
            Ok(())
        })?;
        if let Some(latest) = updated {
            self.snapshot = latest.into();
            self.last_saved.get_mut().clone_from(&self.snapshot);
        }
        Ok(())
    }

    pub(crate) fn edit_host_sftp_bookmarks(
        &mut self,
        id: &str,
        edit: impl FnOnce(&mut Vec<netcatty_domain::models::SftpBookmark>),
    ) -> Result<(), DomainError> {
        let latest = self.store.edit_snapshot_if_changed(|snapshot| {
            let Some(host) = snapshot.payload.hosts.iter_mut().find(|h| h.id == id) else {
                return Ok(false);
            };
            let mut bookmarks = host.sftp_bookmarks.clone().unwrap_or_default();
            edit(&mut bookmarks);
            if bookmarks.as_slice() == host.sftp_bookmarks.as_deref().unwrap_or_default() {
                return Ok(false);
            }
            host.sftp_bookmarks = Some(bookmarks);
            Ok(true)
        })?;
        let next = latest
            .payload
            .hosts
            .iter()
            .find(|h| h.id == id)
            .and_then(|h| h.sftp_bookmarks.as_ref());
        for snapshot in [&mut self.snapshot, &mut *self.last_saved.lock()] {
            if let Some(host) = snapshot.payload.hosts.iter_mut().find(|h| h.id == id) {
                host.sftp_bookmarks = next.cloned();
            }
        }
        Ok(())
    }

    pub fn set_host_sftp_follow(&mut self, id: &str, enabled: bool) -> Result<(), DomainError> {
        self.update_host_marks(id, |host| host.sftp_follow_terminal_cwd = Some(enabled))
    }

    pub fn toggle_host_pin(&mut self,id:&str)->Result<(),DomainError>{
        self.update_host_marks(id,|h|h.pinned=(!h.pinned.unwrap_or(false)).then_some(true))
    }

    pub(super) fn update_host_marks(&mut self,id:&str,apply:impl FnOnce(&mut Host))->Result<(),DomainError>{
        if self.find_domain_host(id).is_none(){return Ok(());}
        let mut marks=None;
        self.store.edit_snapshot(|latest|{
            if let Some(host)=latest.payload.hosts.iter_mut().find(|h|h.id==id){
                apply(host);marks=Some((host.pinned,host.last_connected_at,host.distro.clone(),host.sftp_follow_terminal_cwd));
            }
            Ok(())
        })?;
        if let Some((pinned,last_connected,distro,follow))=marks{
            for snapshot in [&mut self.snapshot,&mut *self.last_saved.lock()]{
                if let Some(h)=snapshot.payload.hosts.iter_mut().find(|h|h.id==id){h.pinned=pinned;h.last_connected_at=last_connected;h.distro=distro.clone();h.sftp_follow_terminal_cwd=follow;}
            }
        }
        Ok(())
    }

    /// A tool may have waited for the tunnel to stop. Do not overwrite a
    /// concurrent edit or bring back a rule that another window removed.
    pub(crate) fn save_agent_forwards(&mut self, rules: Vec<PortForwardRule>) -> Result<(), DomainError> {
        use netcatty_domain::credentials::to_persisted_port_forwarding_rules as persisted;
        let mut proposed = self.snapshot.clone();
        proposed.payload.port_forwarding_rules = persisted(&rules);
        proposed.payload.record_populated_collections();
        self.persist_window_checked(&proposed, false, |latest| {
            if persisted(&latest.payload.port_forwarding_rules) != persisted(&self.snapshot.payload.port_forwarding_rules) {
                return Err(DomainError::SyncBlocked("Port forwarding rules changed in another window. Reload and retry.".into()));
            }
            Ok(())
        })?;
        self.snapshot = proposed;
        Ok(())
    }

    pub fn save_quick_forward(&mut self, mut rule: PortForwardRule) -> Result<(), DomainError> {
        rule.order = Some(netcatty_domain::models::next_forward_order(&self.snapshot.payload.port_forwarding_rules));
        self.snapshot.payload.port_forwarding_rules.push(rule);
        if let Err(error) = self.save() {
            self.snapshot.payload.port_forwarding_rules.pop();
            return Err(error);
        }
        Ok(())
    }

    pub fn note_port_forward_connected(&mut self,id:&str)->Result<(),DomainError>{
        if let Some(rule)=self.snapshot.payload.port_forwarding_rules.iter_mut().find(|r|r.id==id){
            rule.last_used_at=Some(Utc::now().timestamp_millis());
            self.save()?;
        }
        Ok(())
    }

    pub fn remember_ssh_host_key(&mut self, record:&netcatty_transport::types::KnownHostRecord)->Result<(),DomainError>{
        use netcatty_domain::credentials::{
            HostKeyInfoLike, create_known_host_from_host_key_info, fingerprint_from_public_key,
            upsert_known_host,
        };
        let now = Utc::now().timestamp_millis();
        let previous = self.snapshot.payload.known_hosts.clone();
        let fp = if record.fingerprint_sha256.trim().is_empty() {
            fingerprint_from_public_key(Some(&record.public_key_openssh))
        } else {
            fingerprint_from_public_key(Some(&record.fingerprint_sha256))
        };
        let incoming = create_known_host_from_host_key_info(
            &HostKeyInfoLike {
                hostname: record.hostname.clone(),
                port: Some(record.port),
                key_type: record.key_type.clone(),
                fingerprint: fp,
                public_key: Some(record.public_key_openssh.clone()),
                known_host_id: None,
            },
            Some(22),
            now,
            None,
        );
        self.snapshot.payload.known_hosts =
            upsert_known_host(&self.snapshot.payload.known_hosts, incoming);
        if let Err(error) = self.save() {
            self.snapshot.payload.known_hosts = previous;
            return Err(error);
        }
        Ok(())
    }
    pub fn forget_ssh_host_key(&mut self,id:&str)->Result<(),DomainError>{
        let previous=self.snapshot.payload.known_hosts.clone();
        self.snapshot.payload.known_hosts.retain(|h|h.id!=id);
        if let Err(error)=self.save(){self.snapshot.payload.known_hosts=previous;return Err(error);} Ok(())
    }

    /// Convert a known SSH host entry into a managed Vault `Host` with a real UUIDv4,
    /// recording `converted_to_host_id` on the `KnownHost` and persisting both collections atomically.
    pub fn convert_known_host_to_host(
        &mut self,
        known_host_id: &str,
    ) -> Result<Option<Host>, DomainError> {
        let Some(kh_idx) = self
            .snapshot
            .payload
            .known_hosts
            .iter()
            .position(|kh| kh.id == known_host_id)
        else {
            return Ok(None);
        };
        if let Some(existing_host_id) = self.snapshot.payload.known_hosts[kh_idx]
            .converted_to_host_id
            .as_deref()
        {
            if self
                .snapshot
                .payload
                .hosts
                .iter()
                .any(|h| h.id == existing_host_id)
            {
                return Ok(None);
            }
        }
        let kh = self.snapshot.payload.known_hosts[kh_idx].clone();
        let now = Utc::now().timestamp_millis();
        let next_order = self
            .snapshot
            .payload
            .hosts
            .iter()
            .enumerate()
            .map(|(idx, h)| h.order.unwrap_or((idx as i64 + 1) * 1000))
            .max()
            .unwrap_or(0)
            + 1000;
        let new_host_id = Uuid::new_v4().to_string();
        let host = sanitize_host(Host {
            id: new_host_id.clone(),
            label: kh.hostname.clone(),
            hostname: kh.hostname.clone(),
            port: Some(kh.port),
            username: String::new(),
            os: "linux".into(),
            group: None,
            tags: Vec::new(),
            protocol: Some(DomainProto::BuiltIn(BuiltInHostProtocol::Ssh)),
            ssh_input_compatibility: Some(false),
            created_at: Some(now),
            order: Some(next_order),
            ..Host::default()
        });

        let mut next = self.snapshot.clone();
        next.payload.known_hosts[kh_idx].converted_to_host_id = Some(new_host_id);
        next.payload.hosts.push(host.clone());
        next.payload.synced_at = now;
        next.payload.record_populated_collections();
        self.persist_window(&next, false)?;
        self.snapshot = next;
        Ok(Some(host))
    }

    pub(super) fn cloud_credentials_key(&self, provider:&str) -> String {
        use sha2::{Digest,Sha256};
        let path=self.root_dir().canonicalize().unwrap_or_else(|_|self.root_dir().to_owned());
        format!("cloud-credentials/{:x}/{provider}",Sha256::digest(path.as_os_str().as_encoded_bytes()))
    }

    pub fn store_cloud_credentials<T:serde::Serialize>(&self, provider:&str, credentials:&T)->Result<(),DomainError>{
        let payload=serde_json::to_string(credentials).map_err(|e|DomainError::Storage(e.to_string()))?;
        self.secrets.set_secret(&self.cloud_credentials_key(provider),&payload)
    }

    pub fn cloud_credentials<T:serde::de::DeserializeOwned>(&self,provider:&str)->Result<Option<T>,DomainError>{
        if provider.starts_with("desktop/") {
            let sync=netcatty_domain::storage::DesktopSync::at(self.root_dir()).ok_or(DomainError::DecryptionFailed)?;
            let credentials=crate::runtime::cloud_connections::desktop::credentials(&sync.login(provider)?)?;
            return serde_json::to_value(credentials).and_then(serde_json::from_value).map(Some).map_err(|_|DomainError::DecryptionFailed);
        }
        self.secrets.get_secret(&self.cloud_credentials_key(provider))?.map(|p|serde_json::from_str(&p).map_err(|e|DomainError::Storage(e.to_string()))).transpose()
    }

    pub fn remove_cloud_credentials(&self,provider:&str)->Result<(),DomainError>{
        self.secrets.delete_secret(&self.cloud_credentials_key(provider))
    }

    pub(crate) fn vault_modified(&self) -> Option<std::time::SystemTime> {
        std::fs::metadata(self.store.vault_file_path()).ok()?.modified().ok()
    }

    pub fn root_dir(&self) -> &Path {
        self.store.root_dir()
    }

    pub fn snapshot(&self) -> &VaultSnapshot {
        &self.snapshot
    }

    pub fn payload(&self) -> &SyncPayload {
        &self.snapshot.payload
    }

    pub fn secrets(&self) -> &Arc<dyn SecretStore> {
        &self.secrets
    }

    /// Persist the current snapshot atomically to disk.
    pub fn save(&mut self) -> Result<(), DomainError> {
        let omitted = self.snapshot.payload.omitted_optional_fields.clone();
        self.snapshot.payload.record_populated_collections();
        let result = self.persist_window(&self.snapshot, false);
        if result.is_err() {
            self.snapshot.payload.omitted_optional_fields = omitted;
        } else {
            // persist_window already projected this window's own view.
            self.snapshot.clone_from(self.last_saved.get_mut());
        }
        result
    }

    pub fn create_snippet_package(&mut self,path:String)->Result<(),DomainError>{
        if self.snapshot.payload.snippet_packages.contains(&path){return Ok(())}
        self.snapshot.payload.snippet_packages.push(path);
        if let Err(error)=self.save(){self.snapshot.payload.snippet_packages.pop();return Err(error);}
        Ok(())
    }

    pub fn create_snippet(&mut self,snippet:Snippet)->Result<(),DomainError>{
        let package=snippet.package.clone().filter(|p|!p.is_empty()&&!self.snapshot.payload.snippet_packages.contains(p));
        if let Some(p)=package.as_ref(){self.snapshot.payload.snippet_packages.push(p.clone())}
        self.snapshot.payload.snippets.push(snippet);
        if let Err(error)=self.save(){self.snapshot.payload.snippets.pop();if package.is_some(){self.snapshot.payload.snippet_packages.pop();}return Err(error);}
        Ok(())
    }

    /// Script deletion also clears bindings added by another window before this write.
    pub fn delete_script_library_rows(&mut self, ids: &[String]) -> Result<(),DomainError> {
        if ids.is_empty(){return Ok(());}
        self.save()?;
        let mut updated=None;
        self.store.edit_snapshot(|latest|{
            remove_library_rows(&mut latest.payload, ids);
            updated=Some(latest.clone());
            Ok(())
        })?;
        let latest=updated.expect("successful vault edit supplies the latest state");
        self.snapshot = latest.into();
        self.last_saved.get_mut().clone_from(&self.snapshot);
        Ok(())
    }

    /// Commit a script and its explicit connection queues together. Never publish
    /// another window's unrelated host fields into this window's save baseline.
    pub(crate) fn edit_agent_script(
        &mut self,
        name: &str,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value, DomainError> {
        let mut reply = serde_json::Value::Null;
        let mut queues = std::collections::HashMap::new();
        let latest = self.store.edit_snapshot_if_changed(|snapshot| {
            let p = &mut snapshot.payload;
            let before: std::collections::HashMap<_, _> = p.hosts.iter().map(|h| {
                (h.id.clone(), (h.login_script_id.clone(), h.connect_script_ids.clone()))
            }).collect();
            reply = netcatty_domain::catty_vault_tools::apply_catalog_tool(p, name, args)
                .expect("registered script operation");
            if reply["ok"] != true || name == "host_connect_scripts_list" {
                return Ok(false);
            }
            for h in &p.hosts {
                let bindings = (h.login_script_id.clone(), h.connect_script_ids.clone());
                if before.get(&h.id) != Some(&bindings) || reply["hostId"] == h.id {
                    queues.insert(h.id.clone(), bindings);
                }
            }
            p.synced_at = Utc::now().timestamp_millis();
            Ok(true)
        })?;
        if reply["ok"] == true && name != "host_connect_scripts_list" {
            for state in [&mut self.snapshot, self.last_saved.get_mut()] {
                let p = &mut state.payload;
                p.synced_at = latest.payload.synced_at;
                if let Some(id) = Self::agent_script_id(&reply) {
                    let next = latest.payload.snippets.iter().find(|s| s.id == id);
                    match next {
                        Some(row) => match p.snippets.iter_mut().find(|s| s.id == id) {
                            Some(existing) => existing.clone_from(row),
                            None => p.snippets.push(row.clone()),
                        },
                        None => p.snippets.retain(|s| s.id != id),
                    }
                }
                for h in &mut p.hosts {
                    if let Some((login, queue)) = queues.get(&h.id) {
                        h.login_script_id.clone_from(login);
                        h.connect_script_ids.clone_from(queue);
                    }
                }
            }
        }
        Ok(reply)
    }

    pub(crate) fn agent_script_id(reply: &serde_json::Value) -> Option<&str> {
        [ &reply["script"]["id"], &reply["snippet"]["id"], &reply["scriptId"], &reply["snippetId"] ]
            .into_iter().find_map(serde_json::Value::as_str)
    }

    /// Run an agent edit against the latest notes under the store lock. Only
    /// publish the new rows after a successful write. Validation errors return
    /// their tool response without writing or advancing this window's baseline.
    pub(crate) fn edit_agent_notes<T>(
        &mut self,
        edit: impl FnOnce(&mut SyncPayload) -> (bool, T),
    ) -> Result<T, DomainError> {
        let mut result = None;
        let latest = self.store.edit_snapshot_if_changed(|snapshot| {
            let (changed, reply) = edit(&mut snapshot.payload);
            if changed {
                snapshot.payload.synced_at = Utc::now().timestamp_millis();
            }
            result = Some((changed, reply));
            Ok(changed)
        })?;
        let (changed, reply) = result.expect("the store ran the edit");
        if changed {
            self.accept_saved_notes(&latest);
        }
        Ok(reply)
    }

    fn accept_saved_notes(&mut self, latest: &VaultSnapshot) {
        // Other collections still represent this window's previous projection.
        for state in [&mut self.snapshot, self.last_saved.get_mut()] {
            state.payload.notes.clone_from(&latest.payload.notes);
            state.payload.note_groups.clone_from(&latest.payload.note_groups);
            state.payload.synced_at = latest.payload.synced_at;
        }
    }

    /// Apply a confirmed Notes deletion to the latest raw vault. Other windows
    /// may have changed Note bodies, added folder members or written fields
    /// that this version does not know how to project.
    pub fn delete_note_target(&mut self, target: &crate::chrome::vault::notes::NoteDeleteTarget) -> Result<bool, DomainError> {
        use crate::chrome::vault::notes::NoteDeleteTarget;
        use netcatty_domain::models::is_note_group_inside;
        let mut kept_concurrent_edit = false;
        let latest = self.store.edit_snapshot_fields(|json| {
            let payload = &mut json["payload"];
            let mut changed = false;
            match target {
                NoteDeleteTarget::Note(id) => {
                    if let Some(rows) = payload.get_mut("notes").and_then(serde_json::Value::as_array_mut) {
                        if let Some(index) = rows.iter().position(|row| row["id"].as_str() == Some(id.as_str())) {
                            let current: Note = serde_json::from_value(rows[index].clone())
                                .map_err(|error| DomainError::Storage(error.to_string()))?;
                            let base = self.snapshot.payload.notes.iter().find(|note| &note.id == id);
                            if base == Some(&current) {
                                rows.remove(index);
                                changed = true;
                            } else {
                                // Same rule as rebase_pending_vault_notes when local deleted a note
                                // and another window edited it concurrently.
                                kept_concurrent_edit = true;
                            }
                        }
                    }
                }
                NoteDeleteTarget::Group(group) => {
                    if let Some(groups) = payload.get_mut("noteGroups").and_then(serde_json::Value::as_array_mut) {
                        let count = groups.len();
                        groups.retain(|entry| !is_note_group_inside(entry.as_str(), group));
                        changed |= groups.len() != count;
                    }
                    if let Some(rows) = payload.get_mut("notes").and_then(serde_json::Value::as_array_mut) {
                        for row in rows {
                            if is_note_group_inside(row["group"].as_str(), group) {
                                if let Some(note) = row.as_object_mut() {
                                    note.remove("group");
                                    changed = true;
                                }
                            }
                        }
                    }
                }
            }
            if changed {
                payload["syncedAt"] = Utc::now().timestamp_millis().into();
            }
            Ok(())
        })?;
        self.accept_saved_notes(&latest);
        Ok(kept_concurrent_edit)
    }

    pub fn save_quick_script(&mut self,snippet:Snippet,new:bool)->Result<(),DomainError>{
        let mut data=self.store.load_snapshot()?.payload;
        let id=snippet.id.clone();
        let existing=data.snippets.iter().position(|s|s.id==id);
        if let (false, Some(i)) = (new, existing) {
            let original = self.snapshot.payload.snippets.iter().find(|s| s.id == id);
            if original != Some(&data.snippets[i]) && snippet != data.snippets[i] {
                return Err(DomainError::SyncBlocked("This snippet changed in another window. Copy your draft and reopen the snippet.".into()));
            }
        }
        let expected = data.snippets.clone();
        let (position,previous)=match (existing,new) {
            (Some(i),false)=>(i,Some(std::mem::replace(&mut data.snippets[i],snippet))),
            (None,true)=>{let i=data.snippets.len();data.snippets.push(snippet);(i,None)},
            (Some(_),true)=>return Err(DomainError::Storage("Script already exists".into())),
            (None,false)=>return Err(DomainError::Storage("Script was removed".into())),
        };
        let script=&data.snippets[position];
        if let Some(group)=script.package.as_ref().filter(|g|!g.is_empty()&&!data.snippet_packages.contains(g)) {
            data.snippet_packages.push(group.clone());
        }
        if script.trigger==Some(DomainTrigger::OnConnect) || previous.as_ref().is_some_and(|p|p.trigger==Some(DomainTrigger::OnConnect)) {
            let explicit=|s:&Snippet,id:&str|s.targets_all_hosts!=Some(true)&&s.targets.iter().flatten().any(|t|t==id);
            for host in &mut data.hosts {
                let was_explicit=previous.as_ref().is_some_and(|p|explicit(p,&host.id));
                let add=script.trigger==Some(DomainTrigger::OnConnect)&&explicit(script,&host.id)&&!was_explicit;
                let remove=script.trigger!=Some(DomainTrigger::OnConnect)||script.targets_all_hosts==Some(true)||(was_explicit&&!explicit(script,&host.id));
                if !add && !remove {continue;}
                let mut queue=host.connect_script_ids.clone().unwrap_or_else(||{
                    let mut entries=Vec::new();
                    let mut sorted:Vec<_>=data.snippets.iter().collect();
                    sorted.sort_by_key(|s|s.order.unwrap_or(i64::MAX));
                    for item in host.login_script_id.iter().filter_map(|id| data.snippets.iter().find(|s|&s.id==id)).chain(sorted) {
                        if item.kind==Some(DomainSnippetKind::Script)&&item.trigger==Some(DomainTrigger::OnConnect)
                            && (explicit(item,&host.id)||host.login_script_id.as_ref()==Some(&item.id)&&item.targets_all_hosts==Some(true))
                            && !entries.contains(&item.id){entries.push(item.id.clone());}
                    }
                    entries
                });
                queue.retain(|id|id!=&script.id || !remove);
                if add && !queue.contains(&script.id){queue.push(script.id.clone());}
                host.connect_script_ids=Some(queue);
            }
        }
        self.replace_payload_checked(data, |latest| {
            if latest.snippets != expected {
                return Err(DomainError::SyncBlocked("The snippet library changed during save. Retry the operation.".into()));
            }
            Ok(())
        })
    }

    pub fn seed_completion_history(&mut self,host:String,commands:Vec<String>)->Result<(),DomainError>{
        if commands.is_empty() || self.snapshot.completion_history_cleared || self.snapshot.completion_seeded_hosts.contains(&host){return Ok(())}
        let before=self.snapshot.completion_history.clone();let now=chrono::Utc::now().timestamp_millis();
        for command in commands.into_iter().rev(){netcatty_domain::completion_history::record(&mut self.snapshot.completion_history,&command,&host,std::env::consts::OS,now)}
        self.snapshot.completion_seeded_hosts.push(host);
        if let Err(e)=self.save(){self.snapshot.completion_seeded_hosts.pop();self.snapshot.completion_history=before;return Err(e)}
        Ok(())
    }

    pub fn update_shell_history(&mut self, cleared:bool, update: impl FnOnce(&mut Vec<netcatty_domain::models::ShellHistoryEntry>, &mut Vec<netcatty_domain::completion_history::Entry>))->Result<(),DomainError>{
        let before=(self.snapshot.shell_history.clone(),self.snapshot.completion_history.clone());
        let was_cleared=self.snapshot.completion_history_cleared;
        self.snapshot.completion_history_cleared|=cleared;
        let snapshot = &mut *self.snapshot;
        update(&mut snapshot.shell_history,&mut snapshot.completion_history);
        if self.snapshot.shell_history!=before.0 || self.snapshot.completion_history!=before.1 || was_cleared!=self.snapshot.completion_history_cleared {
            if let Err(error)=self.save(){self.snapshot.completion_history_cleared=was_cleared;(self.snapshot.shell_history,self.snapshot.completion_history)=before;return Err(error)}
        }
        Ok(())
    }

    // Full replacements can rotate or remove a key while the current window
    // remains open. Partial host imports must leave unrelated keys alone.
    fn stage_desktop_passphrases(
        &self,
        payload: &mut SyncPayload,
        rollback: &mut Vec<(String, Option<String>)>,
    ) -> Result<(), DomainError> {
        if !self.store.shares_desktop() { return Ok(()); }
        let mut latest = self.store.load_snapshot()?;
        for key in &mut latest.payload.keys {
            secret_seal::hydrate_key_from_secrets(&*self.secrets, key);
        }
        let mut previous: BTreeMap<_, _> = latest.payload.keys.iter()
            .map(|key| (key.id.as_str(), key)).collect();
        let mut stage = |id: &str, value: Option<String>| -> Result<(), DomainError> {
            let slot = format!("key:{id}:passphrase");
            let old = self.load_secret(&slot)?;
            if old != value {
                self.set_optional_host_secret(&slot, value.as_deref())?;
                rollback.push((slot, old));
            }
            Ok(())
        };
        for key in &mut payload.keys {
            let old = previous.remove(key.id.as_str());
            if key.passphrase.is_none() && key.save_passphrase == Some(true)
                && old.is_some_and(|prior| prior.private_key == key.private_key
                    && prior.file_path == key.file_path && prior.public_key == key.public_key)
            {
                continue;
            }
            let incoming = key.passphrase.take()
                .filter(|s| !s.is_empty() && key.save_passphrase != Some(false));
            if incoming.is_some() { key.save_passphrase = Some(true); }
            else if key.save_passphrase == Some(true) { key.save_passphrase = Some(false); }
            stage(&key.id, incoming)?;
        }
        for id in previous.keys() { stage(id, None)?; }
        Ok(())
    }

    /// Replace the in-memory `SyncPayload` (e.g., after Cloud Sync pull/merge) and persist.
    pub fn replace_payload(&mut self, payload: SyncPayload) -> Result<(), DomainError> {
        self.replace_payload_checked(payload, |_| Ok(()))
    }

    pub(crate) fn replace_payload_if_chats_unchanged(&mut self, payload: SyncPayload, expected: &SyncPayload) -> Result<(), DomainError> {
        self.apply_cloud_revision(payload, expected, false)
    }

    pub(crate) fn restore_empty_vault_if_chats_unchanged(&mut self, payload: SyncPayload, expected: &SyncPayload) -> Result<(), DomainError> {
        self.apply_cloud_revision(payload, expected, true)
    }

    fn apply_cloud_revision(&mut self, mut payload: SyncPayload, expected: &SyncPayload, empty: bool) -> Result<(), DomainError> {
        if self.store.shares_desktop() && expected.ai_sessions.is_none() {
            payload.ai_sessions = None;
        }
        let check_chats = payload.ai_sessions.is_some();
        self.replace_payload_checked(payload, |latest| {
            if (empty && latest.has_vault_entities()) || (check_chats &&
                (latest.ai_sessions != expected.ai_sessions || latest.sync_meta != expected.sync_meta)) {
                return Err(DomainError::SyncBlocked("The local vault changed. Review the changes again.".into()));
            }
            Ok(())
        })
    }

    /// A second window can add data after the last cloud read. Recheck the
    /// empty-vault condition inside the same transaction that applies recovery.
    pub(crate) fn restore_empty_vault(&mut self, payload: SyncPayload) -> Result<(), DomainError> {
        self.replace_payload_checked(payload, |latest| {
            if latest.has_vault_entities() {
                return Err(DomainError::SyncBlocked(
                    "The local vault changed. Review recovery again.".into(),
                ));
            }
            Ok(())
        })
    }

    fn replace_payload_checked(
        &mut self,
        mut payload: SyncPayload,
        validate: impl Fn(&SyncPayload) -> Result<(), DomainError>,
    ) -> Result<(), DomainError> {
        // A partial settings object may arrive before the previous cloud
        // choice has been written into settings.json. Preserve that field on
        // this window's side of the three-way merge, so a newer peer edit wins.
        // Whole vault replacements without settings and explicit "navigate"
        // resets must still take effect.
        const TREE_MODE: &str = "sftpTreeDoubleClickBehavior";
        if let Some(fields) = payload.raw_settings_json.as_mut().and_then(serde_json::Value::as_object_mut) {
            if !fields.get(TREE_MODE).is_some_and(netcatty_domain::models::AppSettings::valid_tree_double_click) {
                let saved = self.snapshot.payload.raw_settings_json.as_ref()
                    .and_then(|settings| settings.get(TREE_MODE))
                    .filter(|value| netcatty_domain::models::AppSettings::valid_tree_double_click(value));
                if let Some(mode) = saved {
                    fields.insert(TREE_MODE.into(), mode.clone());
                    if let Some(settings) = payload.settings.as_mut() {
                        settings.sftp_tree_double_click_behavior = mode.as_str().unwrap().into();
                    }
                } else {
                    fields.remove(TREE_MODE);
                }
            }
        }
        let _lock=self.host_credential_lock()?;
        let mut staged = Vec::new();
        let baseline = self.store.load_snapshot()?.payload;
        netcatty_domain::importers::managed_sources::retain_local_managed_sources(&baseline, &mut payload);
        for group in &mut payload.group_configs {
            group.sanitize_for_vault();
        }
        for host in &mut payload.hosts {
            host.apply_local_host_defaults();
        }
        payload.record_populated_collections();
        netcatty_domain::models::repair_duplicate_note_ids(&mut payload.notes);
        self.protect_provider_preferences(&mut payload)?;
        let shared_ai=self.take_shared_ai(&mut payload);
        let old_secrets = self.proxy_password_keys();
        let mut old_host_secrets=Vec::new();
        let result = self.stage_desktop_passphrases(&mut payload, &mut old_host_secrets)
            .and_then(|()| self.stage_host_payload_secrets(&mut payload,&mut old_host_secrets)).and_then(|()|self.protect_imported_proxy_passwords(&mut payload, &mut staged)).and_then(|()| {
            let previous = std::mem::replace(&mut self.snapshot.payload, payload);
            let result = self.persist_window_checked_and_update(&self.snapshot, true, |latest| {
                validate(&latest.payload)?;
                if latest.payload.extras.get("managedSources") != baseline.extras.get("managedSources")
                    || (baseline.extras.get("managedSources").and_then(|v| v.as_array()).is_some_and(|r| !r.is_empty())
                        && latest.payload.hosts != baseline.hosts) {
                    return Err(DomainError::SyncBlocked("Managed SSH sources changed. Retry the operation.".into()));
                }
                Ok(())
            }, |merged| {
                if !shared_ai.is_empty() {
                    let settings = merged.payload.raw_settings_json.get_or_insert_with(|| serde_json::json!({}));
                    for (name,value) in shared_ai { settings["ai"][name]=value; }
                }
            });
            if result.is_err() {
                self.snapshot.payload = previous;
            } else if !self.store.shares_desktop() {
                secret_seal::hydrate_snapshot_from_secrets(&*self.secrets, &mut self.snapshot);
                secret_seal::hydrate_snapshot_from_secrets(&*self.secrets, &mut self.last_saved.lock());
            }
            result
        });
        if result.is_err() {
            for key in staged { let _ = self.delete_secret(&key); }
            for (key,value) in old_host_secrets.iter().rev(){ self.set_optional_host_secret(key,value.as_deref())?; }
        } else { self.release_proxy_passwords(&old_secrets); }
        result
    }

    /// Store a host secret (password / passphrase) in the OS Keychain instead of plaintext.
    pub fn store_secret(&self, key: &str, value: &str) -> Result<(), DomainError> {
        self.secrets.set_secret(key, value)
    }

    pub fn load_secret(&self, key: &str) -> Result<Option<String>, DomainError> {
        self.secrets.get_secret(key)
    }

    pub fn delete_secret(&self, key: &str) -> Result<(), DomainError> {
        self.secrets.delete_secret(key)
    }

    // -----------------------------------------------------------------------
    // Lossless UI <-> Domain Projections
    // -----------------------------------------------------------------------

}


pub(super) fn remove_library_rows(payload:&mut SyncPayload, ids:&[String]) {
    payload.snippets.retain(|s|!ids.contains(&s.id));
    for h in &mut payload.hosts {
        if h.login_script_id.as_ref().is_some_and(|id|ids.contains(id)){h.login_script_id=None;}
        if let Some(q)=&mut h.connect_script_ids {q.retain(|id|!ids.contains(id));}
    }
}

impl VaultRuntime {
    pub(crate) fn edit_host_highlights(
        &mut self,
        id: &str,
        edit: netcatty_terminal::view::HostHighlightEdit,
    ) -> Result<(), DomainError> {
        use netcatty_terminal::view::HostHighlightEdit::*;
        use serde_json::Value;
        const ENABLED: &str = "keywordHighlightEnabled";
        const RULES: &str = "keywordHighlightRules";

        // Mutate only the two host fields in the locked snapshot. In particular,
        // a stale color picker must not replace newer rules or undo a deletion.
        let latest = self.store.edit_snapshot_if_changed(|snapshot| {
            let host = snapshot.payload.hosts.iter_mut().find(|h| h.id == id)
                .ok_or_else(|| DomainError::Validation("Host no longer exists".into()))?;
            let fields = &mut host.extras;
            match edit {
                ToggleEnabled => {
                    let enabled = fields.get(ENABLED).and_then(Value::as_bool).unwrap_or(false);
                    fields.insert(ENABLED.into(), (!enabled).into());
                }
                Clear => {
                    fields.insert(RULES.into(), Value::Array(Vec::new()));
                    fields.insert(ENABLED.into(), false.into());
                }
                Add(rule) => {
                    let value = fields.entry(RULES.to_owned()).or_default();
                    if value.is_null() {
                        *value = Value::Array(Vec::new());
                    }
                    let rows = value.as_array_mut().ok_or_else(|| {
                        DomainError::Validation("Invalid host highlight rules".into())
                    })?;
                    rows.push(serde_json::json!(rule));
                    fields.insert(ENABLED.into(), true.into());
                }
                change => {
                    // Patch JSON in place so fields from newer clients survive.
                    let Some(rows) = fields.get_mut(RULES).and_then(Value::as_array_mut) else {
                        return Ok(false);
                    };
                    let before = rows.len();
                    let mut changed = false;
                    rows.retain_mut(|row| {
                        let Some(id) = row.get("id").and_then(Value::as_str) else {
                            return true;
                        };
                        match &change {
                            Delete(target) if target == id => return false,
                            Color(target, color) if target == id => {
                                if row["color"].as_str() != Some(color.as_str()) {
                                    row["color"] = color.clone().into();
                                    changed = true;
                                }
                            }
                            Toggle(target) if target == id => {
                                row["enabled"] = (!row["enabled"].as_bool().unwrap_or(false)).into();
                                changed = true;
                            }
                            _ => {}
                        }
                        true
                    });
                    return Ok(changed || before != rows.len());
                }
            }
            Ok(true)
        })?;
        if let Some(saved) = latest.payload.hosts.iter().find(|h| h.id == id) {
            for snapshot in [&mut self.snapshot, &mut *self.last_saved.lock()] {
                if let Some(host) = snapshot.payload.hosts.iter_mut().find(|h| h.id == id) {
                    for key in [RULES, ENABLED] {
                        if let Some(value) = saved.extras.get(key) {
                            host.extras.insert(key.into(), value.clone());
                        } else {
                            host.extras.remove(key);
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod highlight_tests;
