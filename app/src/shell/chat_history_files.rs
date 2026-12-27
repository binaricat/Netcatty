use super::*;
use crate::chrome::side_panel::ai_chat::history_files;
use crate::runtime::vault_runtime::{chat_backup::ImportContext, chat_sessions::ChatSessionStore};
use netcatty_domain::DomainError;
use netcatty_ui::i18n::Messages;

enum HistoryFile { Export(Option<String>), Merge, Replace }

impl NetcattyShell {
    pub(super) fn mention_hosts(
        &self,
        tab: &WorkTabItem,
        cx: &App,
    ) -> Vec<crate::chrome::side_panel::ai_chat::mention::Host> {
        use crate::chrome::side_panel::ai_chat::mention::Host;
        if !matches!(tab.kind, WorkTabKind::Local | WorkTabKind::Ssh | WorkTabKind::Vnc | WorkTabKind::Rdp) {
            return Vec::new();
        }
        let sessions = &self.workspace_controller.sessions;
        if let Some(ws) = self.workspace_controller.get_workspace(&tab.id) {
            return ws
                .read(cx)
                .root
                .collect_session_ids()
                .into_iter()
                .filter_map(|id| {
                    let entity = sessions.get_session(&id)?;
                    let session = entity.read(cx);
                    let host = session
                        .host_id
                        .as_deref()
                        .and_then(|id| self.host_by_id(id));
                    let hostname = host
                        .map(|h| h.hostname.clone())
                        .unwrap_or_else(|| session.address.clone());
                    Some(Host {
                        id,
                        label: session.label.clone(),
                        hostname,
                        remote_desktop: host.is_some_and(|h|matches!(h.protocol,HostProtocol::Rdp|HostProtocol::Vnc)),
                        connected: session.status == netcatty_terminal::SessionStatus::Connected,
                    })
                })
                .collect();
        }
        let host = tab.host_id.as_deref().and_then(|id| self.host_by_id(id));
        vec![Host {
            id: tab.id.clone(),
            label: tab.title.clone(),
            hostname: host
                .map(|h| h.hostname.clone())
                .or_else(|| tab.address.clone())
                .unwrap_or_default(),
            remote_desktop: tab.kind.remote_desktop_protocol().is_some(),
            connected: tab.status == SessionStatus::Connected,
        }]
    }
    pub(super) fn chat_locations(
        &self,
        cx: &App,
    ) -> crate::chrome::side_panel::ai_chat::global_rows::Locations {
        use crate::chrome::side_panel::ai_chat::global_rows::{Locations, Target};
        let mut info = Locations::default();
        let external = self.settings_runtime.as_ref().and_then(|settings| {
            settings.settings().ai.extras.get("externalAgents").cloned()
                .or_else(|| settings.local_ui::<serde_json::Value>("netcatty_ai_external_agents_v1"))
        });
        if let Some(agents) = external.as_ref().and_then(serde_json::Value::as_array) {
            for agent in agents {
                if let (Some(id), Some(name)) = (agent["id"].as_str(), agent["name"].as_str()) {
                    info.agents.entry(id.into()).or_insert_with(|| name.into());
                }
            }
        }
        if let Some(v) = self.vault_runtime.as_ref() {
            for h in &v.payload().hosts {
                let name = if h.label.trim().is_empty() {
                    &h.hostname
                } else {
                    &h.label
                };
                info.hosts.insert(h.id.clone(), name.clone());
            }
        }
        let mut terminals = Vec::new();
        for tab in self
            .tabs
            .iter()
            .filter(|t| matches!(t.kind, WorkTabKind::Ssh | WorkTabKind::Local))
        {
            let scope = self.chat_history_scope(&tab.id, tab.host_id.as_deref(), cx);
            if scope.workspace_title.is_some() {
                info.targets.push(Target {
                    workspace: true,
                    id: tab.id.clone(),
                    tab: tab.id.clone(),
                    label: tab.title.clone(),
                    hosts: scope.host_ids.clone(),
                });
            }
            let ids = if scope.members.is_empty() && scope.workspace_title.is_none() {
                vec![tab.id.clone()]
            } else {
                scope.members
            };
            for id in ids {
                let session = self.workspace_controller.sessions.get_session(&id);
                let label = session
                    .as_ref()
                    .map(|s| s.read(cx).label.clone())
                    .filter(|v| !v.is_empty())
                    .unwrap_or_else(|| tab.title.clone());
                let hosts: Vec<String> = session
                    .as_ref()
                    .and_then(|s| s.read(cx).host_id.clone())
                    .or_else(|| tab.host_id.clone())
                    .into_iter()
                    .collect();
                for id in &hosts {
                    info.hosts
                        .entry(id.clone())
                        .or_insert_with(|| label.clone());
                }
                terminals.push(Target {
                    workspace: false,
                    id,
                    tab: tab.id.clone(),
                    label,
                    hosts,
                });
            }
        }
        info.targets.extend(terminals);
        info
    }
    pub(super) fn chat_history_scope(
        &self,
        tab: &str,
        host: Option<&str>,
        cx: &App,
    ) -> crate::chrome::side_panel::ai_chat::history_scope::ChatScope {
        use crate::chrome::side_panel::ai_chat::history_scope::ChatScope;
        let mut scope = ChatScope::from_tab(tab);
        scope.members = self
            .workspace_controller
            .get_workspace(tab)
            .map(|w| w.read(cx).root.collect_session_ids())
            .or_else(|| self.restored_workspaces.get(tab).map(|w| w.root.collect_session_ids()))
            .unwrap_or_default();
        if self.is_workspace_add_target(tab, cx) {
            scope.focused_member = self.workspace_controller.focused_session_id(tab, cx)
                .or_else(|| self.restored_workspaces.get(tab).map(|w| w.focused_session_id.clone())
                    .filter(|id| !id.is_empty()));
            scope.anchor_chat_id = self.workspace_controller.get_workspace(tab).map_or_else(
                || self.restored_workspaces.get(tab).and_then(|w| w.anchor_chat_id.clone()),
                |workspace| workspace.read(cx).anchor_chat_id.clone(),
            );
            scope.workspace_title = self
                .tabs
                .iter()
                .find(|t| t.id == tab)
                .map(|t| t.title.clone());
        } else if let [single] = scope.members.as_slice() {
            scope.target = Some(single.clone());
        }
        for member in &scope.members {
            if let Some(id) = self
                .workspace_controller
                .sessions
                .get_session(member)
                .and_then(|s| s.read(cx).host_id.clone())
            {
                if !scope.host_ids.contains(&id) {
                    scope.host_ids.push(id);
                }
            }
        }
        if scope.host_ids.is_empty() {
            scope.host_ids.extend(host.map(str::to_owned));
        }
        scope
    }
    pub(super) fn choose_chat_history_file(
        &self,
        import: bool,
        only: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mode = if import { HistoryFile::Merge } else { HistoryFile::Export(only) };
        self.history_file_dialog(mode, window, cx);
    }

    pub(super) fn replace_chat_history_file(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.history_file_dialog(HistoryFile::Replace, window, cx);
    }

    fn history_file_dialog(&self, mode: HistoryFile, window: &mut Window, cx: &mut Context<Self>) {
        let replace = matches!(mode, HistoryFile::Replace);
        let labels = Messages::current(cx);
        let Some(root) = self.vault_runtime.as_ref().map(|v| v.root_dir().to_owned()) else {
            crate::chrome::overlays::toast_warning(labels.text("ai.chat.exportUnavailable"), None);
            return;
        };
        let settings_dir = self
            .settings_runtime
            .as_ref()
            .map(|s| s.root_dir().to_owned())
            .unwrap_or_else(|| root.clone());
        let store = ChatSessionStore::new(root.clone());
        if !matches!(mode, HistoryFile::Export(_)) {
            let owner = window.window_handle();
            let chooser = cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some(labels.text(if replace { "ai.chat.replaceFromBackup" } else { "ai.chat.importSessions" }).into()),
            });
            cx.spawn(async move |_, cx| {
                let Ok(Ok(Some(paths))) = chooser.await else {
                    return;
                };
                let Some(path) = paths.into_iter().next() else {
                    return;
                };
                let loaded = cx.background_executor().spawn(async move {
                    store.read_import(&path, replace).map(|rows| (store, rows))
                }).await;
                let (store, imported) = match loaded {
                    Ok(loaded) => loaded,
                    Err(err) => {
                        crate::chrome::overlays::toast_error(err.to_string(), None);
                        return;
                    }
                };
                let stop = replace.then(|| imported.iter().filter_map(|r| r["id"].as_str().map(str::to_owned))
                    .collect::<HashSet<_>>());
                let setting_root = settings_dir.clone();
                let policy = cx.update(|cx| {
                    let mut live = HashSet::new();
                    for window in cx.windows() {
                        let _ = window.read::<gpui_kit::base::Root, _, _>(cx, |root_view, cx| {
                            let Ok(shell) = root_view
                                .read(cx)
                                .view()
                                .clone()
                                .downcast::<NetcattyShell>()
                            else {
                                return;
                            };
                            let shell = shell.read(cx);
                            if !shell
                                .vault_runtime
                                .as_ref()
                                .is_some_and(|v| v.root_dir() == root)
                            {
                                return;
                            }
                            for tab in &shell.tabs {
                                live.insert(tab.id.clone());
                                if let Some(workspace) =
                                    shell.workspace_controller.get_workspace(&tab.id)
                                {
                                    live.extend(workspace.read(cx).root.collect_session_ids());
                                }
                            }
                        });
                    }
                    let active = history_files::current_chats(&setting_root, &live, cx);
                    let streaming = history_files::streaming_chats(&setting_root, stop.as_ref(), cx);
                    (live, active, streaming)
                });
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let settings = SettingsRuntime::open_in_dir(setting_root)?;
                        let context = ImportContext {
                            live_targets: policy.0,
                            active_chats: policy.1,
                            message_cap: settings.local_message_cap(),
                        };
                        let plan = store.plan_import(imported, context, replace, &policy.2)?;
                        Ok::<_, DomainError>((store, plan, settings))
                    })
                    .await;
                let result = match result {
                    Err(error) => Err(error),
                    Ok((store, plan, settings)) => {
                        if plan.messages > 0 || plan.evicted > 0 {
                            use gpui_kit::{PromptButton, PromptLevel};
                            let detail = labels.format(
                                "ai.chat.importTrim",
                                &[
                                    ("messages", &plan.messages.to_string()),
                                    ("attachments", &plan.attachments.to_string()),
                                    ("chats", &plan.evicted.to_string()),
                                ],
                            );
                            let Ok(answer) = owner.update(cx, |_, window, cx| {
                                window.prompt(
                                    PromptLevel::Warning,
                                    labels.text("ai.chat.importSessions"),
                                    Some(&detail),
                                    &[
                                        PromptButton::cancel(labels.text("common.cancel")),
                                        PromptButton::ok(labels.text("common.import")),
                                    ],
                                    cx,
                                )
                            }) else {
                                return;
                            };
                            if !matches!(answer.await, Ok(1)) {
                                return;
                            }
                        }
                        let streaming = cx.update(|cx| history_files::streaming_chats(&settings_dir, None, cx));
                        if !streaming.is_disjoint(&plan.changed) {
                            crate::chrome::overlays::toast_error(labels.text("ai.chat.importFailed"), None);
                            return;
                        }
                        let counts = plan.counts;
                        cx.background_executor()
                            .spawn(async move {
                                let latest =
                                    SettingsRuntime::open_in_dir(settings.root_dir().to_owned())?;
                                if latest.local_message_cap() != settings.local_message_cap() {
                                    return Err(DomainError::Import(
                                        "Chat settings changed. Retry the import.".into(),
                                    ));
                                }
                                store.commit_import(plan).map(|_|counts)
                            })
                            .await
                    }
                };
                cx.update(|cx| {
                    match result {
                        Ok(counts) if counts.changed() == 0 && counts.skipped == 0 => {
                            crate::chrome::overlays::toast_warning(
                                labels.text("ai.chat.importNone"),
                                None,
                            );
                        }
                        Ok(counts) => {
                            if counts.changed() > 0 { history_files::reload(&settings_dir, cx); }
                            crate::chrome::overlays::toast_success(
                                labels.format("ai.chat.importSummary", &[
                                    ("added", &counts.added.to_string()),
                                    ("merged", &counts.merged.to_string()),
                                    ("replaced", &counts.replaced.to_string()),
                                    ("skipped", &counts.skipped.to_string()),
                                ]),
                                None,
                            );
                        }
                        Err(e) => {
                            crate::chrome::overlays::toast_error(e.to_string(), None);
                        }
                    }
                    cx.refresh_windows();
                });
            })
            .detach();
        } else if let HistoryFile::Export(only) = mode {
            let filename = chrono::Utc::now()
                .format("export-%Y%m%dT%H%M%S-%3fZ.json")
                .to_string();
            let dir = dirs::download_dir()
                .or_else(dirs::home_dir)
                .unwrap_or_default();
            let chooser = cx.prompt_for_new_path(&dir, Some(&filename));
            cx.spawn(async move |_, cx| {
                let Ok(Ok(Some(path))) = chooser.await else {
                    return;
                };
                let shown = path.display().to_string();
                let result: Result<(), DomainError> = cx
                    .background_executor()
                    .spawn(async move { store.export_backup(&path, only.as_deref()) })
                    .await;
                cx.update(|cx| {
                    match result {
                        Ok(()) => {
                            crate::chrome::overlays::toast_success(
                                labels.format("ai.chat.exportDone", &[("path", &shown)]),
                                None,
                            );
                        }
                        Err(e) => {
                            crate::chrome::overlays::toast_error(e.to_string(), None);
                        }
                    }
                    cx.refresh_windows();
                });
            })
            .detach();
        }
    }
}
