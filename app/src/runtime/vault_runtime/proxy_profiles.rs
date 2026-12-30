use super::*;
use crate::chrome::vault::proxies::{is_encrypted_credential_placeholder, ProxyIdentityOption};

const PASSWORD_REF: &str = "gpuiPasswordRef";
// Valid Chromium v10 (3-byte header + 16-byte AES block) placeholder recognized by
// `netcatty_domain::credentials::is_encrypted_credential_placeholder`.
pub(super) const UNAVAILABLE: &str = "enc:v1:djEwAAAAAAAAAAAAAAAAAAAAAA==";

fn secret_key(profile: &ProxyProfile) -> Option<String> {
    let version = profile.config.extras.get(PASSWORD_REF)?.as_str()?;
    let version = Uuid::parse_str(version).ok()?;
    Some(format!("proxy:{}:password:{version}", profile.id))
}

// Only a locally selected path may be opened. The portable host field
// contains an opaque revision, never an absolute path or inline key material.
fn vpn_key(profile: &ProxyProfile) -> Option<String> {
    if profile.config.kind != ProxyType::OpenVpn { return None; }
    let version = Uuid::parse_str(&profile.config.host).ok()?;
    Some(format!("proxy:{}:ovpn:{version}", profile.id))
}

fn profile_keys(profile: &ProxyProfile) -> impl Iterator<Item = String> {
    [secret_key(profile), vpn_key(profile)].into_iter().flatten()
}

impl VaultRuntime {
    pub(crate) fn openvpn_path(&self, profile: &ProxyProfile) -> Result<Option<String>, DomainError> {
        match vpn_key(profile) {
            Some(key) => self.load_secret(&key),
            None => Ok(None),
        }
    }

    pub fn proxy_profile_password(
        &self,
        profile: &ProxyProfile,
    ) -> Result<Option<String>, DomainError> {
        if let Some(key) = secret_key(profile) {
            return self
                .load_secret(&key)?
                .map(Some)
                .ok_or_else(|| DomainError::Storage("Saved proxy password is unavailable".into()));
        }
        Ok(profile.config.password.clone())
    }

    pub(crate) fn cloud_payload(&self) -> Result<SyncPayload, DomainError> {
        self.cloud_payload_with_chats(true)
    }

    pub(crate) fn cloud_payload_with_chats(&self, include_chats: bool) -> Result<SyncPayload, DomainError> {
        let (unread, _) = netcatty_domain::FileVaultStore::desktop_unread_hosts(self.root_dir())?;
        let mut data = self.portable_collections(include_chats, &unread)?;
        crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(self.root_dir().into())?.export_cloud_preferences(&mut data)?;
        self.unseal_provider_preferences(&mut data)?;
        Ok(data)
    }

    pub fn portable_payload(&self) -> Result<SyncPayload, DomainError> {
        self.portable_collections(true, &Default::default())
    }

    fn portable_collections(&self, include_chats: bool, omit: &std::collections::HashSet<String>) -> Result<SyncPayload, DomainError> {
        let _guard = self.host_credential_lock()?;
        let mut payload = self.export_collections(false, include_chats, omit)?;
        netcatty_domain::importers::managed_sources::strip_managed_sources(&mut payload);
        Ok(payload)
    }

    // Only a CSV export can omit unreadable optional fields with a warning.
    // Cloud and backup payloads must remain all-or-nothing.
    pub(super) fn payload_for_export(&self, csv: bool) -> Result<SyncPayload, DomainError> {
        // Settings and the main window own separate handles to the same store.
        let _guard = self.host_credential_lock()?;
        self.payload_for_export_locked(csv)
    }

    pub(super) fn payload_for_export_locked(&self, csv: bool) -> Result<SyncPayload, DomainError> {
        self.export_collections(csv, !csv, &Default::default())
    }

    fn export_collections(&self, csv: bool, include_chats: bool, omit: &std::collections::HashSet<String>) -> Result<SyncPayload, DomainError> {
        let optional = |result: Result<Option<String>, DomainError>| match result {
            Err(_) if csv => Ok(Some(UNAVAILABLE.to_owned())),
            other => other,
        };
        let mut payload = if include_chats {
            self.store.load_snapshot_with_chats()?.payload
        } else {
            self.store.load_snapshot()?.payload
        };
        payload.hosts.retain(|host| !omit.contains(&host.id));
        if csv {
            for identity in &mut payload.identities {
                identity.password = optional(self.identity_password(identity))?;
            }
        } else {
            self.export_identity_passwords(&mut payload)?;
        }
        for key in &mut payload.keys {
            if key.passphrase.is_none() && key.save_passphrase==Some(true) {
                key.passphrase = optional(self.load_secret(&format!("key:{}:passphrase", key.id)))?;
            }
            let sealed_private = key
                .extras
                .remove(secret_seal::KEY_PRIVATE_KEY_MARKER)
                .and_then(|v| v.as_bool())
                == Some(true);
            if sealed_private && key.private_key.is_empty() {
                let loaded = optional(self.load_secret(&secret_seal::key_private_key_slot(&key.id)))?;
                match loaded {
                    Some(pem) => key.private_key = pem,
                    None if !csv => {
                        return Err(DomainError::SecretStore(
                            "Saved SSH private key is unavailable".into(),
                        ));
                    }
                    None => {}
                }
            }
        }
        for group in &mut payload.group_configs { *group=self.group_for_edit(group)?; }
        for host in &mut payload.hosts {
            let serial = host.protocol.as_ref().and_then(DomainProto::built_in) == Some(BuiltInHostProtocol::Serial);
            let referenced=host.extras.remove("gpuiHostPassword").and_then(|v|v.as_bool())==Some(true);
            if !serial && host.save_password==Some(false){host.password=None;}
            else if host.password.is_none(){
                host.password=self.load_secret(&format!("host:password:{}",host.id))?;
                if referenced && host.password.is_none(){return Err(DomainError::SecretStore("Saved host password is unavailable".into()));}
            }
            host.telnet_password=self.host_telnet_password(host)?;
            host.extras.remove("gpuiTelnetPassword");
            if let Some(proxy)=&mut host.proxy_config{
                proxy.password = optional(self.host_proxy_password(&host.id,proxy))?;
                proxy.extras.remove("gpuiHostProxyPassword");
            }
            let sealed_totp = host
                .extras
                .remove(secret_seal::HOST_TOTP_URI_MARKER)
                .and_then(|v| v.as_bool())
                == Some(true);
            if sealed_totp {
                if let Some(totp) = host.totp.as_mut() {
                    if totp.uri.is_empty() {
                        if let Some(uri) =
                            optional(self.load_secret(&secret_seal::host_totp_uri_slot(&host.id)))?
                        {
                            totp.uri = uri;
                        }
                    }
                }
            }
        }
        for profile in &mut payload.proxy_profiles {
            profile.config.password = optional(self.proxy_profile_password(profile))?;
            profile.config.extras.remove(PASSWORD_REF);
        }
        Ok(payload)
    }

    pub(super) fn protect_imported_proxy_passwords(
        &self,
        payload: &mut SyncPayload,
        staged: &mut Vec<String>,
    ) -> Result<(), DomainError> {
        if self.store.shares_desktop(){return Ok(())}
        for profile in &mut payload.proxy_profiles {
            let Some(password) = profile.config.password.as_ref() else {
                if secret_key(profile).is_some() {
                    self.proxy_profile_password(profile)?;
                }
                continue;
            };
            if is_encrypted_credential_placeholder(Some(password)) {
                continue;
            }
            let existing = self
                .payload()
                .proxy_profiles
                .iter()
                .find(|p| p.id == profile.id);
            if let Some(old) = existing.filter(|old| {
                secret_key(old).is_some()
                    && self.proxy_profile_password(old).ok().flatten().as_ref() == Some(password)
            }) {
                profile
                    .config
                    .extras
                    .insert(PASSWORD_REF.into(), old.config.extras[PASSWORD_REF].clone());
            } else {
                let version = Uuid::new_v4();
                let key = format!("proxy:{}:password:{version}", profile.id);
                self.store_secret(&key, password)?;
                staged.push(key);
                profile
                    .config
                    .extras
                    .insert(PASSWORD_REF.into(), version.to_string().into());
            }
            profile.config.password = None;
        }
        Ok(())
    }

    pub(crate) fn set_default_proxy_profile_id(
        &mut self,
        default_id: Option<String>,
    ) -> Result<(), DomainError> {
        // SettingsRuntime already owns this key. A window refresh must not
        // publish a default AppSettings over the mounted profile.
        if self.shares_desktop() { return Ok(()); }
        let normalized = default_id.filter(|id| !id.is_empty());
        let current = self
            .snapshot
            .payload
            .settings
            .as_ref()
            .and_then(|s| s.default_proxy_profile_id.as_deref())
            .filter(|id| !id.is_empty());
        if current == normalized.as_deref() {
            return Ok(());
        }
        if self.snapshot.payload.settings.is_some() || normalized.is_some() {
            self.snapshot
                .payload
                .settings
                .get_or_insert_with(Default::default)
                .default_proxy_profile_id = normalized;
            self.save()?;
        }
        Ok(())
    }

    pub(crate) fn proxy_state(&self) -> ProxiesState {
        let payload = self.payload();
        let default_id = payload
            .settings
            .as_ref()
            .and_then(|s| s.default_proxy_profile_id.as_ref());
        let mut state = ProxiesState::default();
        state.available_identities = payload
            .identities
            .iter()
            .map(|i| ProxyIdentityOption {
                id: i.id.clone(),
                label: i.label.clone(),
                username: i.username.clone(),
                password: self.identity_password(i).unwrap_or_else(|_|Some(UNAVAILABLE.into())),
            })
            .collect();
        for id in payload
            .hosts
            .iter()
            .filter_map(|h| h.proxy_profile_id.as_ref())
            .chain(
                payload
                    .group_configs
                    .iter()
                    .filter_map(|g| g.proxy_profile_id.as_ref()),
            )
        {
            *state.profile_usage_counts.entry(id.clone()).or_default() += 1;
        }
        let mut ordered = payload.proxy_profiles.iter().enumerate().collect::<Vec<_>>();
        ordered.sort_by_key(|(index,p)| (
            p.order.unwrap_or((*index as i64 + 1) * 1000), &p.label, &p.id,
        ));
        for (_, profile) in ordered {
            let cfg = &profile.config;
            let password = self
                .proxy_profile_password(profile)
                .unwrap_or_else(|_| Some(UNAVAILABLE.into()));
            let has_auth = [&cfg.identity_id, &cfg.username, &password]
                .iter()
                .any(|s| s.as_deref().is_some_and(|s| !s.is_empty()));
            for (map, value) in [
                (&mut state.profile_passwords, &password),
                (&mut state.profile_usernames, &cfg.username),
                (&mut state.profile_identity_ids, &cfg.identity_id),
            ] {
                if let Some(value) = value {
                    map.insert(profile.id.clone(), value.clone());
                }
            }
            state.profiles.push(ProxyProfileItem {
                id: profile.id.clone(),
                name: profile.label.clone(),
                kind: match cfg.kind {
                    ProxyType::OpenVpn => ProxyKind::OpenVpn,
                    ProxyType::Command => ProxyKind::ProxyCommand,
                    ProxyType::Http => ProxyKind::Http,
                    ProxyType::Socks5 => ProxyKind::Socks5,
                },
                endpoint: if cfg.kind == ProxyType::OpenVpn {
                    self.openvpn_path(profile).ok().flatten().unwrap_or_default()
                } else if cfg.kind == ProxyType::Command {
                    cfg.command.clone().unwrap_or_default()
                } else {
                    format!("{}:{}", cfg.host, cfg.port)
                },
                is_global_default: default_id == Some(&profile.id),
                has_auth,
            });
        }
        state
    }

    fn proxy_from_ui(
        &self,
        item: &ProxyProfileItem,
        state: &ProxiesState,
        now: i64,
        staged: &mut Vec<String>,
    ) -> Result<ProxyProfile, DomainError> {
        let old = self
            .payload()
            .proxy_profiles
            .iter()
            .find(|p| p.id == item.id);
        let (kind, host, port, command) = match item.kind {
            ProxyKind::OpenVpn => {
                let previous = old.filter(|o| o.config.kind == ProxyType::OpenVpn);
                let current = previous.map(|o| self.openvpn_path(o)).transpose()?.flatten();
                let version = if let Some(o) = previous.filter(|_| {
                    item.endpoint.is_empty() || current.as_ref() == Some(&item.endpoint)
                }) {
                    o.config.host.clone()
                } else {
                    if item.endpoint.is_empty() {
                        return Err(DomainError::Storage("Select a local .ovpn file".into()));
                    }
                    // Binding a synced profile on a second device must not
                    // invalidate the first device's reference. Changes to an
                    // existing binding use a new slot for transactional rollback.
                    let version = previous.filter(|_| current.is_none())
                        .and_then(|o| Uuid::parse_str(&o.config.host).ok())
                        .unwrap_or_else(Uuid::new_v4);
                    let key = format!("proxy:{}:ovpn:{version}", item.id);
                    self.store_secret(&key, &item.endpoint)?;
                    staged.push(key);
                    version.to_string()
                };
                (ProxyType::OpenVpn, version, 0, None)
            }
            ProxyKind::ProxyCommand => (
                ProxyType::Command,
                String::new(),
                0,
                Some(item.endpoint.clone()),
            ),
            _ => {
                let http = item.kind == ProxyKind::Http;
                let (host, port) = split_endpoint(&item.endpoint, if http { 8080 } else { 1080 });
                (
                    if http {
                        ProxyType::Http
                    } else {
                        ProxyType::Socks5
                    },
                    host,
                    port,
                    None,
                )
            }
        };
        let mut profile = ProxyProfile {
            id: item.id.clone(),
            label: item.name.clone(),
            created_at: old.map_or(now, |o| o.created_at),
            updated_at: old.and_then(|o| o.updated_at),
            order: old.and_then(|o| o.order),
            extras: old.map(|o| o.extras.clone()).unwrap_or_default(),
            config: ProxyConfig {
                kind,
                host,
                port,
                command,
                username: state.profile_usernames.get(&item.id).cloned(),
                identity_id: state.profile_identity_ids.get(&item.id).cloned(),
                password: old.and_then(|o| o.config.password.clone()),
                extras: old.map(|o| o.config.extras.clone()).unwrap_or_default(),
            },
        };
        let desired = state.profile_passwords.get(&item.id);
        let current = old.map(|o| self.proxy_profile_password(o)).transpose();
        let unchanged = match current {
            Ok(current) => desired == current.flatten().as_ref(),
            Err(_) => desired.map(String::as_str) == Some(UNAVAILABLE),
        };
        if !unchanged {
            profile.config.password = None;
            profile.config.extras.remove(PASSWORD_REF);
            if let Some(value) = desired {
                if is_encrypted_credential_placeholder(Some(value)) {
                    return Err(DomainError::Storage(
                        "Unlock the proxy password before copying it".into(),
                    ));
                }
                if self.store.shares_desktop(){
                    profile.config.password=Some(value.clone());
                    profile.updated_at=Some(now);
                    return Ok(profile);
                }
                let version = Uuid::new_v4();
                let key = format!("proxy:{}:password:{version}", item.id);
                self.store_secret(&key, value)?;
                staged.push(key);
                profile
                    .config
                    .extras
                    .insert(PASSWORD_REF.into(), version.to_string().into());
            }
        }
        if old != Some(&profile) {
            profile.updated_at = Some(now);
        }
        Ok(profile)
    }

    pub(super) fn prepare_proxy_order_and_copy(
        &self,
        profiles: &mut [ProxyProfile],
        duplicate: Option<(&str, &str)>,
    ) {
        if let Some((source_id, copy_id)) = duplicate {
            let source = self.payload().proxy_profiles.iter().find(|p| p.id == source_id);
            let copy = profiles.iter_mut().find(|p| p.id == copy_id);
            if let (Some(source), Some(copy)) = (source, copy) {
                copy.order = source.order;
                copy.extras.clone_from(&source.extras);
                // A password reference is scoped to the profile id. Keep the copy's
                // freshly staged secret even when the original has unknown fields.
                for (key, value) in &source.config.extras {
                    if key != PASSWORD_REF {
                        copy.config.extras.insert(key.clone(), value.clone());
                    }
                }
            }
        }

        super::key_ops::fill_order(profiles, |p| &mut p.order);
    }

    pub(super) fn stage_proxy_profiles(
        &self,
        state: &ProxiesState,
        now: i64,
        staged: &mut Vec<String>,
    ) -> Result<Vec<ProxyProfile>, DomainError> {
        state
            .profiles
            .iter()
            .enumerate()
            .map(|(index,item)| {
                let mut profile = self.proxy_from_ui(item,state,now,staged)?;
                if state.manual_order {
                    let order = Some((index as i64 + 1) * 1000);
                    if profile.order != order {
                        profile.order = order;
                        profile.updated_at = Some(now);
                    }
                }
                Ok(profile)
            })
            .collect()
    }

    pub(super) fn release_proxy_passwords(&self, previous: &BTreeSet<String>) {
        if self.store.shares_desktop() { return; }
        let active = self.proxy_password_keys();
        let mut removed: BTreeSet<_> = previous.difference(&active).cloned().collect();
        if removed.is_empty() {
            return;
        }
        // A local backup must still resolve the exact password saved with it.
        let Ok(backup_key) = self.local_backup_key() else {
            return;
        };
        let Ok(backups) = self.list_local_backups() else {
            return;
        };
        for backup in backups {
            let Ok(snapshot) = self.store.read_backup(&backup.path, &backup_key) else {
                return;
            };
            for key in snapshot
                .payload
                .proxy_profiles
                .iter()
                .flat_map(profile_keys)
            {
                removed.remove(&key);
            }
            if removed.is_empty() {
                return;
            }
        }
        for key in removed {
            let _ = self.delete_secret(&key);
        }
    }

    pub(super) fn proxy_password_keys(&self) -> BTreeSet<String> {
        self.payload()
            .proxy_profiles
            .iter()
            .flat_map(profile_keys)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openvpn_local_binding_survives_reopen_but_cannot_be_injected_by_sync() {
        let dir = tempfile::tempdir().unwrap();
        let store = FileVaultStore::with_dir(dir.path().into());
        let secrets = Arc::new(MemorySecretStore::default());
        let mut vault = VaultRuntime::open_with_store(store.clone(), secrets.clone()).unwrap();
        let path = dir.path().join("private client.ovpn").display().to_string();
        let mut state = vault.to_ui_subpages();
        state.proxies.profiles.push(ProxyProfileItem {
            id: "office".into(),
            name: "Office".into(),
            kind: ProxyKind::OpenVpn,
            endpoint: path.clone(),
            has_auth: true,
            is_global_default: false,
        });
        state.proxies.profile_usernames.insert("office".into(), "user".into());
        state.proxies.profile_passwords.insert("office".into(), "test-vpn-password".into());
        vault.sync_proxy_page(&state.proxies, None).unwrap();
        let saved = vault.payload().proxy_profiles[0].clone();
        assert_eq!(saved.config.kind, ProxyType::OpenVpn);
        assert!(saved.config.password.is_none());
        let portable = serde_json::to_string(&vault.portable_payload().unwrap()).unwrap();
        assert!(!portable.contains("private client.ovpn"));
        drop(vault);

        let mut vault = VaultRuntime::open_with_store(store, secrets).unwrap();
        let state = vault.to_ui_subpages();
        assert_eq!(state.proxies.profiles[0].endpoint, path);
        assert_eq!(state.proxies.profile_passwords["office"], "test-vpn-password");
        vault.sync_proxy_page(&state.proxies, None).unwrap();
        assert_eq!(vault.payload().proxy_profiles[0], saved);

        let mut imported = saved;
        imported.config.host = path;
        assert!(vault.openvpn_path(&imported).unwrap().is_none());
        imported.config.host = Uuid::new_v4().to_string();
        assert!(vault.openvpn_path(&imported).unwrap().is_none());
    }

    #[test]
    fn proxy_credentials_survive_notes_reopen_and_local_backup() {
        let dir = std::env::temp_dir().join(format!("netcatty-proxy-{}", Uuid::new_v4()));
        let store = FileVaultStore::with_dir(dir.clone());
        let secrets = Arc::new(MemorySecretStore::default());
        let mut vault = VaultRuntime::open_with_store(store.clone(), secrets.clone()).unwrap();
        let imported:ProxyProfile=serde_json::from_value(serde_json::json!({
            "id":"proxy-one","label":"Main","createdAt":111,"updatedAt":222,"order":8,"future":true,
            "config":{"type":"socks5","host":"proxy.local","port":1234,"username":"reader","hint":"retained"}
        })).unwrap();
        vault.snapshot.payload.proxy_profiles.push(imported.clone());
        let mut state = vault.to_ui_subpages();
        state.notes.groups.push("only a note folder".into());
        vault.sync_from_ui_subpages(&state).unwrap();
        assert_eq!(vault.payload().proxy_profiles, [imported.clone()]);
        state.proxies.profiles[0].is_global_default = true;
        state
            .proxies
            .profile_passwords
            .insert(imported.id.clone(), "first-test-value".into());
        vault.sync_from_ui_subpages(&state).unwrap();
        let first = vault.payload().proxy_profiles[0].clone();
        assert_eq!(first.created_at, 111);
        assert_eq!(first.config.extras["hint"], "retained");
        assert_eq!(first.order, Some(8));
        assert_eq!(first.extras["future"], true);
        assert!(first.config.password.is_none());
        let raw = fs::read_to_string(store.vault_file_path()).unwrap();
        assert!(!raw.contains("first-test-value"));
        let backup = vault.create_local_backup("preserve").unwrap();
        drop(vault);
        let mut vault = VaultRuntime::open_with_store(store.clone(), secrets.clone()).unwrap();
        let mut state = vault.to_ui_subpages();
        assert!(state.proxies.profiles[0].is_global_default);
        assert_eq!(
            state.proxies.profile_passwords[&imported.id],
            "first-test-value"
        );
        assert_eq!(state.proxies.profile_usernames[&imported.id], "reader");
        state
            .proxies
            .profile_passwords
            .insert(imported.id.clone(), "second-test-value".into());
        vault.sync_from_ui_subpages(&state).unwrap();
        let second = vault.payload().proxy_profiles[0].clone();
        let second_key = secret_key(&second).unwrap();
        assert_ne!(secret_key(&first), Some(second_key.clone()));
        state.proxies.profile_passwords.clear();
        state.proxies.profile_usernames.clear();
        state
            .proxies
            .profile_identity_ids
            .insert(imported.id.clone(), "identity-a".into());
        vault.sync_from_ui_subpages(&state).unwrap();
        assert!(secrets.get_secret(&second_key).unwrap().is_none());
        assert_eq!(
            vault.to_ui_subpages().proxies.profile_identity_ids[&imported.id],
            "identity-a"
        );
        vault.restore_local_backup(backup.as_deref().unwrap()).unwrap();
        assert_eq!(
            vault
                .proxy_profile_password(&vault.payload().proxy_profiles[0])
                .unwrap()
                .as_deref(),
            Some("first-test-value")
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn proxy_portable_export_and_import_in_an_independent_vault() {
        let source = std::env::temp_dir().join(format!("netcatty-proxy-source-{}", Uuid::new_v4()));
        let dest = std::env::temp_dir().join(format!("netcatty-proxy-dest-{}", Uuid::new_v4()));
        let mut first = VaultRuntime::open_in_dir(source.clone(), true).unwrap();
        let mut payload = first.payload().clone();
        let proxy:ProxyProfile=serde_json::from_value(serde_json::json!({
            "id":"shared-profile","label":"Server Proxy","createdAt":111,
            "config":{"type":"http","host":"proxy.local","port":8080,"username":"test","password":"portable-test-secret"}
        })).unwrap();
        payload.proxy_profiles.push(proxy);
        first.replace_payload(payload).unwrap();
        let portable = first.portable_payload().unwrap();
        assert_eq!(
            portable.proxy_profiles[0].config.password.as_deref(),
            Some("portable-test-secret")
        );
        assert!(!portable.proxy_profiles[0]
            .config
            .extras
            .contains_key(PASSWORD_REF));
        use netcatty_domain::crypto::CryptoService;
        let sync = crate::runtime::sync_runtime::SyncRuntime::new(source.join("checkpoints"));
        let master = "fixture transport only";
        let key = WebCryptoCompatibleCrypto
            .derive_key(master, &[7u8; 32], 600_000)
            .unwrap();
        let backup = source.join("portable.ncvault.json");
        sync.export_encrypted_local_backup(&portable, &key, &backup)
            .unwrap();
        let encrypted = fs::read_to_string(&backup).unwrap();
        assert!(!encrypted.contains("portable-test-secret"));
        let mut second = VaultRuntime::open_in_dir(dest.clone(), true).unwrap();
        assert!(second
            .import_official_backup(&encrypted, Some("wrong"))
            .is_err());
        second
            .import_official_backup(&encrypted, Some(master))
            .unwrap();
        assert_eq!(
            second.proxy_state().profile_passwords["shared-profile"],
            "portable-test-secret"
        );
        for vault in [&first, &second] {
            assert!(!fs::read_to_string(vault.store.vault_file_path())
                .unwrap()
                .contains("portable-test-secret"));
        }
        fs::remove_dir_all(source).unwrap();
        fs::remove_dir_all(dest).unwrap();
    }

    // The proxy slot gets its UUID inside the save. Record writes at the store
    // boundary so even a panic before replace_payload returns can be cleaned up.
    struct DisposableSecrets {
        store: Arc<dyn SecretStore>,
        owned: std::sync::Mutex<std::collections::BTreeMap<String, String>>,
    }

    impl DisposableSecrets {
        fn new(store: Arc<dyn SecretStore>) -> Self {
            Self { store, owned: Default::default() }
        }
    }

    impl SecretStore for DisposableSecrets {
        fn get_secret(&self, key: &str) -> Result<Option<String>, DomainError> {
            self.store.get_secret(key)
        }

        fn set_secret(&self, key: &str, value: &str) -> Result<(), DomainError> {
            let mut owned = self.owned.lock().unwrap();
            if self.store.get_secret(key)?.is_some() {
                return Err(DomainError::SecretStore("occupied test slot".into()));
            }
            self.store.set_secret(key, value)?;
            owned.insert(key.into(), value.into());
            Ok(())
        }

        fn delete_secret(&self, key: &str) -> Result<(), DomainError> {
            let mut owned = self.owned.lock().unwrap();
            if !owned.contains_key(key) || self.store.get_secret(key)?.as_ref() != owned.get(key) {
                return Err(DomainError::SecretStore("unowned test slot".into()));
            }
            self.store.delete_secret(key)?;
            owned.remove(key);
            Ok(())
        }
    }

    impl Drop for DisposableSecrets {
        fn drop(&mut self) {
            let owned = self.owned.get_mut().unwrap_or_else(|e| e.into_inner());
            for (key, value) in owned.iter() {
                if let Ok(Some(current)) = self.store.get_secret(key) {
                    if current == *value {
                        let _ = self.store.delete_secret(key);
                    }
                }
            }
        }
    }

    #[test]
    fn proxy_fixture_unwind_removes_only_its_own_unchanged_slots() {
        let store = Arc::new(MemorySecretStore::default());
        store.set_secret(LOCAL_BACKUP_KEY_SECRET, "existing").unwrap();
        let failure = std::panic::catch_unwind(|| {
            let fixture = DisposableSecrets::new(store.clone());
            assert!(fixture.set_secret(LOCAL_BACKUP_KEY_SECRET, "new").is_err());
            assert!(fixture.delete_secret(LOCAL_BACKUP_KEY_SECRET).is_err());
            fixture.set_secret("first", "mine").unwrap();
            fixture.set_secret("second", "mine").unwrap();
            store.set_secret("second", "replacement").unwrap();
            panic!("simulated save interruption");
        });
        assert_eq!(failure.unwrap_err().downcast_ref::<&str>(), Some(&"simulated save interruption"));
        assert!(store.get_secret("first").unwrap().is_none());
        assert_eq!(store.get_secret("second").unwrap().as_deref(), Some("replacement"));
        assert_eq!(store.get_secret(LOCAL_BACKUP_KEY_SECRET).unwrap().as_deref(), Some("existing"));
    }

    #[test]
    #[ignore = "requires an isolated OS keychain with a disposable service"]
    fn proxy_real_system_keychain_survives_reopen_and_deletes_disposable_entry() {
        let dir = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4().to_string();
        let label = "Disposable Netcatty test profile";
        let password = Uuid::new_v4().to_string();
        let store = FileVaultStore::with_dir(dir.path().into());
        let raw = Arc::new(KeyringSecretStore::with_service(format!(
            "netcatty-gpui-isolated-verification-{id}"
        )));
        assert!(raw.get_secret(LOCAL_BACKUP_KEY_SECRET).unwrap().is_none());
        let keychain = Arc::new(DisposableSecrets::new(raw.clone()));
        let mut vault = VaultRuntime::open_with_store(store.clone(), keychain.clone()).unwrap();
        let mut payload = vault.payload().clone();
        payload.proxy_profiles.push(serde_json::from_value(serde_json::json!({"id":id,"label":label,"createdAt":1,"config":{"type":"http","host":"example.invalid","port":80,"password":password}})).unwrap());
        vault.replace_payload(payload).unwrap();
        let key = secret_key(&vault.payload().proxy_profiles[0]).unwrap();
        drop(vault);
        let mut vault = VaultRuntime::open_with_store(store, keychain.clone()).unwrap();
        let recovered = vault
            .proxy_profile_password(&vault.payload().proxy_profiles[0])
            .unwrap();
        let mut payload = vault.payload().clone();
        payload.proxy_profiles.clear();
        vault.replace_payload(payload).unwrap();
        assert!(keychain.get_secret(&key).unwrap().is_none());
        assert!(
            recovered.as_deref() == Some(password.as_str()),
            "could not recover disposable credential"
        );
        drop(vault);
        drop(keychain);
        assert!(raw.get_secret(LOCAL_BACKUP_KEY_SECRET).unwrap().is_none());
        dir.close().unwrap();
    }

    #[test]
    fn proxy_failed_save_keeps_previous_credentials_and_rolls_back_new_secret() {
        let dir = std::env::temp_dir().join(format!("netcatty-proxy-fail-{}", Uuid::new_v4()));
        let store = FileVaultStore::with_dir(dir.clone());
        let mut vault =
            VaultRuntime::open_with_store(store.clone(), Arc::new(MemorySecretStore::default()))
                .unwrap();
        let mut state = vault.to_ui_subpages();
        state.proxies.profiles.push(ProxyProfileItem {
            id: "abc".into(),
            name: "X".into(),
            kind: ProxyKind::Http,
            endpoint: "test:80".into(),
            has_auth: true,
            is_global_default: false,
        });
        state
            .proxies
            .profile_passwords
            .insert("abc".into(), "old-test-value".into());
        vault.sync_from_ui_subpages(&state).unwrap();
        let original = vault.payload().proxy_profiles[0].clone();
        fs::remove_file(store.vault_file_path()).unwrap();
        fs::create_dir(store.vault_file_path()).unwrap();
        state
            .proxies
            .profile_passwords
            .insert("abc".into(), "new-test-value".into());
        assert!(vault.sync_from_ui_subpages(&state).is_err());
        assert_eq!(vault.payload().proxy_profiles[0], original);
        assert_eq!(
            vault.proxy_profile_password(&original).unwrap().as_deref(),
            Some("old-test-value")
        );
        fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod window_tests {
    use super::*;

    #[test]
    fn proxy_delete_cleans_new_peer_references_but_rejects_stale_confirmation() {
        let temp = tempfile::tempdir().unwrap();
        let mut main = VaultRuntime::open_in_dir(temp.path().into(), true).unwrap();
        let mut payload = main.payload().clone();
        payload.proxy_profiles = serde_json::from_value(serde_json::json!([
            {"id":"p","label":"Proxy","createdAt":1,"order":1000,
             "config":{"type":"http","host":"proxy.invalid","port":3128}}
        ])).unwrap();
        main.replace_payload(payload).unwrap();
        let mut peer = main.reopen().unwrap();
        let mut draft = peer.proxy_state();
        draft.profiles[0].name = "Changed".into();
        peer.sync_proxy_page(&draft, None).unwrap();
        let empty = ProxiesState::default();
        assert!(main.sync_proxy_page(&empty, None).is_err());
        assert_eq!(main.payload().proxy_profiles[0].label, "Proxy");
        let mut main = main.reopen().unwrap();
        assert_eq!(main.payload().proxy_profiles[0].label, "Changed");
        let mut payload = peer.payload().clone();
        payload.hosts.push(Host {
            id: "new".into(), hostname: "example.invalid".into(),
            proxy_profile_id: Some("p".into()), ..Default::default()
        });
        payload.group_configs.push(serde_json::from_value(serde_json::json!({
            "path":"Lab","proxyProfileId":"p"
        })).unwrap());
        peer.replace_payload(payload).unwrap();
        main.sync_proxy_page(&empty, None).unwrap();
        let after = main.reopen().unwrap();
        assert!(after.payload().proxy_profiles.is_empty());
        assert_eq!(after.payload().hosts[0].id, "new");
        assert!(after.payload().hosts[0].proxy_profile_id.is_none());
        assert!(after.payload().group_configs[0].proxy_profile_id.is_none());
    }
}
