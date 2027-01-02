use super::*;

impl VaultRuntime {
    pub(crate) fn requires_manual_recovery(&self, id: Option<&str>) -> bool {
        id.is_some_and(|id| self.snapshot.manual_recovery_ids.iter().any(|h| h == id)
            || self.find_domain_host(id).is_some_and(|h| h.desktop_execution_error().is_some())
            || self.snapshot.recovery_hosts.iter().any(|h| h.id == id))
    }

    /// Project the domain vault hosts + groups into UI `Vec<HostGroup>`.
    pub fn to_ui_host_groups(&self) -> Vec<HostGroup> {
        let mut grouped: BTreeMap<String, Vec<HostEntry>> = BTreeMap::new();
        for g in &self.snapshot.payload.custom_groups {
            let trimmed = g.trim();
            if !trimmed.is_empty() {
                grouped.entry(trimmed.to_string()).or_default();
            }
        }
        for gc in &self.snapshot.payload.group_configs {
            let trimmed = gc.path.trim();
            if !trimmed.is_empty() {
                grouped.entry(trimmed.to_string()).or_default();
            }
        }
        for (vault_index, host) in self.snapshot.payload.hosts.iter().enumerate() {
            let group_path = host
                .group
                .as_deref()
                .map(str::trim)
                .filter(|g| !g.is_empty())
                .unwrap_or("")
                .to_string();
            let mut row = domain_host_to_ui(host);
            row.vault_index = vault_index;
            grouped.entry(group_path).or_default().push(row);
        }

        let mut groups: Vec<_> = grouped
            .into_iter()
            .map(|(path, hosts)| {
                let name = path.rsplit('/').next().unwrap_or(&path).to_string();
                HostGroup {
                    path,
                    name,
                    hosts,
                }
            })
            .collect();
        let mut index = BTreeMap::new();
        let payload = &self.snapshot.payload;
        for path in payload.custom_groups.iter().map(String::as_str)
            .chain(payload.hosts.iter().filter_map(|h| h.group.as_deref()))
            .chain(payload.group_configs.iter().map(|g| g.path.as_str())) {
            let next = index.len();
            index.entry(path).or_insert(next);
        }
        let order = payload.group_configs.iter().filter_map(|g| g.order.map(|o| (g.path.as_str(), o))).collect::<BTreeMap<_,_>>();
        groups.sort_by_key(|g| {
            let manual = order.get(g.path.as_str());
            (manual.is_none(), manual.copied(), index.get(g.path.as_str()).copied())
        });
        groups
    }

    /// Synchronize UI `HostGroup` mutations back into the domain `SyncPayload` (preserving
    /// all domain-only fields & `extras` for existing hosts) and persist atomically.
    pub fn sync_from_ui_host_groups(&mut self, groups: &[HostGroup]) -> Result<(), DomainError> {
        let existing_by_id: BTreeMap<String, Host> = self
            .snapshot
            .payload
            .hosts
            .iter()
            .cloned()
            .map(|h| (h.id.clone(), h))
            .collect();

        let mut next_hosts = Vec::new();
        let mut custom_groups = BTreeSet::new();

        for group in groups {
            let is_ungrouped = group.path.trim().is_empty();
            if !is_ungrouped && !group.path.trim().is_empty() {
                custom_groups.insert(group.path.clone());
            }
            for entry in &group.hosts {
                let base = existing_by_id.get(&entry.id).cloned();
                let group_opt = if is_ungrouped {
                    None
                } else {
                    Some(group.path.clone())
                };
                let prior=base.as_ref().map(domain_host_to_ui);
                let mut merged = merge_ui_host_into_domain(entry, group_opt, base.clone());
                if let (Some(prior),Some(raw))=(prior,base){
                    if prior.port==entry.port{merged.port=raw.port;}
                    if prior.distro==entry.distro{merged.distro=raw.distro;}
                    if prior.protocol==entry.protocol{merged.protocol=raw.protocol;}
                    if prior.protocol==entry.protocol && prior.port==entry.port && prior.domain==entry.domain{
                        merged.rdp_config=raw.rdp_config;merged.vnc_config=raw.vnc_config;
                    }
                }
                next_hosts.push(sanitize_host(merged));
            }
        }

        let custom_groups: Vec<_> = custom_groups.into_iter().collect();
        if self.snapshot.payload.hosts == next_hosts && self.snapshot.payload.custom_groups == custom_groups {
            return self.finish_host_secret_deletions();
        }
        let kept: BTreeSet<_> = next_hosts.iter().map(|h|h.id.as_str()).collect();
        let removed = existing_by_id.keys().filter(|id|!kept.contains(id.as_str())).cloned().collect::<Vec<_>>();
        let previous = self.snapshot.clone();
        self.snapshot.payload.hosts = next_hosts;
        self.snapshot.payload.custom_groups = custom_groups;
        self.save_host_removals(previous,removed)
    }

    // Lock order is credential file, then vault file. Keep both fixed keyring slots and
    // the snapshot describing them consistent across windows and app processes.
    pub(super) fn host_credential_lock(&self) -> Result<std::fs::File, DomainError> {
        let lock=std::fs::File::options().create(true).truncate(false).read(true).write(true)
            .open(self.root_dir().join("host-credentials.lock"))
            .map_err(|e|DomainError::Storage(format!("Open host credential lock: {e}")))?;
        lock.lock().map_err(|e|DomainError::Storage(format!("Lock host credentials: {e}")))?;
        Ok(lock)
    }

    pub(super) fn set_optional_host_secret(&self,key:&str,value:Option<&str>)->Result<(),DomainError>{
        match value{Some(v)=>self.store_secret(key,v),None=>self.delete_secret(key)}
    }

    pub(super) fn stage_host_payload_secrets(
        &self,
        payload: &mut SyncPayload,
        rollback: &mut Vec<(String, Option<String>)>,
        replace_identities: bool,
    ) -> Result<(), DomainError> {
        let mut pending = Vec::new();
        let latest=self.store.load_snapshot()?;
        for host in &mut payload.hosts {
            let serial = host.protocol.as_ref().and_then(DomainProto::built_in) == Some(BuiltInHostProtocol::Serial);
            let omit_password = !serial && host.save_password == Some(false);
            let previous = latest.payload.hosts.iter().find(|h| h.id==host.id);
            let has_marker = |extras: &BTreeMap<String, serde_json::Value>, key: &str| {
                extras.get(key).and_then(serde_json::Value::as_bool) == Some(true)
            };
            let same_host = previous.is_some_and(|old| {
                old.hostname == host.hostname && old.port == host.port && old.username == host.username
                    && old.protocol == host.protocol && old.identity_id == host.identity_id
                    && has_marker(&old.extras, "gpuiHostPassword")
            });
            if host.password.is_some() || omit_password
                || !same_host || !has_marker(&host.extras, "gpuiHostPassword")
            {
                let value = host.password.take().filter(|p| !omit_password && (serial || !p.is_empty()));
                if value.is_some() { host.extras.insert("gpuiHostPassword".into(), true.into()); }
                else { host.extras.remove("gpuiHostPassword"); }
                pending.push((format!("host:password:{}", host.id), value));
            }
            let same_telnet = previous.is_some_and(|old|old.hostname==host.hostname && old.telnet_port==host.telnet_port && old.telnet_username==host.telnet_username && old.telnet_identity_id==host.telnet_identity_id && old.username==host.username && has_marker(&old.extras,"gpuiTelnetPassword"));
            if host.telnet_password.is_some() || !same_telnet || !has_marker(&host.extras,"gpuiTelnetPassword"){
                let value=host.telnet_password.as_ref().filter(|p|!p.is_empty()).cloned();
                if value.is_some(){host.telnet_password=None;host.extras.insert("gpuiTelnetPassword".into(),true.into());}else{host.extras.remove("gpuiTelnetPassword");}
                pending.push((format!("host:telnet-password:{}",host.id),value));
            }
            let proxy_key = format!("host:proxy-password:{}", host.id);
            if let Some(proxy) = &mut host.proxy_config {
                let same_proxy = previous.and_then(|old| old.proxy_config.as_ref()).is_some_and(|old| {
                    old.kind == proxy.kind && old.host == proxy.host && old.port == proxy.port
                        && old.command == proxy.command && old.identity_id == proxy.identity_id && old.username == proxy.username
                        && has_marker(&old.extras, "gpuiHostProxyPassword")
                });
                if proxy.password.is_some() || !same_proxy || !has_marker(&proxy.extras, "gpuiHostProxyPassword") {
                    let value = proxy.password.take().filter(|p| !p.is_empty());
                    if value.is_some() { proxy.extras.insert("gpuiHostProxyPassword".into(), true.into()); }
                    else { proxy.extras.remove("gpuiHostProxyPassword"); }
                    pending.push((proxy_key, value));
                }
            } else {
                pending.push((proxy_key, None));
            }
            // Desktop records encrypt totp.uri inline, including on cloud import.
            if self.store.shares_desktop() {
                continue;
            }
            let totp_key = secret_seal::host_totp_uri_slot(&host.id);
            if let Some(totp) = &mut host.totp {
                if !netcatty_domain::credentials::is_encrypted_credential_placeholder(Some(&totp.uri)) {
                    let has_totp_marker = has_marker(&host.extras, secret_seal::HOST_TOTP_URI_MARKER);
                    if !totp.uri.is_empty() {
                        let value = std::mem::take(&mut totp.uri);
                        host.extras.insert(secret_seal::HOST_TOTP_URI_MARKER.into(), true.into());
                        pending.push((totp_key, Some(value)));
                    } else if !has_totp_marker {
                        pending.push((totp_key, None));
                    }
                }
            } else {
                host.extras.remove(secret_seal::HOST_TOTP_URI_MARKER);
                pending.push((totp_key, None));
            }
        }
        // Host additions omit identities. Only a full replacement can delete absent ones.
        if replace_identities {
            self.prepare_imported_identity_passwords(&latest.payload, payload, &mut pending)?;
        }
        for group in &mut payload.group_configs {
            let previous=latest.payload.group_configs.iter().find(|g|g.path==group.path);
            self.protect_group_passwords(group,previous)?;
        }
        for (key,value) in pending{
            let previous=self.load_secret(&key)?;
            if previous!=value{self.set_optional_host_secret(&key,value.as_deref())?;rollback.push((key,previous));}
        }
        Ok(())
    }

    pub fn host_totp_uri(&self, host: &Host) -> Result<Option<String>, DomainError> {
        let Some(totp) = host.totp.as_ref() else {
            return Ok(None);
        };
        if !totp.uri.is_empty() {
            return Ok(Some(totp.uri.clone()));
        }
        if host
            .extras
            .get(secret_seal::HOST_TOTP_URI_MARKER)
            .and_then(|v| v.as_bool())
            == Some(true)
        {
            return self.load_secret(&secret_seal::host_totp_uri_slot(&host.id));
        }
        Ok(None)
    }

    pub fn host_telnet_password(&self,host:&Host)->Result<Option<String>,DomainError>{
        if let Some(value)=host.telnet_password.as_ref(){return Ok(Some(value.clone()));}
        if host.extras.get("gpuiTelnetPassword").and_then(|v|v.as_bool())==Some(true){
            return self.load_secret(&format!("host:telnet-password:{}",host.id))?.map(Some)
                .ok_or_else(||DomainError::SecretStore("Saved Telnet password is unavailable".into()));
        }
        Ok(None)
    }

    pub(crate) fn host_serial_password(&self, host: &Host) -> Result<Option<String>, DomainError> {
        if let Some(value) = &host.password {
            return Ok(Some(value.clone()));
        }
        if host.extras.get("gpuiHostPassword").and_then(serde_json::Value::as_bool) == Some(true) {
            return self.load_secret(&format!("host:password:{}", host.id))?.map(Some)
                .ok_or_else(|| DomainError::SecretStore("Saved serial password is unavailable".into()));
        }
        Ok(None)
    }

    pub fn host_proxy_password(&self,id:&str,proxy:&netcatty_domain::models::ProxyConfig)->Result<Option<String>,DomainError>{
        if proxy.extras.get("gpuiHostProxyPassword").and_then(|v|v.as_bool())==Some(true){
            self.load_secret(&format!("host:proxy-password:{id}"))?.map(Some).ok_or_else(||DomainError::SecretStore("Saved host proxy password is unavailable".into()))
        }else{Ok(proxy.password.clone())}
    }

    pub fn save_host_form_with_password(&mut self,host:Host,password:Option<String>)->Result<(),DomainError>{
        self.save_edited_host(host, Some(password))
    }

    pub fn save_edited_host(&mut self,host:Host,password_edit:Option<Option<String>>)->Result<(),DomainError>{
        self.save_host_and_identities(host,password_edit,Vec::new())
    }

    pub fn save_host_and_identities(&mut self,host:Host,password_edit:Option<Option<String>>,identities:Vec<netcatty_domain::models::Identity>)->Result<(),DomainError>{
        self.save_host_with_scripts(host,password_edit,identities,None,None)
    }
    pub fn save_host_with_scripts(&mut self,mut host:Host,password_edit:Option<Option<String>>,mut identities:Vec<netcatty_domain::models::Identity>,queue:Option<&netcatty_domain::host_connect_scripts::QueueBaseline>,reference:Option<&str>)->Result<(),DomainError>{
        let _lock=self.host_credential_lock()?;
        netcatty_domain::importers::managed_sources::bind_managed_group(&mut host, &self.snapshot.payload);
        let serial = host.protocol.as_ref().and_then(DomainProto::built_in) == Some(BuiltInHostProtocol::Serial);
        let uses_identity = !serial && host.identity_id.as_deref().is_some_and(|id| !id.is_empty());
        let uses_telnet_identity = host.telnet_identity_id.as_deref().is_some_and(|id| !id.is_empty());
        // Selecting an identity discards the manual credential; it does not
        // redirect an untouched password to the identity's username.
        let password_edit = if uses_identity { Some(None) } else { password_edit };
        if uses_telnet_identity {
            host.telnet_password = None;
            host.extras.remove("gpuiTelnetPassword");
        }
        // Shared slots are ciphertext in the original row. An unchanged slot
        // must never enter the read/rollback transaction, even when locked.
        let previous = self.find_domain_host(&host.id).filter(|_| self.store.shares_desktop());
        // A separate Telnet login does not follow the SSH identity's username.
        // Without an explicit Telnet user, changing the fallback is a redirect.
        let same_telnet_user = previous.is_some_and(|old| {
            old.telnet_username == host.telnet_username && (old.username == host.username
                || (uses_identity && old.identity_id != host.identity_id
                    && host.telnet_username.as_deref().is_some_and(|user| !user.trim().is_empty())))
        });
        if let Some(old) = previous {
            if old.protocol.is_none() && host.protocol.as_ref().is_some_and(|p| p.as_str() == "ssh") {
                host.protocol = None;
            }
            let changed_route = old.hostname != host.hostname || old.group != host.group || old.host_chain != host.host_chain
                || old.proxy_profile_id != host.proxy_profile_id || old.direct_proxy != host.direct_proxy
                || old.proxy_config != host.proxy_config;
            let redirect = changed_route || old.username != host.username || old.protocol != host.protocol
                || (old.port != host.port && !old.extras.contains_key("gpuiInvalidPort"));
            if (redirect && old.extras.contains_key("gpuiHostPassword") && password_edit.is_none())
                || ((changed_route || old.telnet_port != host.telnet_port || !same_telnet_user)
                    && host.extras.contains_key("gpuiTelnetPassword") && host.telnet_password.is_none())
                || (old.proxy_config != host.proxy_config && host.proxy_config.as_ref().is_some_and(|p|
                    p.extras.contains_key("gpuiHostProxyPassword") && p.password.is_none())) {
                return Err(DomainError::Validation("Clear or re-enter the saved password before changing its destination.".into()));
            }
        }
        let keep_password = password_edit.is_none() && previous.is_some_and(|old| {
            old.hostname == host.hostname && old.port == host.port && old.username == host.username
                && old.protocol == host.protocol && old.identity_id == host.identity_id
                && old.save_password == host.save_password && old.password == host.password
        });
        let keep_proxy = previous.is_some_and(|old| old.proxy_config == host.proxy_config);
        let keep_telnet = previous.is_some_and(|old| {
            old.hostname == host.hostname && same_telnet_user && old.telnet_port == host.telnet_port
                && old.telnet_identity_id == host.telnet_identity_id && old.telnet_password == host.telnet_password
                && old.extras.get("gpuiTelnetPassword") == host.extras.get("gpuiTelnetPassword")
        });
        let mut entries = Vec::new();
        if keep_password {
            if let Some(marker) = previous.and_then(|old| old.extras.get("gpuiHostPassword")) {
                host.extras.insert("gpuiHostPassword".into(), marker.clone());
            } else {
                host.extras.remove("gpuiHostPassword");
            }
        } else {
        let password=match password_edit {
            Some(value)=>value,
            None if !serial && host.save_password==Some(false)=>None,
            None=>self.load_secret(&format!("host:password:{}",host.id))?.or_else(||host.password.clone()),
        };
        host.password=None;
        if password.is_some(){host.extras.insert("gpuiHostPassword".into(),true.into());}else{host.extras.remove("gpuiHostPassword");}
        if !(self.store.shares_desktop() && uses_identity) {
            entries.push((format!("host:password:{}",host.id),password));
        }
        }
        if !keep_proxy {
        let proxy_password=match host.proxy_config.as_ref(){
            Some(proxy)=>self.host_proxy_password(&host.id,proxy)?,
            None=>None,
        };
        if let Some(proxy)=host.proxy_config.as_mut(){
            proxy.password=None;
            if proxy_password.is_some(){proxy.extras.insert("gpuiHostProxyPassword".into(),true.into());}else{proxy.extras.remove("gpuiHostProxyPassword");}
        }
        entries.push((format!("host:proxy-password:{}",host.id),proxy_password));
        }
        if !keep_telnet {
        let telnet_password=self.host_telnet_password(&host)?.filter(|s|!s.is_empty());
        if telnet_password.is_some(){host.telnet_password=None;host.extras.insert("gpuiTelnetPassword".into(),true.into());}
        else{host.extras.remove("gpuiTelnetPassword");}
        if !(self.store.shares_desktop() && uses_telnet_identity) {
            entries.push((format!("host:telnet-password:{}",host.id),telnet_password));
        }
        }
        let totp_uri = match host.totp.as_mut() {
            Some(totp) if !netcatty_domain::credentials::is_encrypted_credential_placeholder(Some(&totp.uri)) => {
                if !totp.uri.is_empty() {
                    if !self.store.shares_desktop() {
                        host.extras.insert(secret_seal::HOST_TOTP_URI_MARKER.into(), true.into());
                    }
                    Some(totp.uri.clone())
                } else if host.extras.get(secret_seal::HOST_TOTP_URI_MARKER).and_then(|v| v.as_bool()) == Some(true) {
                    let loaded = self.load_secret(&secret_seal::host_totp_uri_slot(&host.id))?;
                    if let Some(ref uri) = loaded {
                        totp.uri = uri.clone();
                    }
                    loaded
                } else {
                    None
                }
            }
            Some(_) => None,
            None => {
                host.extras.remove(secret_seal::HOST_TOTP_URI_MARKER);
                None
            }
        };
        let preserve_unreadable_totp = host.totp.as_ref().is_some_and(|t| {
            netcatty_domain::credentials::is_encrypted_credential_placeholder(Some(&t.uri))
                || (t.uri.is_empty() && host.extras.get(secret_seal::HOST_TOTP_URI_MARKER).and_then(|v| v.as_bool()) == Some(true))
        });
        if !preserve_unreadable_totp && !self.store.shares_desktop() {
            entries.push((secret_seal::host_totp_uri_slot(&host.id), totp_uri));
        }
        for identity in &mut identities {
            self.stage_new_identity(identity,&mut entries)?;
        }
        let mut changes=Vec::new();
        for (key,next) in entries {
            let old=self.load_secret(&key)?;
            if old!=next{changes.push((key,old,next));}
        }
        let host_id = host.id.clone();
        let write=|vault:&Self,key:&str,value:Option<&str>|match value{Some(s)=>vault.store_secret(key,s),None=>vault.delete_secret(key)};
        let mut applied=0;
        let result=(||{
            for (key,_,next) in &changes{write(self,key,next.as_deref())?;applied+=1;}
            self.upsert_host_with_scripts(host,identities,queue,reference)
        })();
        if let Err(error)=result{
            for (key,prev,_) in changes[..applied].iter().rev(){
                write(self,key,prev.as_deref()).map_err(|rollback|DomainError::Storage(format!("{error}; restoring a previous credential failed: {rollback}")))?;
            }
            return Err(error);
        }
        // Shared passwords live in the original row. Removing their markers
        // above clears them atomically with the host, without opening them for
        // rollback. Drop the cached slots only after that save succeeds.
        if self.store.shares_desktop() {
            if uses_identity { self.delete_secret(&format!("host:password:{host_id}"))?; }
            if uses_telnet_identity { self.delete_secret(&format!("host:telnet-password:{host_id}"))?; }
        }
        Ok(())
    }

    /// Keep the login choice in the same record that owns the saved host's credentials.
    pub fn attach_exported_key(
        &mut self,
        host_id: &str,
        key_id: &str,
        public_key: &str,
        original_identity: Option<&str>,
    ) -> Result<(), DomainError> {
        let validate = |snapshot: &VaultSnapshot| {
            let p = &snapshot.payload;
            let key_matches = p.keys.iter().any(|key|
                key.id == key_id && key.public_key.as_deref().map(str::trim) == Some(public_key));
            if !key_matches {
                return Err(DomainError::Validation("The exported key has changed or was removed.".into()));
            }
            let host = p.hosts.iter().find(|h| h.id == host_id)
                .ok_or_else(|| DomainError::Validation("The selected host was removed.".into()))?;
            if host.identity_id.as_deref().filter(|v| !v.is_empty()) != original_identity {
                return Err(DomainError::Validation("The host's login identity changed during export.".into()));
            }
            if original_identity.is_some_and(|id| !p.identities.iter().any(|i| i.id == id)) {
                return Err(DomainError::Validation("The login identity was removed.".into()));
            }
            Ok(())
        };
        validate(&self.snapshot)?;
        let mut next = self.snapshot.clone();
        let p = &mut next.payload;
        if let Some(id) = original_identity {
            let identity = p.identities.iter_mut().find(|i| i.id == id).expect("validated login identity");
            identity.key_id = Some(key_id.to_owned());
            identity.auth_method = IdentityAuthMethod::Key;
        } else {
            let host = p.hosts.iter_mut().find(|h| h.id == host_id).expect("validated host");
            host.auth_method = Some(netcatty_domain::models::HostAuthMethod::Key);
            host.auth_policy_version = Some(1);
            host.identity_file_id = Some(key_id.to_owned());
        }
        p.synced_at = Utc::now().timestamp_millis();
        next.payload.record_populated_collections();
        self.persist_window_checked(&next, false, validate)?;
        self.snapshot = next;
        Ok(())
    }

    /// Upsert a single domain `Host` and persist atomically.
    pub fn upsert_host(&mut self, host: Host) -> Result<(), DomainError> {
        self.upsert_host_with_identities(host,Vec::new())
    }
    pub(super) fn upsert_host_with_identities(&mut self,host:Host,identities:Vec<netcatty_domain::models::Identity>)->Result<(),DomainError>{
        self.upsert_host_with_scripts(host,identities,None,None)
    }
    fn upsert_host_with_scripts(&mut self,mut host:Host,identities:Vec<netcatty_domain::models::Identity>,queue:Option<&netcatty_domain::host_connect_scripts::QueueBaseline>,reference:Option<&str>)->Result<(),DomainError>{
        let mut next=self.snapshot.clone();
        if let Some(old) = self.find_domain_host(&host.id).filter(|h| h.desktop_execution_error().is_some()) {
            if old.hostname != host.hostname || old.username != host.username {
                return Err(DomainError::Validation("Correct the saved route before changing its credential destination.".into()));
            }
            if let Some(original) = old.extras.get("gpuiInvalidPort") {
                if host.port.is_some_and(|p| p != 0) {
                    host.extras.remove("gpuiInvalidPort");
                } else {
                    host.port = Some(0);
                    host.extras.insert("gpuiInvalidPort".into(), original.clone());
                }
            }
            if old.extras.contains_key("gpuiUnverifiedHost") {
                if old.proxy_profile_id != host.proxy_profile_id || old.host_chain != host.host_chain
                    || old.proxy_config != host.proxy_config || old.group != host.group {
                    return Err(DomainError::Validation("Correct the saved route before changing its credential destination.".into()));
                }
                // The form supplies connection defaults even for a label edit.
                // Never apply those defaults to an unreadable original.
                let mut edited = old.clone();
                edited.label = host.label;
                edited.tags = host.tags;
                edited.notes = host.notes;
                edited.port = host.port;
                host = edited;
                if old.port != host.port {
                    host = self.store.repaired_host(&host, &next.payload)?.ok_or_else(||
                        DomainError::Validation("The saved connection could not be verified.".into()))?;
                }
            }
        }
        if let Some(queue) = queue {
            let payload = &mut next.payload;
            queue.sync(&mut host, &mut payload.snippets, &mut payload.hosts);
        }
        next.payload.identities.extend(identities);
        let key_baseline = if let Some(path) = reference {
            let keys = self.store.load_snapshot()?.payload.keys;
            next.payload.keys.clone_from(&keys);
            Self::bind_host_reference(&mut host, &mut next.payload.keys, path)?;
            Some(keys)
        } else {
            None
        };
        let cleaned = sanitize_host(host);
        if let Some(ref g) = cleaned.group {
            if !g.is_empty() && !next.payload.custom_groups.contains(g) {
                next.payload.custom_groups.push(g.clone());
            }
        }
        if let Some(slot) = next
            .payload
            .hosts
            .iter_mut()
            .find(|h| h.id == cleaned.id)
        {
            *slot = cleaned;
        } else {
            next.payload.hosts.push(cleaned);
        }
        next.payload.refresh_desktop_routes();
        next.payload.synced_at = Utc::now().timestamp_millis();
        next.payload.record_populated_collections();
        self.persist_window_checked(&next, false, |latest| {
            if key_baseline.as_ref().is_some_and(|keys| keys != &latest.payload.keys) {
                return Err(DomainError::Storage("The keychain changed. Retry saving this host.".into()));
            }
            Ok(())
        })?;
        self.snapshot=next;
        Ok(())
    }

    pub fn delete_host(&mut self, host_id: &str) -> Result<bool, DomainError> {
        if !self.snapshot.payload.hosts.iter().any(|h|h.id==host_id) {
            self.finish_host_secret_deletions()?;
            return Ok(false);
        }
        let previous=self.snapshot.clone();
        self.snapshot.payload.hosts.retain(|h|h.id!=host_id);
        self.save_host_removals(previous,vec![host_id.to_owned()])?;
        Ok(true)
    }

    pub(super) fn save_host_removals(&mut self, previous:SharedSnapshot, removed:Vec<String>) -> Result<(),DomainError> {
        let removed=removed.into_iter().collect::<BTreeSet<_>>();
        netcatty_domain::host_tree::prune_jump_references(&mut self.snapshot.payload,&removed);
        self.snapshot.pending_host_password_deletions.extend(removed);
        self.snapshot.payload.synced_at = Utc::now().timestamp_millis();
        if let Err(error)=self.save() {
            self.snapshot=previous;
            return Err(error);
        }
        self.finish_host_secret_deletions()
    }

    pub(super) fn finish_host_secret_deletions(&mut self) -> Result<(),DomainError> {
        if self.snapshot.pending_host_password_deletions.is_empty() { return Ok(()); }
        let _lock=self.host_credential_lock()?;
        let latest=self.store.load_snapshot()?;
        for id in &self.snapshot.pending_host_password_deletions {
            if !latest.payload.hosts.iter().any(|h| &h.id==id) {
                self.delete_secret(&format!("host:password:{id}"))?;
                self.delete_secret(&format!("host:proxy-password:{id}"))?;
                self.delete_secret(&format!("host:telnet-password:{id}"))?;
                self.delete_secret(&secret_seal::host_totp_uri_slot(id))?;
            }
        }
        let done=std::mem::take(&mut self.snapshot.pending_host_password_deletions);
        if let Err(error)=self.save() {
            self.snapshot.pending_host_password_deletions=done;
            return Err(error);
        }
        Ok(())
    }

    pub fn find_domain_host(&self, host_id: &str) -> Option<&Host> {
        self.snapshot.payload.hosts.iter().find(|h| h.id == host_id)
    }

    /// Project all 7 non-Hosts vault subpages from the persisted snapshot into UI state.
    pub fn to_ui_subpages(&self) -> VaultSubpagesState {
        let p = &self.snapshot.payload;
        let host_label_by_id: BTreeMap<&str, &str> = p
            .hosts
            .iter()
            .map(|h| (h.id.as_str(), h.label.as_str()))
            .collect();

        let mut subpages = VaultSubpagesState::default();

        // 1. Keychain (Keys, Certificates, Identities)
        if !p.keys.is_empty() || !p.identities.is_empty() {
            let mut ui_keys = Vec::new();
            for k in &p.keys {
                let used_by_hosts = p
                    .hosts
                    .iter()
                    .filter(|h| h.identity_file_id.as_deref() == Some(k.id.as_str()))
                    .count();
                let pub_key = k.public_key.clone().unwrap_or_default();
                let needs_hydration =
                    netcatty_domain::credentials::needs_vault_stored_key_hydration(
                        Some(k.source),
                        Some(k.private_key.as_str()),
                    );
                let fp = k
                    .extras
                    .get("fingerprint")
                    .and_then(|v| v.as_str())
                    .map(ToString::to_string)
                    .or_else(|| compute_pubkey_fingerprint(&pub_key))
                    .unwrap_or_else(|| {
                        if needs_hydration {
                            "SHA256:locked".into()
                        } else {
                            "SHA256:unknown".into()
                        }
                    });
                let is_fido2 = matches!(k.key_type, KeyType::Ed25519Sk | KeyType::EcdsaSk);
                ui_keys.push(SshKeyEntry {
                    category: k.category,
                    id: k.id.clone(),
                    label: k.label.clone(),
                    key_type: k.key_type.as_str().into(),
                    fingerprint: fp,
                    public_key: pub_key,
                    has_passphrase: k.save_passphrase == Some(true) || k.passphrase.as_deref().is_some_and(|s| !s.is_empty()),
                    is_fido2,
                    resident: is_fido2,
                    used_by_hosts,
                });
            }
            let ui_idents = p
                .identities
                .iter()
                .map(|ident| IdentityEntry {
                    id: ident.id.clone(),
                    label: ident.label.clone(),
                    username: ident.username.clone(),
                    auth_kind: match ident.auth_method {
                        IdentityAuthMethod::Password => "Password".into(),
                        IdentityAuthMethod::Key => "SSH Key".into(),
                        IdentityAuthMethod::Certificate => "Certificate".into(),
                    },
                    linked_key: ident.key_id.as_ref().and_then(|kid| {
                        p.keys
                            .iter()
                            .find(|k| &k.id == kid)
                            .map(|k| k.label.clone())
                    }),
                    used_by_hosts: p
                        .hosts
                        .iter()
                        .filter(|h| [h.identity_id.as_ref(),h.telnet_identity_id.as_ref(),h.rdp_config.as_ref().and_then(|r|r.identity_id.as_ref()),h.vnc_config.as_ref().and_then(|v|v.identity_id.as_ref())].into_iter().flatten().any(|v|v==&ident.id))
                        .count(),
                })
                .collect();
            let (key_ranks, identity_ranks) = self.keychain_ranks();
            subpages.keychain = KeychainState {
                key_ranks,
                identity_ranks,
                key_sizes: p.keys.iter().filter_map(|k| Some((k.id.clone(), k.key_size?))).collect(),
                keys: ui_keys,
                key_certificates: p.keys.iter()
                    .filter(|k| k.certificate.as_deref().is_some_and(|cert| !cert.is_empty()))
                    .map(|k| (k.id.clone(), k.certificate.clone().unwrap_or_default()))
                    .collect(),
                key_save_passphrase: p.keys.iter().map(|key| {
                    let remembered = key.save_passphrase.unwrap_or_else(|| {
                        key.passphrase.as_deref().is_some_and(|value| !value.is_empty())
                    });
                    (key.id.clone(), remembered)
                }).collect(),
                key_file_paths: p.keys.iter().filter(|k| k.source == KeySource::Reference)
                    .map(|k| (k.id.clone(), k.file_path.clone().unwrap_or_default())).collect(),
                identities: ui_idents,
                identity_domains: p.identities.iter().filter_map(|i|Some((i.id.clone(),i.domain.clone()?))).collect(),
                identity_passwords:p.identities.iter().filter_map(|i|Some((i.id.clone(),self.identity_password(i).ok()??))).collect(),
                identity_linked_key_ids:p.identities.iter().filter_map(|i|Some((i.id.clone(),i.key_id.clone()?))).collect(),
                ..KeychainState::default()
            };
        }

        // 2. Proxies
        subpages.proxies = self.proxy_state();

        // 3. Port Forwarding
        if !p.port_forwarding_rules.is_empty() {
            subpages.port_forwarding = PortForwardingState {
                rules: netcatty_domain::models::ordered_forward_rules(&p.port_forwarding_rules)
                    .into_iter()
                    .map(|r| PortForwardRuleItem {
                        id: r.id.clone(),
                        label: r.label.clone(),
                        rule_type: match r.kind {
                            PortForwardType::Local => ForwardRuleType::Local,
                            PortForwardType::Remote => ForwardRuleType::Remote,
                            PortForwardType::Dynamic => ForwardRuleType::Dynamic,
                        },
                        host_id:r.host_id.clone(),
                        host_label: r
                            .host_id
                            .as_deref()
                            .and_then(|id| host_label_by_id.get(id).copied())
                            .unwrap_or("Unassigned")
                            .to_string(),
                        bind_addr: r.bind_address.clone(),
                        local_port: r.local_port,created_at:r.created_at,
                        remote_target: PortForwardRuleItem::display_target(
                            r.remote_host.as_deref(), r.remote_port,
                        ),
                        active: false,
                        auto_start: r.auto_start.unwrap_or(false) && !self.snapshot.manual_forward_ids.contains(&r.id),
                    })
                    .collect(),
                // Omitted autoReconnect follows autoStart until the user overrides it.
                rule_auto_reconnect: p.port_forwarding_rules.iter()
                    .filter_map(|r| r.auto_reconnect.map(|value| (r.id.clone(), value)))
                    .collect(),
                ..PortForwardingState::default()
            };
        }

        subpages.port_forwarding.hosts=p.hosts.iter().filter(|h|h.protocol.is_none() || h.protocol==Some(netcatty_domain::models::HostProtocol::default())).map(|h|(h.id.clone(),h.label.clone())).collect();

        // 4. Snippets & Scripts
        if !p.snippets.is_empty() || !p.snippet_packages.is_empty() {
            subpages.snippets = SnippetsState {
                packages: p.snippet_packages.clone(),
                items: p.snippets.iter().map(snippet_item).collect(),
                item_options: p.snippets.iter().map(|s| (s.id.clone(), snippet_options(s))).collect(),
                ..SnippetsState::default()
            };
        }

        // 5. Notes
        if !p.notes.is_empty() || !p.note_groups.is_empty() {
            let ordered = netcatty_domain::models::ordered_notes(&p.notes);
            let notes: Vec<VaultNoteItem> = ordered
                .into_iter()
                .map(|n| VaultNoteItem {
                    id: n.id.clone(),
                    title: n.title.clone(),
                    group: n.group.clone().unwrap_or_default(),
                    tags: n.tags.clone().unwrap_or_default(),
                    pinned: n.is_pinned.unwrap_or(false),
                    linked_host_ids: n
                        .linked_host_ids
                        .clone()
                        .unwrap_or_default()
                        .into_iter()
                        .map(|hid| {
                            let lbl = host_label_by_id
                                .get(hid.as_str())
                                .copied()
                                .unwrap_or(&hid)
                                .to_string();
                            (hid, lbl)
                        })
                        .collect(),
                    markdown: n.content.clone(),
                    updated_label: format_timestamp_short(n.updated_at),
                    reordered_at: None,
                })
                .collect();
            let selected_note_id = notes.first().map(|n| n.id.clone()).unwrap_or_default();
            let expanded_groups = notes.iter().flat_map(|note|
                netcatty_domain::models::ancestor_note_group_paths(&note.group)).collect();
            subpages.notes = NotesState {
                expanded_groups,
                groups: p.note_groups.clone(),
                notes,
                selected_note_id,
                ..NotesState::default()
            };
        }

        // 6. Known Hosts & RD Certs
        if !p.known_hosts.is_empty() || !p.remote_desktop_certs.is_empty() {
            subpages.known_hosts = KnownHostsState {
                ssh_hosts: p
                    .known_hosts
                    .iter()
                    .map(|kh| KnownHostItem {
                        id: kh.id.clone(),
                        hostname: kh.hostname.clone(),
                        port: kh.port,
                        key_type: kh.key_type.clone(),
                        fingerprint: kh
                            .fingerprint
                            .clone()
                            .unwrap_or_else(|| kh.public_key.clone()),
                        discovered_at: kh.discovered_at,
                        order: kh.order,
                        converted_to_host_id: kh.converted_to_host_id.clone(),
                    })
                    .collect(),
                rd_certs: p
                    .remote_desktop_certs
                    .iter()
                    .map(|c| RdCertItem {
                        details: c.into(),
                        id: c.id.clone(),
                        hostname: c.hostname.clone(),
                        port: c.port,
                        subject: c.subject.clone(),
                        sha256: c.fingerprint_sha256.clone(),
                        expires: c
                            .expires_at
                            .map(format_timestamp_date)
                            .unwrap_or_else(|| "Pinned".into()),
                    })
                    .collect(),
                ..KnownHostsState::default()
            };
        }
        subpages
            .known_hosts
            .set_active_host_ids(p.hosts.iter().map(|h| h.id.as_str()));

        // 7. Connection Logs
        if !self.snapshot.connection_logs.is_empty() {
            subpages.logs = ConnectionLogsState {
                logs: self.history_rows(),
                ..ConnectionLogsState::default()
            };
        }

        subpages.snippets.shell_history=self.snapshot.shell_history.iter().map(|r|crate::chrome::vault::snippets::ShellHistoryPreviewItem{id:r.id.clone(),command:r.command.clone(),host_label:r.host_label.clone(),timestamp:r.timestamp}).collect();
        subpages
    }

}

fn snippet_item(s: &Snippet) -> SnippetItem {
    let vars = Template::parse(&s.command).parameters
        .into_iter()
        .map(|v| v.name)
        .collect();
    let kind = match (s.kind, s.language) {
        (Some(DomainSnippetKind::Script), Some(ScriptLanguage::Python)) => {
            UiSnippetKind::ScriptPy
        }
        (Some(DomainSnippetKind::Script), _) => UiSnippetKind::ScriptJs,
        _ => UiSnippetKind::Snippet,
    };
    let trigger = match s.trigger {
        Some(DomainTrigger::OnConnect) => UiTrigger::OnConnect,
        Some(DomainTrigger::OnOutput) => UiTrigger::OnOutput,
        _ => UiTrigger::Manual,
    };
    SnippetItem {
        id: s.id.clone(),
        package_path: s.package.clone().unwrap_or_default(),
        name: s.label.clone(),
        kind,
        trigger,
        code: s.command.clone(),
        variables: vars,
    }
}

fn snippet_options(s: &Snippet) -> crate::chrome::vault::snippets::SnippetItemOptions {
    crate::chrome::vault::snippets::SnippetItemOptions {
        order: s.order,
        no_auto_run: s.no_auto_run.unwrap_or(false),
        line_by_line: s.multi_line_run_mode == Some(netcatty_domain::models::MultiLineRunMode::LineDelay),
        targets_all_hosts: s.targets_all_hosts.unwrap_or(false),
        target_ids:s.targets.clone().unwrap_or_default(),
        target_ids_explicit:s.targets.is_some(),
        target_groups:s.target_groups.clone(),
        trigger_pattern: s.trigger_pattern.clone().unwrap_or_default(),
        shortkey: s.shortkey.clone(),
    }
}

impl VaultRuntime {
    /// Update just the committed row, keeping other drafts, filters and selection intact.
    pub(crate) fn refresh_snippet_row(&self, rows: &mut SnippetsState, id: &str) {
        let Some(record) = self.payload().snippets.iter().find(|s| s.id == id) else {
            rows.items.retain(|s| s.id != id);
            rows.item_options.remove(id);
            rows.selected_item_ids.remove(id);
            return;
        };
        if let Some(folder) = &record.package {
            if !folder.is_empty() && !rows.packages.contains(folder) {
                rows.packages.push(folder.clone());
            }
        }
        if let Some(row) = rows.items.iter_mut().find(|s| s.id == id) {
            *row = snippet_item(record);
        } else {
            rows.items.push(snippet_item(record));
        }
        rows.item_options.insert(id.to_owned(), snippet_options(record));
    }
}

impl VaultRuntime {
    /// Compute Electron's reorderVaultItems ranks over all keys, including those
    /// hidden behind a newer record. Keep storage traversal order unchanged: it
    /// also determines precedence when importing conflicting SSH trust records.
    pub(crate) fn reorder_known_host_keys(
        &mut self,
        source: &str,
        target: &str,
        after: bool,
    ) -> Result<(), DomainError> {
        if source == target {
            return Ok(());
        }
        let snapshot = self.store.edit_snapshot_if_changed(|snap| {
            let keys = &mut snap.payload.known_hosts;
            let mut ranked = keys.iter().enumerate()
                .map(|(i, key)| (i, key.id.as_str(), key.order))
                .collect::<Vec<_>>();
            netcatty_domain::host_tree::order::sort_hosts_by_saved_order(
                &mut ranked, |row| row.2, |row| ("", row.1),
            );
            let Some(from) = ranked.iter().position(|row| row.1 == source) else {
                return Ok(false);
            };
            let item = ranked.remove(from);
            let Some(to) = ranked.iter().position(|row| row.1 == target) else {
                return Ok(false);
            };
            ranked.insert(to + usize::from(after), item);
            let permutation: Vec<_> = ranked.into_iter().map(|row| row.0).collect();
            let mut changed = false;
            for (rank, index) in permutation.into_iter().enumerate() {
                let order = Some((rank as i64 + 1) * 1000);
                changed |= keys[index].order != order;
                keys[index].order = order;
            }
            if changed {
                snap.payload.synced_at = chrono::Utc::now().timestamp_millis();
            }
            Ok(changed)
        })?;
        self.snapshot = snapshot.into();
        *self.last_saved.lock() = self.snapshot.clone();
        Ok(())
    }
}
