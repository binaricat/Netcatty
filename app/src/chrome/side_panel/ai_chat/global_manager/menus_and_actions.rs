use super::*;
use super::view::Menu;

pub(super) fn render_menu(
    panel: &Panel,
    rows: &[Row],
    agents: &[(String, String)],
    state: &AiChatPanelState,
    key: &str,
    d: &SidePanelDispatcher,
    labels: Labels,
    t: &UiTokens,
    cx: &mut App,
) -> Option<AnyElement> {
    let mode = panel.lock().manager.menu.clone()?;
    let mut menu = NcPopover::new("ai-manager-popover", t)
        .non_deferred()
        .width(if matches!(&mode, Menu::Row(_)) {
            144.
        } else {
            180.
        });
    let mut entries = Vec::new();
    match mode.clone() {
        Menu::Agents => {
            for (ix, (value, label)) in std::iter::once((
                String::new(),
                labels.text("ai.chat.managerFilterAllAgents").into(),
            ))
            .chain(agents.iter().cloned())
            .enumerate()
            {
                let p = panel.clone();
                entries.push((
                    button(
                        format!("ai-manager-agent-{ix}"),
                        label,
                        None,
                        t,
                        true,
                        move |_, cx| {
                            let mut view = p.lock();
                            view.manager.filter = value.clone();
                            view.manager.limit = 80;
                            view.close_popovers();
                            cx.refresh_windows();
                        },
                    )
                    .w_full(),
                    true,
                ));
            }
        }
        Menu::Target(id) => {
            let row = rows.iter().find(|r| r.id == id)?;
            let targets = state.locations.targets.iter().filter(|target| {
                row.dangling
                    || row.target.as_ref() != Some(&(target.kind().to_owned(), target.id.clone()))
            });
            let mut choices = Vec::new();
            if let Some(target) = state.locations.targets.iter().find(|t| {
                Some(&t.id) == state.history_scope().target.as_ref()
                    && t.kind() == state.history_scope().kind()
            }) {
                if row.dangling
                    || row.target.as_ref() != Some(&(target.kind().to_owned(), target.id.clone()))
                {
                    choices.push((
                        labels.text("ai.chat.managerRebindHere").to_owned(),
                        target.clone(),
                    ));
                }
            }
            for target in targets {
                choices.push((
                    format!(
                        "{}: {}",
                        labels.text(if target.workspace {
                            "ai.chat.chatsScopeWorkspace"
                        } else {
                            "ai.chat.chatsScopeTerminal"
                        }),
                        target.label
                    ),
                    target.clone(),
                ));
            }
            for (ix, (label, target)) in choices.into_iter().enumerate() {
                let p = panel.clone();
                let id = id.clone();
                let d = d.clone();
                entries.push((
                    button(
                        format!("ai-manager-target-{ix}"),
                        label,
                        None,
                        t,
                        true,
                        move |w, cx| {
                            {
                                let mut p = p.lock();
                                p.manager.moving = None;
                                p.close_popovers();
                            }
                            fire(&d, Action::Move(id.clone(), target.clone()), w, cx);
                        },
                    )
                    .w_full(),
                    true,
                ));
            }
        }
        Menu::Row(id) => {
            let r = rows.iter().find(|r| r.id == id)?;
            for (key_id, label, icon, ok) in [
                ("rename", "ai.chat.renameChat", IconName::Pencil, true),
                (
                    "title",
                    "ai.chat.managerRegenerateTitle",
                    IconName::RefreshCw,
                    !super::super::manager_titles::feedback::batch(state, &panel.lock(), cx).lock().busy(),
                ),
                (
                    "export",
                    "ai.chat.managerExportOne",
                    IconName::Download,
                    true,
                ),
                (
                    "move",
                    "ai.chat.managerRebind",
                    IconName::FolderOpen,
                    state.locations.targets.iter().any(|tg| {
                        r.dangling
                            || r.target.as_ref() != Some(&(tg.kind().to_owned(), tg.id.clone()))
                    }),
                ),
                ("delete", "common.delete", IconName::Trash, true),
            ] {
                if key_id == "move" && !ok {
                    continue;
                }
                let p = panel.clone();
                let id = id.clone();
                let row_title = r.title.clone();
                let d = d.clone();
                let key = key.to_owned();
                entries.push((
                    button(
                        format!("ai-manager-{key_id}"),
                        labels.text(label).into(),
                        Some(icon),
                        t,
                        ok,
                        move |w, cx| {
                            p.lock().close_popovers();
                            match key_id {
                                "rename" => history_rename::begin(&p, &key, &id, w, cx),
                                "title" => fire(&d, Action::Titles(vec![id.clone()]), w, cx),
                                "export" => fire(&d, Action::Export(id.clone()), w, cx),
                                "move" => update(&p, cx, |m| m.moving = Some(id.clone())),
                                _ => update(&p, cx, |m| {
                                    m.deleting = Some(PendingDelete::Single {
                                        id: id.clone(), title: row_title.clone(),
                                    });
                                }),
                            }
                        },
                    )
                    .w_full(),
                    ok,
                ));
            }
        }
    }
    let (handles, trigger) = {
        let mut p = panel.lock();
        p.manager
            .menu_items
            .resize_with(entries.len(), || cx.focus_handle());
        (p.manager.menu_items.clone(), p.manager.menu_trigger.clone())
    };
    let enabled: Vec<_> = entries
        .iter()
        .enumerate()
        .filter_map(|(i, (_, ok))| ok.then_some(i))
        .collect();
    for (i, (item, ok)) in entries.into_iter().enumerate() {
        if !ok {
            menu = menu.child(item);
            continue;
        }
        let all = handles.clone();
        let options = enabled.clone();
        let panel = panel.clone();
        let trigger = trigger.clone();
        let slot = options.iter().position(|index| *index == i).unwrap();
        menu = menu.child(item.track_focus(&handles[i]).on_key_down(move |e, w, cx| {
            let next = match e.keystroke.key.as_str() {
                "down" => (slot + 1) % options.len(),
                "up" => (slot + options.len() - 1) % options.len(),
                "home" => 0,
                "end" => options.len() - 1,
                "escape" | "tab" => {
                    panel.lock().close_popovers();
                    if let Some(h) = &trigger {
                        h.focus(w, cx);
                    }
                    cx.refresh_windows();
                    cx.stop_propagation();
                    return;
                }
                _ => return,
            };
            all[options[next]].focus(w, cx);
            cx.stop_propagation();
        }));
    }
    Some(anchored_menu(menu, true, panel.clone()))
}

pub(super) const ACTIVE_MAP: &str = "netcatty_ai_active_session_map_v1";
pub(super) type ActiveMap = HashMap<String, Option<String>>;

pub(super) fn pointers(state: &AiChatPanelState, mutate: impl FnOnce(&mut ActiveMap)) {
    if let Some(mut settings) = state
        .settings_dir
        .clone()
        .and_then(|d| SettingsRuntime::open_in_dir(d).ok())
    {
        let _ = settings.update_local_ui(ACTIVE_MAP, mutate);
    }
}
/// Official member-loss maintenance runs even when Catty has never been opened
/// in this process. A detached, still-live terminal keeps its own conversation.
pub(crate) fn finish_last_member(
    state: &AiChatPanelState,
    workspace: &str,
    member: &str,
    live: &Locations,
    cx: &mut App,
) {
    let Some(settings) = state
        .settings_dir
        .clone()
        .and_then(|dir| SettingsRuntime::open_in_dir(dir).ok())
    else {
        return;
    };
    let selected = selected_scopes(&settings);
    let workspace_key = format!("workspace:{workspace}");
    let member_key = format!("terminal:{member}");
    let Some(active) = selected.get(&workspace_key) else {
        return;
    };
    let Some(store) = state.vault_dir.clone().map(ChatSessionStore::new) else {
        return;
    };
    let rows = match store.read() {
        Ok(rows) => rows,
        Err(err) => {
            crate::chrome::overlays::toast_error(err.to_string(), None);
            return;
        }
    };
    let Some(row) = rows
        .iter()
        .find(|row| row["id"] == active.as_str() && row["scope"]["type"] == "terminal")
    else {
        return;
    };
    let Some(owner) = row["scope"]["targetId"]
        .as_str()
        .filter(|id| !id.is_empty())
    else {
        return;
    };
    let is_live = |id: &str| {
        live.targets
            .iter()
            .any(|target| !target.workspace && target.id == id)
    };
    let carried = owner == member || selected.get(&member_key) == Some(active);
    let promote = carried && !is_live(owner) && !is_live(member);
    if promote {
        if let Err(err) = store.keep_closed_member_chat(active, owner, workspace) {
            crate::chrome::overlays::toast_error(err.to_string(), None);
            return;
        }
    }
    pointers(state, |map| {
        let key = if promote { member_key } else { workspace_key };
        if map.get(&key).and_then(Option::as_deref) == Some(active.as_str()) {
            map.insert(key, None);
        }
    });
    let key = (
        state.read_tools.as_ref().map(|b| b.1),
        state.settings_dir.clone(),
        workspace.to_owned(),
    );
    if let Some(panel) = cx
        .try_global::<AiPanelRuntimeGlobal>()
        .and_then(|g| g.by_terminal.get(&key))
        .cloned()
    {
        let mut panel = panel.lock();
        if !promote && panel.active_session_id.as_ref() == Some(active) {
            panel.leave_chat();
            panel.active_session_id = None;
        }
        panel.hydrate();
        refresh_pointers(&mut panel);
    }
}

pub(in crate::chrome::side_panel::ai_chat) fn clear_departed_pointers(state: &AiChatPanelState, departed: &[String], active: &str) {
    pointers(state, |map| {
        for id in departed {
            let key = format!("terminal:{id}");
            if map.get(&key).and_then(Option::as_deref) == Some(active) {
                map.insert(key, None);
            }
        }
    });
}
pub(in crate::chrome::side_panel::ai_chat) fn handoff_pointers(
    state: &AiChatPanelState,
    source: &ChatScope,
    next: &ChatScope,
    active: Option<&str>,
) {
    let old = source.id();
    let target = next.id();
    pointers(state, |map| {
        map.remove(&old);
        if let Some(id) = active {
            for (key, selected) in map.iter_mut() {
                if key.starts_with("terminal:") && key != &target && selected.as_deref() == Some(id)
                {
                    *selected = None;
                }
            }
            map.insert(target, Some(id.into()));
        }
    });
}

pub(in crate::chrome::side_panel::ai_chat) fn remove_closed_scope(state: &AiChatPanelState, scope: &ChatScope) {
    let mut keys = BTreeSet::from([
        format!("terminal:{}", scope.tab),
        format!("workspace:{}", scope.tab),
    ]);
    keys.extend(
        scope
            .target
            .iter()
            .chain(&scope.members)
            .map(|id| format!("terminal:{id}")),
    );
    pointers(state, |map| map.retain(|key, _| !keys.contains(key)));
}
pub(in crate::chrome::side_panel::ai_chat) fn remember(panel: &mut LiveAiPanelRuntime) {
    let key = panel.scope.id();
    if let Some(id) = &panel.active_session_id {
        panel.manager.saved_active.insert(key.clone(), id.clone());
    } else {
        panel.manager.saved_active.remove(&key);
    }
    let Some(mut settings) = panel
        .settings_dir
        .clone()
        .and_then(|d| SettingsRuntime::open_in_dir(d).ok())
    else {
        return;
    };
    let _ = settings.update_local_ui::<ActiveMap>(ACTIVE_MAP, |map| {
        map.insert(key, panel.active_session_id.clone());
    });
}
pub(in crate::chrome::side_panel::ai_chat) fn selected_scopes(settings: &SettingsRuntime) -> HashMap<String, String> {
    settings.local_ui::<ActiveMap>(ACTIVE_MAP)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(key, chat)| chat.filter(|id| !id.is_empty()).map(|id| (key, id)))
        .collect()
}

pub(in crate::chrome::side_panel::ai_chat) fn refresh_pointers(panel: &mut LiveAiPanelRuntime) {
    if let Some(settings) = panel.settings_dir.clone().and_then(|dir| SettingsRuntime::open_in_dir(dir).ok()) {
        panel.manager.saved_active = selected_scopes(&settings);
    }
}
pub(in crate::chrome::side_panel::ai_chat) fn restore(panel: &mut LiveAiPanelRuntime) {
    refresh_pointers(panel);
    let key = format!("{}:{}", panel.scope.kind(), panel.scope.target.as_deref().unwrap_or_default());
    if let Some(chat) = panel.scope.initial_chat(&panel.sessions, &panel.manager.saved_active) {
        let id = chat.id.clone();
        if !panel.load_session_body(&id) { return; }
        if panel.active_session_id.as_deref() != Some(id.as_str()) { panel.revoke_successful_summary(); }
        panel.reply.messages = panel.sessions.iter().find(|s| s.id == id).unwrap().open_messages();
        panel.active_session_id = Some(id.clone());
        if panel.manager.saved_active.get(&key) != Some(&id) {
            remember(panel);
        }
    }
}
#[cfg(all(test, feature = "ui-tests"))]
#[::core::prelude::v1::test]
pub(super) fn blank_view_clears_only_its_scope_and_can_reopen_the_chat() {
    let dir = tempfile::tempdir().unwrap();
    let scope = ChatScope {
        members: vec!["left".into(), "right".into()],
        ..ChatScope::from_tab("pair")
    };
    let store = ChatSessionStore::new(dir.path().into());
    store.save(serde_json::json!({
        "id":"chat", "title":"chat", "agentId":"catty", "createdAt":1, "updatedAt":1,
        "scope":{"type":"workspace", "targetId":"pair"},
        "messages":[{"id":"first", "role":"user", "content":"original", "timestamp":1}]
    }), None).unwrap();
    let mut panel = LiveAiPanelRuntime {
        scope,
        settings_dir: Some(dir.path().into()),
        history_store: Some(store),
        ..Default::default()
    };
    let mut other = LiveAiPanelRuntime {
        scope: ChatScope::from_tab("other"),
        settings_dir: panel.settings_dir.clone(),
        active_session_id: Some("second".into()),
        ..Default::default()
    };
    remember(&mut other);
    panel.select_session("chat");
    assert_eq!(panel.reply.messages[0].content, "original");
    refresh_pointers(&mut other);
    assert_eq!(other.manager.saved_active["workspace:pair"], "chat");
    panel.show_blank_chat(AiAgentKind::Catty);
    assert!(panel.active_session_id.is_none());
    assert!(panel.reply.messages.is_empty());
    refresh_pointers(&mut other);
    assert!(!other.manager.saved_active.contains_key("workspace:pair"));
    assert_eq!(other.manager.saved_active["terminal:other"], "second");
    panel.select_session("chat");
    assert_eq!(panel.active_session_id.as_deref(), Some("chat"));
    assert_eq!(panel.reply.messages[0].content, "original");
}

pub(super) fn panels(state: &AiChatPanelState, cx: &App) -> Vec<Panel> {
    cx.try_global::<AiPanelRuntimeGlobal>()
        .into_iter()
        .flat_map(|g| &g.by_terminal)
        .filter(|((_, dir, _), _)| dir == &state.settings_dir)
        .map(|(_, p)| p.clone())
        .collect()
}
pub(crate) fn is_active_in(state: &AiChatPanelState, id: &str, tab: &str, cx: &App) -> bool {
    if let Some(p) = cx.try_global::<AiPanelRuntimeGlobal>().and_then(|g| {
        g.by_terminal.get(&(state.read_tools.as_ref().map(|b|b.1),state.settings_dir.clone(),tab.to_owned()))
    }) {
        return p.lock().active_session_id.as_deref() == Some(id);
    }
    let Some(settings) = state
        .settings_dir
        .clone()
        .and_then(|d| SettingsRuntime::open_in_dir(d).ok())
    else {
        return false;
    };
    let map = settings
        .local_ui::<ActiveMap>(ACTIVE_MAP)
        .unwrap_or_default();
    state.locations.jumpable().any(|t| {
        t.tab == tab
            && map
                .get(&format!("{}:{}", t.kind(), t.id))
                .and_then(|p| p.as_deref()).is_some_and(|p| p == id)
    })
}
pub(crate) fn stop_by_id(state: &AiChatPanelState, id: &str, cx: &App) {
    if let Some(global) = cx.try_global::<AiPanelRuntimeGlobal>() { global.service.clear_successful_summary(); }
    for panel in panels(state, cx) {
        panel.lock().stop_saved_reply(id);
    }
}
pub(crate) fn remove_scoped(input_owner: gpui_kit::WindowId,
    store: &crate::runtime::vault_runtime::chat_sessions::ChatSessionStore,
    state: &AiChatPanelState,
    id: &str,
    cx: &mut App,
) -> Result<bool, netcatty_domain::DomainError> {
    let (panel, _) = ensure_ai_runtime(input_owner, state, cx);
    let (chats, active, saved) = {
        let mut p = panel.lock();
        p.hydrate();
        refresh_pointers(&mut p);
        (p.sessions.clone(), p.active_session_id.clone(), p.manager.saved_active.clone())
    };
    let scope = state.history_scope();
    let visible = history_scope::ordered(&chats, state, &scope, false, cx);
    let Some(chat) = visible.iter().find(|s| s.id == id) else { return Ok(false) };
    let selected = scope.saved_selection(&saved, |candidate| visible.iter().any(|s| s.id == candidate));
    let open_draft = active.as_deref() == Some(id) || selected == Some(id) || visible.len() == 1;
    let agent = chat.source.as_ref().and_then(|r| r["agentId"].as_str()).unwrap_or(chat.agent.id());
    stop_by_id(state, id, cx);
    let ids = [id.to_owned()];
    store.remove_chats(&ids)?;
    forget(state, &ids, cx);
    if open_draft {
        let mut p = panel.lock();
        p.show_blank_chat(state.agent);
        p.selected_agent_id = Some(agent.to_owned());
    }
    Ok(open_draft)
}
pub(crate) fn forget(state: &AiChatPanelState, ids: &[String], cx: &mut App) {
    if let Some(global) = cx.try_global::<AiPanelRuntimeGlobal>() { global.service.clear_successful_summary(); }
    for panel in panels(state, cx) {
        let mut p = panel.lock();
        for id in ids { p.discard_background_reply(id); }
        p.manager.saved_active.retain(|_, chat| !ids.contains(chat));
        p.terminal_chat_selections.retain(|_, v| !ids.contains(v));
        if p.active_session_id
            .as_ref()
            .is_some_and(|v| ids.contains(v))
        {
            p.stop_active_stream();
            p.active_session_id = None;
            p.reply.messages.clear();
            p.reply.context_usage = None;
        }
        p.forget_drafts(ids, cx);
        p.hydrate();
    }
    pointers(state, |map| map.retain(|_, id| id.as_ref().is_none_or(|id| !ids.contains(id))));
    cx.refresh_windows();
}
pub(crate) fn open(input_owner: gpui_kit::WindowId, state: &AiChatPanelState, id: &str, cx: &mut App) {
    let (p, _) = ensure_ai_runtime(input_owner, state, cx);
    let mut p = p.lock();
    if p.active_session_id.as_deref() != Some(id) {
        p.select_session(id);
    }
    p.manager.leave();
    p.close_popovers();
}
pub(crate) fn move_to(input_owner: gpui_kit::WindowId, state: &AiChatPanelState, target: &Target, id: &str, cx: &mut App) {
    state.save_workspace_chat(crate::shell::chat_manager::WorkspaceChatUpdate::Rebound {
        workspace: target.workspace.then(|| target.id.clone()),
        chat: id.to_owned(),
    }, cx);
    let (p, _) = ensure_ai_runtime(input_owner, state, cx);
    let mut p = p.lock();
    p.terminal_chat_selections
        .insert(target.id.clone(), id.into());
    if target.workspace || p.scope.kind() != "workspace" {
        p.select_session(id);
    }
    pointers(state, |m| {
        m.insert(format!("{}:{}", target.kind(), target.id), Some(id.into()));
    });
}

pub(crate) use super::super::manager_titles::regenerate;

#[cfg(all(test, feature = "ui-tests"))]
mod snapshot_tests {
    use super::super::*;

    pub(super) fn fixture(root: &std::path::Path) -> AiChatPanelState {
        let store = ChatSessionStore::new(root.into());
        for (id, time) in [("older", 1), ("newer", 2)] {
            store.save(serde_json::json!({
                "id": id, "title": id, "agentId": "catty", "createdAt": time, "updatedAt": time,
                "scope": {"type": "workspace", "targetId": "pair"},
                "messages": [{"id": id, "role": "user", "content": id, "timestamp": time}]
            }), None).unwrap();
        }
        AiChatPanelState {
            terminal_scope: "pair".into(),
            chat_scope: ChatScope {
                members: vec!["left".into(), "right".into()],
                ..ChatScope::from_tab("pair")
            },
            settings_dir: Some(root.into()),
            vault_dir: Some(root.into()),
            ..Default::default()
        }
    }

    struct Host(AiChatPanelState, bool);
    impl Render for Host {
        fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            sync_visible_panel(&self.0, self.1, w, cx);
            if !self.1 {
                return div().into_any_element();
            }
            render_ai_chat_panel(
                &NetcattyTokens::midnight(), &self.0, "", Rc::new(|_, _, _| {}), w, cx,
            )
        }
    }

    #[::core::prelude::v1::test]
    pub(super) fn hidden_chat_survives_until_workspace_release_and_scoped_deletion() {
        use gpui_kit::test::TestWindowExt;
        let dir = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let state = fixture(dir.path());
        let foreign = fixture(other.path());
        let store = ChatSessionStore::new(dir.path().into());
        let mut app = TestAppContext::single();
        app.update(|cx| {
            gpui_kit::init(cx);
            netcatty_ui::init_markdown_editor(cx);
            crate::tokio_bridge::TokioRuntime::init(cx);
        });
        let (host, ui) = app.add_window_view(|_, _| Host(state.clone(), true));
        ui.update(|w, cx| {
            w.render_frame(cx);
            let owner = w.window_handle().window_id();
            let (panel, _) = ensure_ai_runtime(owner, &state, cx);
            let (control, _) = ensure_ai_runtime(owner, &foreign, cx);
            let [parked, active, unrelated] = [(); 3].map(|_| CancellationToken::new());
            control.lock().reply.cancel = Some(unrelated.clone());
            panel.lock().reply.cancel = Some(parked.clone());
            open(owner, &state, "older", cx);
            panel.lock().reply.cancel = Some(active.clone());
            host.update(cx, |h, cx| {
                h.1 = false;
                cx.notify();
            });
            w.render_frame(cx);
            assert!(!parked.is_cancelled() && !active.is_cancelled());
            release_workspace(owner, &state, &state.chat_scope, cx);
            assert!(parked.is_cancelled() && active.is_cancelled());
            assert_eq!(store.read().unwrap().len(), 2);

            open(owner, &state, "newer", cx);
            assert!(remove_scoped(owner, &store, &state, "newer", cx).unwrap());
            let remaining = store.read().unwrap();
            assert_eq!(remaining.len(), 1);
            assert_eq!(remaining[0]["id"], "older");
            assert!(!unrelated.is_cancelled());
            assert_eq!(control.lock().reply.messages[0].content, "newer");
            assert_eq!(ChatSessionStore::new(other.path().into()).read().unwrap().len(), 2);
        });
    }

    #[::core::prelude::v1::test]
    fn visible_pair_remount() {
        use gpui_kit::test::TestWindowExt;

        let dir = tempfile::tempdir().unwrap();
        let state = fixture(dir.path());
        // Distinguish the selected chat from the default by its visible second row.
        ChatSessionStore::new(dir.path().into()).save(serde_json::json!({
            "id":"pair-chat", "title":"pair-chat", "agentId":"catty", "createdAt":1, "updatedAt":1,
            "scope":{"type":"workspace", "targetId":"pair"},
            "messages":[
                {"id":"q", "role":"user", "content":"question", "timestamp":1},
                {"id":"a", "role":"assistant", "content":"answer", "timestamp":1}
            ]
        }), None).unwrap();
        let mut app = TestAppContext::single();
        app.update(|cx| {
            gpui_kit::init(cx);
            netcatty_ui::init_markdown_editor(cx);
            crate::tokio_bridge::TokioRuntime::init(cx);
        });
        let mut peer = app.clone();
        let (_, a) = app.add_window_view(|_, _| Host(state.clone(), true));
        let (host, b) = peer.add_window_view(|_, _| Host(state.clone(), true));
        let check = |ui: &mut VisualTestContext, rows: usize| {
            ui.update(|w, cx| w.render_frame(cx));
            assert_eq!(ui.debug_bounds("ai-empty-hint").is_some(), rows == 0);
            assert_eq!(ui.debug_bounds("ai-message-row-0").is_some(), rows >= 1);
            assert_eq!(ui.debug_bounds("ai-message-row-1").is_some(), rows >= 2);
        };
        let select = |ui: &mut VisualTestContext| ui.update(|w, cx| {
            open(w.window_handle().window_id(), &state, "pair-chat", cx);
            cx.refresh_windows();
        });
        let mount = |ui: &mut VisualTestContext, visible| ui.update(|w, cx| {
            host.update(cx, |h, cx| {
                h.1 = visible;
                cx.notify();
            });
            w.render_frame(cx);
        });

        check(a, 1);
        check(b, 1);
        select(a);
        check(a, 2);
        check(b, 2);
        mount(b, false);
        // Exercise the actual header callback both with a saved session
        // and with a blank composer, including input focus and remount.
        for _ in 0..2 {
            let at = a.debug_bounds("ai-header-new-chat").unwrap().center();
            a.simulate_mouse_move(at, None, Default::default());
            a.simulate_mouse_down(at, MouseButton::Left, Default::default());
            a.simulate_mouse_up(at, MouseButton::Left, Default::default());
            a.run_until_parked();
            check(a, 0);
        }
        assert!(b.debug_bounds("ai-message-row-0").is_none());
        assert!(b.debug_bounds("ai-empty-hint").is_none());
        mount(b, true);
        check(b, 0);
        select(a);
        check(a, 2);
        check(b, 2);
    }

    #[::core::prelude::v1::test]
    pub(super) fn publishing_a_reply_preserves_the_previous_snapshot_and_restores_the_selected_panel() {
        let dir = tempfile::tempdir().unwrap();
        let state = fixture(dir.path());
        let load = || {
            let mut p = LiveAiPanelRuntime {
                scope: state.history_scope(),
                settings_dir: state.settings_dir.clone(),
                history_store: Some(ChatSessionStore::new(dir.path().into())),
                ..Default::default()
            };
            p.hydrate();
            restore(&mut p);
            p
        };
        let mut panel = load();
        assert_eq!(panel.active_session_id.as_deref(), Some("newer"));
        panel.select_session("older");
        assert_eq!(load().reply.messages[0].content, "older");
        let previous = panel.sessions.clone();
        let mut next = panel.reply.messages[0].clone();
        next.id = "follow-up".into();
        next.content = "second turn".into();
        panel.reply.messages.push(next);
        assert!(panel.sync_active_session_snapshot(AiAgentKind::Catty));
        assert!(!Arc::ptr_eq(&previous, &panel.sessions));
        assert_eq!(previous.iter().find(|s| s.id == "older").unwrap().open_messages().len(), 1);
        let reopened = load();
        assert_eq!(reopened.active_session_id.as_deref(), Some("older"));
        assert_eq!(reopened.reply.messages[1].content, "second turn");
        assert_eq!(reopened.sessions.iter().find(|s| s.id == "newer").unwrap().open_messages().len(), 1);
    }

    #[::core::prelude::v1::test]
    fn workspace_handoff_and_close_only_remove_owned_active_pointers() {
        let dir = tempfile::tempdir().unwrap();
        let state = fixture(dir.path());
        let read = || SettingsRuntime::open_in_dir(dir.path().into()).unwrap().local_ui::<ActiveMap>(ACTIVE_MAP).unwrap();
        pointers(&state, |map| {
            for key in ["workspace:pair", "terminal:left", "terminal:right"] {
                map.insert(key.into(), Some("older".into()));
            }
            map.insert("terminal:other".into(), Some("newer".into()));
        });
        let remaining = ChatScope::from_tab("right");
        handoff_pointers(&state, &state.chat_scope, &remaining, Some("older"));
        let map = read();
        assert!(!map.contains_key("workspace:pair"));
        assert_eq!(map["terminal:left"], None);
        assert_eq!(map["terminal:right"].as_deref(), Some("older"));
        remove_closed_scope(&state, &remaining);
        let map = read();
        assert!(!map.contains_key("terminal:right"));
        assert_eq!(map["terminal:other"].as_deref(), Some("newer"));
    }

    #[::core::prelude::v1::test]
    fn forgetting_a_chat_cancels_foreground_and_parked_work_in_matching_panels_only() {
        let dir = tempfile::tempdir().unwrap();
        let state = fixture(dir.path());
        let other = tempfile::tempdir().unwrap();
        let unrelated = fixture(other.path());
        let mut app = TestAppContext::single();
        app.update(|cx| {
            gpui_kit::init(cx);
            netcatty_ui::init_markdown_editor(cx);
        });
        let window = app.add_empty_window();
        window.update(|w, cx| {
            let owner = w.window_handle().window_id();
            let (front, _) = ensure_ai_runtime(owner, &state, cx);
            let (control, _) = ensure_ai_runtime(owner, &unrelated, cx);
            let mut second = state.clone();
            second.terminal_scope = "left".into();
            let (back, _) = ensure_ai_runtime(owner, &second, cx);
            let tokens = [(); 5].map(|_| CancellationToken::new());
            for (panel, i) in [(&front, 0), (&back, 2)] {
                let mut panel = panel.lock();
                panel.select_session("newer");
                panel.reply.cancel = Some(tokens[i].clone());
                panel.reply.stop_jobs = Some(tokens[i + 1].clone());
            }
            back.lock().select_session("older");
            assert!(back.lock().background_replies.contains_key("newer"));
            control.lock().reply.cancel = Some(tokens[4].clone());
            ChatSessionStore::new(dir.path().into()).delete("newer").unwrap();
            forget(&state, &["newer".into()], cx);
            assert!(tokens[..4].iter().all(CancellationToken::is_cancelled));
            assert!(!tokens[4].is_cancelled());
            assert!(front.lock().active_session_id.is_none());
            assert!(front.lock().reply.messages.is_empty());
            assert!(back.lock().background_replies.is_empty());
            assert_eq!(back.lock().active_session_id.as_deref(), Some("older"));
            assert_eq!(control.lock().active_session_id.as_deref(), Some("newer"));
            let settings = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
            let selected = selected_scopes(&settings);
            assert!(!selected.contains_key("workspace:pair"));
            assert_eq!(selected["terminal:left"], "older");

            // Closing the control workspace must now cancel its own work, without deleting history.
            release_workspace(owner, &unrelated, &unrelated.chat_scope, cx);
            assert!(tokens[4].is_cancelled());
            assert!(panels(&unrelated, cx).is_empty());
            assert_eq!(panels(&state, cx).len(), 2);
            let settings = SettingsRuntime::open_in_dir(other.path().into()).unwrap();
            assert!(selected_scopes(&settings).is_empty());
            assert_eq!(ChatSessionStore::new(other.path().into()).read().unwrap().len(), 2);
        });
    }
}
