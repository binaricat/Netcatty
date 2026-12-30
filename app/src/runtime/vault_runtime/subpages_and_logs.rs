use super::*;

impl VaultRuntime {
    /// Persist UI subpage mutations back into `VaultSnapshot` atomically.
    pub fn sync_from_ui_subpages(&mut self, subpages: &VaultSubpagesState) -> Result<(), DomainError> {
        self.sync_pages(&subpages.proxies, Some(subpages), None)
    }

    /// Editing proxies must not flush unrelated drafts or rewrite other collections.
    pub(crate) fn sync_proxy_page(
        &mut self,
        proxies: &ProxiesState,
        duplicate: Option<(&str, &str)>,
    ) -> Result<(), DomainError> {
        self.sync_pages(proxies, None, duplicate)
    }

    fn sync_pages(
        &mut self,
        proxies: &ProxiesState,
        other_pages: Option<&VaultSubpagesState>,
        duplicate: Option<(&str, &str)>,
    ) -> Result<(), DomainError> {
        let now = Utc::now().timestamp_millis();

        let previous = self.snapshot.clone();
        let old_secrets = self.proxy_password_keys();
        let mut staged = Vec::new();
        let removed_ids = match self.stage_proxy_profiles(proxies, now, &mut staged) {
            Ok(mut profiles) => {
                if other_pages.is_none() {
                    self.prepare_proxy_order_and_copy(&mut profiles, duplicate);
                }
                let remaining_ids: std::collections::HashSet<&str> =
                    profiles.iter().map(|p| p.id.as_str()).collect();
                let removed_ids: Vec<String> = previous
                    .payload
                    .proxy_profiles
                    .iter()
                    .filter(|p| !remaining_ids.contains(p.id.as_str()))
                    .map(|p| p.id.clone())
                    .collect();
                let payload = &mut self.snapshot.payload;
                payload.proxy_profiles = profiles;
                for removed_id in &removed_ids {
                    netcatty_domain::credentials::remove_proxy_profile_references(
                        removed_id,
                        &mut payload.hosts,
                        &mut payload.group_configs,
                    );
                }
                removed_ids
            }
            Err(error) => {
                for key in staged { let _ = self.delete_secret(&key); }
                return Err(error);
            }
        };
        let default_id = proxies.profiles.iter().find(|p| p.is_global_default).map(|p| p.id.clone());
        if !self.shares_desktop() && (self.snapshot.payload.settings.is_some() || default_id.is_some()) {
            self.snapshot.payload.settings.get_or_insert_with(Default::default).default_proxy_profile_id = default_id;
        }

        if let Some(subpages) = other_pages {
            self.stage_other_pages(subpages, &previous, now);
        }
        self.snapshot.payload.synced_at = now;
        self.snapshot.payload.record_populated_collections();
        let result = self.persist_window_checked_and_update(
            &self.snapshot,
            false,
            |latest| {
                if other_pages.is_none() {
                    for old in &previous.payload.proxy_profiles {
                        let proposed = self.snapshot.payload.proxy_profiles.iter().find(|p| p.id == old.id);
                        if proposed != Some(old) && latest.payload.proxy_profiles.iter()
                            .find(|p| p.id == old.id) != Some(old)
                        {
                            return Err(DomainError::Storage(
                                "This proxy changed in another window. Reopen it before saving.".into(),
                            ));
                        }
                    }
                }
                Ok(())
            },
            |latest| {
                // The merge can introduce hosts or groups created after the dialog opened.
                for id in &removed_ids {
                    netcatty_domain::credentials::remove_proxy_profile_references(
                        id, &mut latest.payload.hosts, &mut latest.payload.group_configs,
                    );
                    if let Some(settings) = latest.payload.settings.as_mut() {
                        if settings.default_proxy_profile_id.as_ref() == Some(id) {
                            settings.default_proxy_profile_id = None;
                        }
                    }
                }
            },
        );
        if let Err(error) = result {
            self.snapshot = previous;
            for key in staged { let _ = self.delete_secret(&key); }
            return Err(error);
        }
        self.release_proxy_passwords(&old_secrets);
        Ok(())
    }

    fn stage_other_pages(&mut self, subpages: &VaultSubpagesState, previous: &VaultSnapshot, now: i64) {
        // Sync Port Forwarding rules (stripped of live runtime status/error via domain helper)
        let mut pf_rules: Vec<PortForwardRule> = subpages
            .port_forwarding
            .rules
            .iter()
            .map(|r| {
                let previous = self.snapshot.payload.port_forwarding_rules.iter().find(|old| old.id == r.id);
                // Saving a different vault page must not materialize a missing
                // port or change a stored empty host into an omitted field.
                let (remote_host, remote_port) = previous
                    .filter(|old| PortForwardRuleItem::display_target(
                        old.remote_host.as_deref(), old.remote_port,
                    ) == r.remote_target)
                    .map(|old| (old.remote_host.clone(), old.remote_port))
                    .unwrap_or_else(|| r.destination());
                PortForwardRule {
                    id: r.id.clone(),
                    label: r.label.clone(),
                    order: previous.and_then(|r| r.order),
                    kind: match r.rule_type {
                        ForwardRuleType::Local => PortForwardType::Local,
                        ForwardRuleType::Remote => PortForwardType::Remote,
                        ForwardRuleType::Dynamic => PortForwardType::Dynamic,
                    },
                    local_port: r.local_port,
                    bind_address: r.bind_addr.clone(),
                    remote_host,
                    remote_port,
                    host_id:r.host_id.clone(),
                    auto_start: match previous {
                        Some(old) if self.snapshot.manual_forward_ids.contains(&r.id) && !r.auto_start => old.auto_start,
                        Some(old) if old.auto_start.is_none() && !r.auto_start => None,
                        _ => Some(r.auto_start),
                    },
                    auto_reconnect:subpages.port_forwarding.rule_auto_reconnect.get(&r.id).copied(),
                    status: PortForwardStatus::Inactive,
                    error: None,
                    created_at:r.created_at,
                    last_used_at:previous.and_then(|r|r.last_used_at),
                    extras: previous.map(|r|r.extras.clone()).unwrap_or_default(),
                }
            })
            .collect();
        self.snapshot.manual_forward_ids.retain(|id| subpages.port_forwarding.rules.iter().any(|r| r.id == *id && !r.auto_start));
        // Compare in display order. An unrelated save must preserve both the
        // original array order and any missing ranks in the stored collection.
        let rules = &mut self.snapshot.payload.port_forwarding_rules;
        if pf_rules.iter().ne(netcatty_domain::models::ordered_forward_rules(rules)) {
            netcatty_domain::models::apply_forward_order(rules, &mut pf_rules);
            *rules = netcatty_domain::credentials::to_persisted_port_forwarding_rules(&pf_rules);
        }

        // Sync Snippets & Packages; prune dangling host login/connect script bindings on deletion
        let prev_snippet_ids: std::collections::HashSet<String> = self
            .snapshot
            .payload
            .snippets
            .iter()
            .map(|s| s.id.clone())
            .collect();
        self.snapshot.payload.snippet_packages = subpages.snippets.packages.clone();
        self.snapshot.payload.snippets = subpages
            .snippets
            .items
            .iter()
            .map(|s| {
                let (kind, language) = match s.kind {
                    UiSnippetKind::Snippet => (Some(DomainSnippetKind::Snippet), None),
                    UiSnippetKind::ScriptJs => {
                        (Some(DomainSnippetKind::Script), Some(ScriptLanguage::Javascript))
                    }
                    UiSnippetKind::ScriptPy => {
                        (Some(DomainSnippetKind::Script), Some(ScriptLanguage::Python))
                    }
                };
                let old = self.snapshot.payload.snippets.iter().find(|item| item.id == s.id);
                let options = subpages.snippets.item_options.get(&s.id);
                let package = preserve_optional(old.and_then(|s| s.package.clone()), s.package_path.clone(), String::new());
                let target_options = subpages.snippets.saved_target_options(&s.id);
                let targets = target_options.filter(|opts|opts.target_ids_explicit || !opts.target_ids.is_empty()).map(|opts|opts.target_ids.clone());
                let domain_kind = kind.unwrap_or(DomainSnippetKind::Snippet);
                let domain_trigger = match s.trigger {
                    UiTrigger::Manual => DomainTrigger::Manual,
                    UiTrigger::OnConnect => DomainTrigger::OnConnect,
                    UiTrigger::OnOutput => DomainTrigger::OnOutput,
                };
                let run_mode = if options.is_some_and(|v|v.line_by_line) { netcatty_domain::models::MultiLineRunMode::LineDelay } else { netcatty_domain::models::MultiLineRunMode::Paste };
                Snippet {
                    id: s.id.clone(), label:s.name.clone(), command:s.code.clone(),
                    tags:old.and_then(|previous| previous.tags.clone()),
                    package, targets,
                    target_groups: target_options.and_then(|v|v.target_groups.clone()),
                    targets_all_hosts: preserve_optional(old.and_then(|s|s.targets_all_hosts),target_options.is_some_and(|v|v.targets_all_hosts),false),
                    shortkey: options.and_then(|v|v.shortkey.clone()),
                    no_auto_run: preserve_optional(old.and_then(|s|s.no_auto_run),options.is_some_and(|v|v.no_auto_run),false),
                    multi_line_run_mode: preserve_optional(old.and_then(|s|s.multi_line_run_mode),run_mode,netcatty_domain::models::MultiLineRunMode::Paste),
                    order: old.and_then(|previous| previous.order),
                    kind: preserve_optional(old.and_then(|s|s.kind),domain_kind,DomainSnippetKind::Snippet),
                    language: if old.is_some_and(|o| o.language.is_none() && o.kind==Some(DomainSnippetKind::Script)) && language==Some(ScriptLanguage::Javascript) { None } else { language },
                    description: old.and_then(|previous| previous.description.clone()),
                    trigger: preserve_optional(old.and_then(|s|s.trigger),domain_trigger,DomainTrigger::Manual),
                    trigger_pattern: options.map(|v|v.trigger_pattern.clone()).filter(|v|!v.is_empty()),
                    extras: old.map(|previous| previous.extras.clone()).unwrap_or_default(),
                }
            })
            .collect();
        let next_snippet_ids: std::collections::HashSet<&str> = self
            .snapshot
            .payload
            .snippets
            .iter()
            .map(|s| s.id.as_str())
            .collect();
        let removed_snippet_ids: std::collections::HashSet<String> = prev_snippet_ids
            .into_iter()
            .filter(|id| !next_snippet_ids.contains(id.as_str()))
            .collect();
        if !removed_snippet_ids.is_empty() {
            let (_, pruned_hosts, _) =
                netcatty_domain::snippet_targets::delete_selected_snippets_from_vault(
                    &previous.payload.snippets,
                    &self.snapshot.payload.hosts,
                    &removed_snippet_ids,
                );
            self.snapshot.payload.hosts = pruned_hosts;
        }

        // A projection of the vault may be saved when editing a different page.
        // Keep untouched note timestamps, ordering, and fields from other clients,
        // and 3-way reconcile concurrent external note edits without data loss.
        let existing_notes: BTreeMap<_, _> = self.snapshot.payload.notes.iter()
            .map(|note| (note.id.as_str(), note)).collect();
        let mut local_notes: Vec<Note> = subpages.notes.notes.iter().map(|item| {
            let old = existing_notes.get(item.id.as_str()).copied();
            let links: Vec<_> = item.linked_host_ids.iter().map(|(id, _)| id.clone()).collect();
            if let Some(old) = old {
                if old.title == item.title && old.content == item.markdown &&
                    old.tags.as_deref().unwrap_or_default() == item.tags &&
                    old.linked_host_ids.as_deref().unwrap_or_default() == links &&
                    old.is_pinned.unwrap_or(false) == item.pinned {
                    if old.group.as_deref().unwrap_or_default() == item.group {
                        // Applying order updates also renumbers neighbors. Only the dragged
                        // note receives the drop time, once, even across later page saves.
                        let mut retained = old.clone();
                        if let Some(at) = item.reordered_at {
                            retained.updated_at = retained.updated_at.max(at);
                        }
                        return retained;
                    }
                    // A folder rename, move or removal changes only the path.
                    // Keep the note timestamp and any unprojected metadata.
                    if let Some((from, to)) = &subpages.notes.folder_remap {
                        let mapped = crate::chrome::vault::notes::replace_note_group_prefix(
                            old.group.as_deref(), from, to,
                        );
                        if mapped.as_deref().unwrap_or_default() == item.group {
                            return Note { group: mapped, ..old.clone() };
                        }
                    }
                }
            }
            Note {
                id: item.id.clone(), title: item.title.clone(), content: item.markdown.clone(),
                group: (!item.group.is_empty()).then(|| item.group.clone()),
                tags: (!item.tags.is_empty()).then(|| item.tags.clone()),
                linked_host_ids: (!links.is_empty()).then_some(links),
                created_at: old.map_or(now, |note| note.created_at), updated_at: now,
                order: old.and_then(|note| note.order), is_pinned: item.pinned.then_some(true),
                extras: old.map(|note| note.extras.clone()).unwrap_or_default(),
            }
        }).collect();
        let notes = &self.snapshot.payload.notes;
        let normalized_local = if local_notes.iter().eq(netcatty_domain::models::ordered_notes(notes)) {
            notes.clone()
        } else {
            netcatty_domain::models::apply_note_order(notes, &mut local_notes);
            netcatty_domain::models::normalize_vault_notes(local_notes, now)
        };
        let disk_notes = self
            .store
            .load_snapshot()
            .ok()
            .map(|s| s.payload.notes)
            .unwrap_or_else(|| previous.payload.notes.clone());
        let base_notes = self.last_saved.lock().payload.notes.clone();
        self.snapshot.payload.notes = if normalized_local == base_notes {
            disk_notes
        } else if disk_notes != base_notes {
            netcatty_domain::models::rebase_pending_vault_notes(
                &base_notes,
                &normalized_local,
                &disk_notes,
                now,
            )
        } else {
            normalized_local
        };
        self.snapshot.payload.note_groups = subpages.notes.groups.clone();

        // The live trust store is persisted independently of vault edits.
        if subpages.known_hosts.cert_revision.is_none() {
            // Sync Remote Desktop certificates (`vault-444`)
            let existing_rd_certs: BTreeMap<_, _> = self
                .snapshot
                .payload
                .remote_desktop_certs
                .iter()
                .map(|c| (c.id.as_str(), c))
                .collect();
            self.snapshot.payload.remote_desktop_certs = subpages
                .known_hosts
                .rd_certs
                .iter()
                .map(|item| {
                    if let Some(old) = existing_rd_certs.get(item.id.as_str()).copied() {
                        if old.hostname == item.hostname
                            && old.port == item.port
                            && old.subject == item.subject
                            && old.fingerprint_sha256 == item.sha256
                        {
                            return old.clone();
                        }
                        return RemoteDesktopCert {
                            id: item.id.clone(),
                            hostname: item.hostname.clone(),
                            port: item.port,
                            protocol: old.protocol.clone(),
                            subject: item.subject.clone(),
                            fingerprint_sha256: item.sha256.clone(),
                            trusted_at: old.trusted_at,
                            expires_at: old
                                .expires_at
                                .or_else(|| parse_rd_cert_expires_at(&item.expires)),
                            extras: old.extras.clone(),
                        };
                    }
                    RemoteDesktopCert {
                        id: item.id.clone(),
                        hostname: item.hostname.clone(),
                        port: item.port,
                        protocol: if item.port == 5900 || item.port == 5901 {
                            "vnc".to_string()
                        } else {
                            "rdp".to_string()
                        },
                        subject: item.subject.clone(),
                        fingerprint_sha256: item.sha256.clone(),
                        trusted_at: now,
                        expires_at: parse_rd_cert_expires_at(&item.expires),
                        extras: BTreeMap::new(),
                    }
                })
                .collect();
        }

        // Preserve any KnownHost.converted_to_host_id recorded on UI items (`10c-198`)
        for item in &subpages.known_hosts.ssh_hosts {
            if let Some(converted_id) = item
                .converted_to_host_id
                .as_ref()
                .filter(|id| !id.is_empty())
            {
                if let Some(kh) = self
                    .snapshot
                    .payload
                    .known_hosts
                    .iter_mut()
                    .find(|k| k.id == item.id)
                {
                    if kh.converted_to_host_id.is_none() {
                        kh.converted_to_host_id = Some(converted_id.clone());
                    }
                }
            }
        }
    }

    pub fn record_terminal_attempt(
        &mut self,
        event: super::super::terminal_runtime::ConnectionLogRecord,
        host_id: Option<&str>,
    ) -> Result<Option<ConnectionLogItem>, DomainError> {
        if let Some(end) = event.ended_at_ms {
            // A deleted active entry stays deleted when its transport stops.
            self.edit_history(|logs| {
                if let Some(log) = logs.iter_mut().find(|l| l.id == event.id) {
                    log.end_time = Some(end);
                    if event.transcript.is_empty() {
                        secret_seal::clear_log_replay(log);
                    } else {
                        log.terminal_data = Some(event.transcript);
                    }
                }
                Ok(false)
            })?;
            return Ok(self.snapshot.connection_logs.iter()
                .find(|log| log.id == event.id).map(connection_log_item));
        }
        let host = host_id.and_then(|id| self.find_domain_host(id));
        let local_username = std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_default();
        let log = ConnectionLog {
            id: event.id,
            session_id: Some(event.session_id.clone()),
            host_id: host_id.unwrap_or(&event.session_id).to_string(),
            host_label: event.label,
            hostname: event.hostname,
            username: if event.protocol.built_in() == Some(BuiltInHostProtocol::Local) {
                local_username.clone()
            } else {
                event.username
            },
            protocol: event.protocol,
            host_os: host.map(|h| h.os.clone()),
            host_distro: host.map(|h| netcatty_domain::host_tree::get_effective_host_distro(h).to_string()),
            host_icon_id: host.and_then(|h| h.icon_id),
            host_icon_mode: host.and_then(|h| h.icon_mode),
            host_icon_color: host.and_then(|h| h.icon_color),
            host_icon_color_mode: host.and_then(|h| h.icon_color_mode),
            host_icon_color_custom: host.and_then(|h| h.icon_color_custom.clone()),
            start_time: event.started_at_ms, end_time: None, local_username,
            local_hostname: gethostname::gethostname().to_string_lossy().into_owned(),
            saved: false, terminal_data: None, theme_id: None, font_size: None,
            recording_id: None, recordings: None, remote_desktop_meta: None,
            remote_desktop_events: None, extras: BTreeMap::new(),
        };
        let id = log.id.clone();
        self.record_connection_log(log)?;
        Ok(self.snapshot.connection_logs.iter().find(|l| l.id == id).map(connection_log_item))
    }

    /// Apply retention to the latest records under the vault lock. Another
    /// window may have starred a replay or deleted the session in the meantime.
    fn edit_history(
        &mut self,
        edit: impl FnOnce(&mut Vec<ConnectionLog>) -> Result<bool, DomainError>,
    ) -> Result<(), DomainError> {
        let mut baseline = self.last_saved.lock();
        let mut committed = Vec::new();
        let root_dir = self.root_dir().to_path_buf();
        let native = !self.store.shares_desktop();
        let mut prune_logs = false;
        self.store.edit_snapshot(|latest| {
            let logs = &mut latest.connection_logs;
            let previous_blobs: std::collections::HashSet<String> = logs.iter()
                .filter(|log| if native { secret_seal::has_log_blob(log) } else { log.terminal_data.is_some() })
                .map(|log| log.id.clone()).collect();
            let inserted = edit(logs)?;
            netcatty_domain::session_log::apply_connection_history_limits_with_replays(
                logs, inserted,
                |log| if native { secret_seal::has_log_replay(&root_dir, log) }
                    else { log.terminal_data.is_some() || secret_seal::has_log_blob(log) },
                secret_seal::clear_log_replay,
            );
            if native {
                secret_seal::write_connection_log_blobs_and_project(&root_dir, logs)?;
                let retained: std::collections::HashSet<&str> = logs.iter()
                    .filter(|log| secret_seal::has_log_blob(log)).map(|log| log.id.as_str()).collect();
                prune_logs = previous_blobs.iter().any(|id| !retained.contains(id.as_str()));
            }
            committed = logs.clone();
            if !native {
                for log in &mut committed {
                    if log.terminal_data.is_some() && !previous_blobs.contains(&log.id) {
                        secret_seal::project_connection_logs_for_disk(std::slice::from_mut(log));
                    }
                }
            }
            Ok(())
        })?;
        baseline.connection_logs.clone_from(&committed);
        self.snapshot.connection_logs = committed;
        drop(baseline);
        if prune_logs {
            secret_seal::prune_committed_connection_log_blobs(&self.store);
        }
        Ok(())
    }

    /// Shared profiles keep replay text in Chromium's entries store.
    pub fn load_connection_log_terminal_data(&self, id: &str) -> Option<Arc<str>> {
        let log = self.snapshot.connection_logs.iter().find(|log| log.id == id)?;
        log.terminal_data.clone().or_else(|| {
            if self.store.shares_desktop() {
                FileVaultStore::desktop_replay(self.root_dir(), id)?.ok()?.map(Arc::from)
            } else if secret_seal::has_log_blob(log) {
                secret_seal::read_log_blob(self.root_dir(), id)
            } else {
                None
            }
        })
    }

    pub(crate) fn history_rows(&self) -> Vec<ConnectionLogItem> {
        self.snapshot.connection_logs.iter().map(connection_log_item).collect()
    }

    pub fn set_log_saved(&mut self, id: &str, saved: bool) -> Result<(), DomainError> {
        self.edit_history(|logs| {
            let row = logs.iter_mut().find(|l| l.id == id)
                .ok_or_else(|| DomainError::Storage("The log has been removed.".into()))?;
            row.saved = saved;
            Ok(false)
        })
    }

    pub fn delete_connection_log(&mut self, id: &str) -> Result<(), DomainError> {
        self.edit_history(|logs| {
            logs.retain(|log| log.id != id);
            Ok(false)
        })
    }

    pub fn save_log_appearance(
        &mut self,
        id: &str,
        theme: Option<String>,
        font_size: Option<f32>,
    ) -> Result<(), DomainError> {
        self.edit_history(|logs| {
            let log = logs.iter_mut().find(|log| log.id == id)
                .ok_or_else(|| DomainError::Storage("The log has been removed.".into()))?;
            log.theme_id = theme;
            log.font_size = font_size;
            Ok(false)
        })
    }

    /// Append a completed or active `ConnectionLog` and persist atomically.
    pub fn record_connection_log(&mut self, log: ConnectionLog) -> Result<(), DomainError> {
        self.edit_history(|logs| {
            if let Some(slot) = logs.iter_mut().find(|l| l.id == log.id) {
                *slot = log;
                Ok(false)
            } else {
                logs.insert(0, log);
                Ok(true)
            }
        })
    }

    // -----------------------------------------------------------------------
    // 7-Format Import / Export & Official Backup Import
    // -----------------------------------------------------------------------

}
