//! A scope can show several chats. None is the unsent new-chat draft.
use super::*;
pub(super) type DraftKey = (String, Option<String>);
pub(super) type Stamp = (DraftKey, u64);

pub(super) struct ParkedDraft {
    files: Vec<ChatFile>,
    pub(super) skills: Vec<netcatty_chat_ui::ai::AiSelectedSkillChip>,
    generation: u64,
}

pub(super) fn selected_slugs(row: &serde_json::Value) -> Vec<String> {
    row["selectedUserSkillSlugs"].as_array().into_iter().flatten()
        .filter_map(serde_json::Value::as_str).map(str::to_owned).collect()
}

impl LiveAiPanelRuntime {
    pub(super) fn blank_draft_busy(&self, window: gpui_kit::WindowId, key: &str, cx: &App) -> bool {
        let Some(draft) = self.parked_drafts.get(&(self.scope.id(), None)) else {
            return false;
        };
        !draft.files.is_empty()
            || !draft.skills.is_empty()
            || !UiInputRegistry::value(window, &format!("{key}.draft.{}", draft.generation), cx).is_empty()
    }

    pub(super) fn invalidate_draft(&mut self) {
        self.next_draft_generation += 1;
        self.draft_generation = self.next_draft_generation;
    }
    pub(super) fn draft_stamp(&self) -> Stamp {
        ((self.scope.id(), self.draft_chat.clone()), self.draft_generation)
    }
    pub(super) fn owns_draft(&self, stamp: &Stamp) -> bool {
        self.active_session_id == self.draft_chat && self.draft_stamp() == *stamp
    }
    pub(super) fn files_for_draft(&mut self, stamp: &Stamp) -> Option<&mut Vec<ChatFile>> {
        if self.draft_stamp().0 == stamp.0 {
            return (self.draft_generation == stamp.1).then_some(&mut self.draft_files);
        }
        self.parked_drafts
            .get_mut(&stamp.0)
            .filter(|draft| draft.generation == stamp.1)
            .map(|draft| &mut draft.files)
    }

    fn park_draft(&mut self, input_owner: gpui_kit::WindowId, owner: Option<u64>, cx: &mut App) {
        let key = self.scope.composer_key(owner);
        let generation = self.draft_generation;
        UiInputRegistry::move_textarea(input_owner, &key, &format!("{key}.draft.{generation}"), cx);
        self.parked_drafts.insert(
            (self.scope.id(), self.draft_chat.take()),
            ParkedDraft {
                files: std::mem::take(&mut self.draft_files),
                skills: std::mem::take(&mut self.selected_user_skills),
                generation,
            },
        );
        self.close_popovers();
    }

    fn restore_draft(&mut self, input_owner: gpui_kit::WindowId, owner: Option<u64>, cx: &mut App) {
        self.draft_chat.clone_from(&self.active_session_id);
        if let Some(ParkedDraft { files, skills, generation }) = self.parked_drafts.remove(&self.draft_stamp().0) {
            let key = self.scope.composer_key(owner);
            UiInputRegistry::move_textarea(input_owner, &format!("{key}.draft.{generation}"), &key, cx);
            self.draft_files = files;
            self.selected_user_skills = skills;
            self.draft_generation = generation;
        } else {
            self.invalidate_draft();
        }
        let key = self.scope.composer_key(owner);
        self.mention.sync_text(&UiInputRegistry::value(input_owner, &key, cx));
    }

    pub(super) fn forget_drafts(&mut self, ids: &[String], cx: &mut App) {
        let Some((window, owner)) = self.draft_owner else { return };
        if self.draft_chat.as_ref().is_some_and(|id| ids.contains(id)) {
            self.park_draft(window, owner, cx);
            self.restore_draft(window, owner, cx);
        }
        self.parked_drafts.retain(|(scope, chat), draft| {
            let generation = draft.generation;
            if chat.as_ref().is_some_and(|id| ids.contains(id)) {
                let key = self.scope.composer_key_for(owner, scope);
                UiInputRegistry::remove_textarea(window, &format!("{key}.draft.{generation}"), cx);
                return false;
            }
            true
        });
    }

    pub(super) fn update_visible_scope(&mut self, input_owner: gpui_kit::WindowId, state: &AiChatPanelState, cx: &mut App) {
        if self.scope.kind() == "terminal" {
            if let Some(target) = self.scope.target.clone() {
                if let Some(chat) = self.active_session_id.clone() {
                    self.terminal_chat_selections.insert(target, chat);
                } else {
                    self.terminal_chat_selections.remove(&target);
                }
            }
        }
        let next = state.history_scope();
        let switched = self.scope.kind() != next.kind() || self.scope.target != next.target;
        // Match the memo's exact target identity even when the enclosing
        // terminal PanelKey has not changed (workspace member/focus changes).
        if switched || self.scope.host_ids != next.host_ids
            || self.scope.members != next.members || self.scope.focused_member != next.focused_member
            || self.scope.plugin_owner != next.plugin_owner
        {
            self.revoke_successful_summary();
        }
        let owner = state.read_tools.as_ref().map(|b| b.1);
        self.draft_owner = Some((input_owner, owner));
        if switched {
            self.park_draft(input_owner, owner, cx);
            if self.scope.kind() == "workspace" && next.kind() == "terminal" {
                self.handoff_workspace(&next, state);
            }
            let dead: Vec<_> = self
                .parked_drafts
                .keys()
                .filter(|(id, _)| !next.has_live_draft_scope(id))
                .cloned()
                .collect();
            for (id, chat) in dead {
                self.parked_drafts.remove(&(id.clone(), chat));
                let key = next.composer_key_for(owner, &id);
                UiInputRegistry::remove_textarea(input_owner, &key, cx);
                UiInputRegistry::remove_prefix(input_owner, &format!("{key}."), cx);
            }
        }
        if !switched && next.kind() == "workspace" && self.scope.members != next.members {
            let departed: Vec<_> = self
                .scope
                .members
                .iter()
                .filter(|s| !next.members.contains(s))
                .cloned()
                .collect();
            if !departed.is_empty() {
                self.retarget_departed(&next, &departed, state);
                for member in departed {
                    let id = format!("terminal:{member}");
                    self.parked_drafts.retain(|(scope, _), _| scope != &id);
                    let key = next.composer_key_for(state.read_tools.as_ref().map(|b| b.1), &id);
                    UiInputRegistry::remove_textarea(input_owner, &key, cx);
                    UiInputRegistry::remove_prefix(input_owner, &format!("{key}."), cx);
                }
            }
        }
        self.scope = next;
        if switched && self.scope.kind() == "workspace" {
            global_manager::refresh_pointers(self);
            let chosen = self
                .scope
                .initial_chat(&self.sessions, &self.manager.saved_active)
                .map(|s| s.id.clone());
            if let Some(id) = chosen {
                self.select_session(&id);
                global_manager::remember(self);
            }
        }
        if switched || self.draft_chat != self.active_session_id {
            if !switched {
                self.park_draft(input_owner, owner, cx);
            }
            self.restore_draft(input_owner, owner, cx);
        }
        let active = &self.scope;
        let live = active.members.clone();
        let target = active.target.clone();
        self.terminal_chat_selections
            .retain(|id, _| target.as_ref() == Some(id) || live.contains(id));
    }
}
impl LiveAiPanelRuntime {
    fn retarget_departed(
        &mut self,
        next: &ChatScope,
        departed: &[String],
        state: &AiChatPanelState,
    ) {
        // The shell distinguishes a last closed member from a still-live detached one.
        if next.members.is_empty() {
            return;
        }
        let Some(active) = self.active_session_id.as_deref() else {
            return;
        };
        global_manager::clear_departed_pointers(state, departed, active);
        let target = next
            .focused_member
            .as_ref()
            .filter(|s| next.members.contains(s))
            .or_else(|| {
                let mut best = None;
                let mut newest = 0;
                for member in &next.members {
                    let time = self
                        .sessions
                        .iter()
                        .filter(|s| {
                            s.source.as_ref().is_some_and(|r| {
                                r["scope"]["type"] == "terminal"
                                    && r["scope"]["targetId"] == *member
                            })
                        })
                        .map(|s| s.updated_at)
                        .max()
                        .unwrap_or(0);
                    if time > newest {
                        newest = time;
                        best = Some(member);
                    }
                }
                best
            });
        let (Some(target), Some(store)) = (target, self.history_store.as_ref()) else {
            return;
        };
        match store.retarget_departed_member(active, &next.members, target) {
            Ok(Some(time)) => {
                if let Some(chat) = Arc::make_mut(&mut self.sessions).iter_mut().find(|s| s.id == active) {
                    chat.updated_at = time;
                    if let Some(row) = chat.source.as_mut().map(Arc::make_mut) {
                        row["scope"]["targetId"] = target.as_str().into();
                        row["updatedAt"] = time.into();
                    }
                }
            }
            Ok(None) => {}
            Err(e) => {
                crate::chrome::overlays::toast_error(e.to_string(), None);
            }
        }
    }
    pub(super) fn handoff_workspace(&mut self, next: &ChatScope, state: &AiChatPanelState) {
        let Some(survivor) = next.target.as_deref() else {
            return;
        };
        let active = self.active_session_id.as_deref();
        if let Some(store) = &self.history_store {
            match store.handoff_workspace(&self.scope.tab, survivor, active) {
                Ok((time, changed)) => {
                    for chat in Arc::make_mut(&mut self.sessions).iter_mut()
                        .filter(|chat| changed.contains(&chat.id))
                    {
                        chat.updated_at = time;
                        if let Some(record) = chat.source.as_mut().map(Arc::make_mut) {
                            record["scope"]["type"] = "terminal".into();
                            record["scope"]["targetId"] = survivor.into();
                            record["updatedAt"] = time.into();
                        }
                    }
                }
                Err(e) => {
                    crate::chrome::overlays::toast_error(e.to_string(), None);
                    return;
                }
            }
        }
        global_manager::handoff_pointers(state, &self.scope, next, active);
        if let Some(id) = active {
            self.terminal_chat_selections
                .insert(survivor.into(), id.into());
        }
    }
}

#[cfg(all(test, feature = "ui-tests"))]
#[::core::prelude::v1::test]
#[ignore = "run alone: installs a process-wide transport limit"]
fn restricted_ollama_conflict_and_late_reply() {
    use gpui_kit::test::TestWindowExt;
    use netcatty_transport::ai::ollama_test::{install, FILES, PROMPT};
    use serde_json::{Value, json};
    struct Panel(AiChatPanelState);
    impl Render for Panel {
        fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            render_ai_chat_panel(&NetcattyTokens::midnight(), &self.0, "", Rc::new(|_,_,_| {}), w, cx)
        }
    }
    let live = std::env::var("NETCATTY_OLLAMA_TEST").as_deref() == Ok("live");
    let gate = install(live);
    let root = tempfile::tempdir().unwrap();
    let state = AiChatPanelState { terminal_scope: "fixture".into(), vault_dir: Some(root.path().into()), ..Default::default() };
    let store = ChatSessionStore::new(root.path().into());
    let mut row = json!({"id":"A","title":"fixture","agentId":"catty","updatedAt":1,
        "scope":state.history_scope().record(),"messages":[{"role":"user","id":"one","timestamp":1,"content":"seed"}]});
    store.save(row.clone(), None).unwrap();
    let mut app = TestAppContext::single();
    app.update(|cx| {
        gpui_kit::init(cx);
        netcatty_ui::init_markdown_editor(cx);
        crate::tokio_bridge::TokioRuntime::init(cx);
    });
    let (_view, ui) = app.add_window_view(|_, _| Panel(state.clone()));
    let panel = ui.update(|w,cx| ensure_ai_runtime(w.window_handle().window_id(), &state, cx).0);
    let mut key = String::from("fixture");
    if live {
        key.clear();
        std::io::stdin().read_line(&mut key).unwrap();
        assert!(!key.trim().is_empty());
    }
    {
        let mut p = panel.lock();
        p.providers = parse_configured_providers(&[json!({"id":"fixture","providerId":"ollama",
            "enabled":true,"baseURL":"https://ollama.com/v1","apiKey":key.trim()})]);
        p.selected_provider_id = Some("fixture".into());
        p.selected_model_id = netcatty_transport::ai::ollama_test::MODEL.into();
        p.max_iterations = 1;
        p.response_idle_secs = 45;
        p.select_session("A");
    }
    let input = composer_input_key(&state, "fixture");
    let draft = "保留草稿\nmaple-927";
    ui.update(|w,cx| {
        w.render_frame(cx);
        UiInputRegistry::focus(&input,w,cx);
        w.input(draft,cx);
    });
    let original = row.clone();
    row["messages"][0]["content"] = "other".into();
    store.save(row.clone(), Some(&original)).unwrap();
    let send = |ui: &mut VisualTestContext| {
        ui.update(|w,cx| w.render_frame(cx));
        let at = ui.debug_bounds("ai-send").unwrap().center();
        ui.simulate_mouse_move(at, None, Default::default());
        ui.simulate_mouse_down(at, MouseButton::Left, Default::default());
        ui.simulate_mouse_up(at, MouseButton::Left, Default::default());
    };
    send(ui);
    ui.run_until_parked();
    assert!(panel.lock().keep_composer);
    assert_eq!(ui.update(|w,cx| UiInputRegistry::value(w.window_handle().window_id(), &input,cx)), draft);
    assert_eq!(store.read().unwrap(), [row.clone()]);
    let backup = || {
        let note = panel.lock().panel_command_note.clone().unwrap();
        let path = note.split_once("Local copy: ").unwrap().1;
        let [copy]: [Value; 1] = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        copy
    };
    assert_eq!(backup()["messages"][1]["content"], draft);
    if live {
        panel.lock().show_blank_chat(AiAgentKind::Catty);
        let path = root.path().join(FILES[0]);
        std::fs::write(&path, &FILES[0][..6]).unwrap();
        ui.update(|w,cx| {
            w.render_frame(cx);
            attachments::add_paths(panel.clone(), vec![path], cx);
            UiInputRegistry::set_value(&input, PROMPT, w,cx);
            UiInputRegistry::focus(&input,w,cx);
        });
        gate.arm(0);
        send(ui);
        assert!(panel.lock().is_streaming());
        let id = panel.lock().active_session_id.clone().unwrap();
        assert_ne!(id, "A");
        assert!(store.read().unwrap().iter().any(|r| r["id"] == id));
        store.delete(&id).unwrap();
        let start = std::time::Instant::now();
        while panel.lock().is_streaming() {
            ui.run_until_parked();
            assert!(start.elapsed().as_secs() < 50);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        gate.verify(0);
        let tail = panel.lock().reply.messages.last().unwrap().content.clone();
        assert!(tail.trim() == FILES[0]);
        let copy = backup();
        assert_ne!(copy["id"], id);
        assert_eq!(copy["messages"][0]["content"], PROMPT);
        assert_eq!(copy["messages"][1]["content"], tail);
        assert_eq!(ChatSessionStore::new(root.path().into()).read().unwrap(), [row]);
    }
    app.quit();
}

#[cfg(all(test, feature = "ui-tests"))]
#[::core::prelude::v1::test]
#[ignore = "run alone: installs a process-wide transport limit"]
fn restricted_ollama_draft_delivery() {
    use netcatty_transport::ai::ollama_test::{install, FILES, PROMPT};
    let live = std::env::var("NETCATTY_OLLAMA_TEST").as_deref() == Ok("live");
    let gate = install(live);
    let mut key = String::from("fixture");
    if live {
        key.clear();
        std::io::stdin().read_line(&mut key).unwrap();
        assert!(!key.trim().is_empty());
    }
    let root = tempfile::tempdir().unwrap();
    let mut app = TestAppContext::single();
    app.update(|cx| {
        gpui_kit::init(cx);
        netcatty_ui::init_markdown_editor(cx);
        crate::tokio_bridge::TokioRuntime::init(cx);
    });
    let window = app.add_empty_window();
    let state = AiChatPanelState { terminal_scope: "fixture".into(), ..Default::default() };
    let (panel, service) = window.update(|w, cx| ensure_ai_runtime(w.window_handle().window_id(), &state, cx));
    {
        let mut p = panel.lock();
        p.providers = parse_configured_providers(&[serde_json::json!({
            "id":"fixture", "providerId":"ollama", "enabled":true,
            "baseURL":"https://ollama.com/v1", "apiKey":key.trim()
        })]);
        p.selected_provider_id = Some("fixture".into());
        p.selected_model_id = netcatty_transport::ai::ollama_test::MODEL.into();
        p.max_iterations = 1;
        p.response_idle_secs = 45;
        for id in ["A", "B"] {
            Arc::make_mut(&mut p.sessions).push(LiveChatSession {
                deferred: false,
                id: id.into(), title: id.into(), agent: AiAgentKind::Catty, updated_at: 1,
                source: None, stored: None, live_summary_digest: None, messages: Vec::new(),
            });
        }
    }
    let select = |window: &mut gpui_kit::VisualTestContext, id: &str| window.update(|w, cx| {
        let mut p = panel.lock();
        p.select_session(id);
        p.update_visible_scope(w.window_handle().window_id(), &state, cx);
        assert!(p.active_session_id.as_deref() == Some(id));
    });
    let paths = FILES.map(|name| {
        let path = root.path().join(name);
        std::fs::write(&path, &name[..6]).unwrap();
        path
    });
    select(window, "A");
    window.update(|w, cx| attachments::pick_files(panel.clone(), false, w, cx));
    select(window, "B");
    window.update(|_, cx| attachments::add_paths(panel.clone(), vec![paths[1].clone()], cx));
    window.cx.simulate_path_prompt_response(|_| Some(vec![paths[0].clone()]));
    window.run_until_parked();
    for (turn, id) in ["A", "B"].into_iter().enumerate() {
        select(window, id);
        if turn == 1 {
            window.update(|_, cx| global_manager::forget(&state, &["A".into()], cx));
            window.cx.simulate_path_prompt_response(|_| Some(vec![paths[0].clone()]));
            window.run_until_parked();
        }
        let stamp = panel.lock().draft_stamp();
        gate.arm(turn);
        window.update(|_, cx| submit_prompt_or_command(PROMPT, &[], Some(&stamp), AiAgentKind::Catty,
            AiPermissionMode::Observer, "", None, None, "fixture", panel.clone(), service.clone(), cx));
        let start = std::time::Instant::now();
        while panel.lock().is_streaming() {
            window.run_until_parked();
            assert!(start.elapsed().as_secs() < 50);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        gate.verify(turn);
        if live {
            let matched = panel.lock().reply.messages.last().is_some_and(|m| m.content.trim() == FILES[turn]);
            eprintln!("turn={} model_match={matched}", turn + 1);
            assert!(matched);
        }
        if turn == 0 {
            window.update(|w, cx| attachments::pick_files(panel.clone(), false, w, cx));
        }
    }
    app.quit();
}

#[cfg(all(test, feature = "ui-tests"))]
#[::core::prelude::v1::test]
fn late_picker_follows_chat_until_cancel_or_deletion() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("A.txt");
    std::fs::write(&file, b"only A").unwrap();
    let mut app = TestAppContext::single();
    app.update(|cx| {
        gpui_kit::init(cx);
        netcatty_ui::init_markdown_editor(cx);
    });
    let window = app.add_empty_window();
    let state = AiChatPanelState { terminal_scope: "local".into(), settings_dir: Some(dir.path().into()), ..Default::default() };
    let key = composer_input_key(&state, "local");
    let panel = window.update(|w, cx| ensure_ai_runtime(w.window_handle().window_id(), &state, cx).0);
    let select = |window: &mut gpui_kit::VisualTestContext, id: &str| window.update(|w, cx| {
        let owner = w.window_handle().window_id();
        let mut p = panel.lock();
        p.active_session_id = Some(id.into());
        p.update_visible_scope(owner, &state, cx);
        UiInputRegistry::ensure_textarea(&key, id, "", w, cx);
        assert_eq!(UiInputRegistry::value(owner, &key, cx), id);
        p.draft_stamp()
    });
    let a = select(window, "A");
    for action in ["cancel", "return", "delete"] {
        window.update(|w, cx| attachments::pick_files(panel.clone(), false, w, cx));
        select(window, "B");
        if action == "delete" {
            window.update(|_, cx| global_manager::forget(&state, &["A".into()], cx));
        }
        window.cx.simulate_path_prompt_response(|_| (action != "cancel").then(|| vec![file.clone()]));
        window.run_until_parked();
        assert!(panel.lock().draft_files.is_empty());
        select(window, "B");
        if action == "delete" {
            assert!(panel.lock().files_for_draft(&a).is_none(), "deleted draft still accepts files");
        } else {
            assert_eq!(select(window, "A"), a);
            let p = panel.lock();
            assert_eq!(p.draft_files.len(), usize::from(action == "return"));
            if action == "return" {
                assert_eq!(p.draft_files[0].file.base64_data, "b25seSBB");
            }
        }
    }
    let b = select(window, "B");
    window.update(|w, cx| {
        attachments::pick_files(panel.clone(), false, w, cx);
        global_manager::forget(&state, &["B".into()], cx);
        assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), &key, cx), "");
    });
    window.cx.simulate_path_prompt_response(|_| Some(vec![file]));
    window.run_until_parked();
    assert!(panel.lock().files_for_draft(&b).is_none());
    assert!(panel.lock().draft_files.is_empty());
    app.quit();
}

#[cfg(all(test, feature = "ui-tests"))]
#[::core::prelude::v1::test]
fn same_terminal_drafts_restore_the_editor_and_route_late_files_to_their_chat() {
    let mut app = TestAppContext::single();
    app.update(|cx| {
        gpui_kit::init(cx);
        netcatty_ui::init_markdown_editor(cx);
    });
    let window = app.add_empty_window();
    window.update(|w, cx| {
        let owner = w.window_handle().window_id();
        let state = AiChatPanelState { terminal_scope: "local".into(), ..Default::default() };
        let key = composer_input_key(&state, "local");
        let mut panel = LiveAiPanelRuntime { scope: state.history_scope(), ..Default::default() };
        panel.active_session_id = Some("A".into());
        panel.update_visible_scope(owner, &state, cx);
        UiInputRegistry::ensure_textarea(&key, "A\nonly", "", w, cx);
        let stamp = panel.draft_stamp();
        let a = ChatFile::terminal_selection("A only").unwrap();
        let id = a.id;
        panel.draft_files.push(a);
        panel.add_selected_user_skill(netcatty_chat_ui::ai::AiSelectedSkillChip {
            id:"skill:only-a".into(),slug:"only-a".into(),name:"Only A".into(),description:"Check A".into(),
        });

        panel.active_session_id = Some("B".into());
        assert!(!panel.owns_draft(&stamp));
        panel.update_visible_scope(owner, &state, cx);
        assert!(panel.selected_user_skills.is_empty());
        UiInputRegistry::ensure_textarea(&key, "B only", "", w, cx);
        assert_eq!(UiInputRegistry::value(owner, &key, cx), "B only");
        panel.files_for_draft(&stamp).unwrap().push(ChatFile::terminal_selection("late").unwrap());
        assert!(panel.draft_files.is_empty());
        panel.active_session_id = None;
        panel.update_visible_scope(owner, &state, cx);
        assert_eq!(UiInputRegistry::value(owner, &key, cx), "");
        panel.active_session_id = Some("A".into());
        panel.update_visible_scope(owner, &state, cx);
        assert_eq!(UiInputRegistry::value(owner, &key, cx), "A\nonly");
        assert_eq!(panel.selected_user_skills[0].slug.as_ref(), "only-a");
        assert_eq!(panel.draft_files.len(), 2);
        assert_eq!(panel.draft_files[0].id, id);
        panel.invalidate_draft();
        assert!(panel.files_for_draft(&stamp).is_none());
        panel.active_session_id = Some("B".into());
        panel.update_visible_scope(owner, &state, cx);
        assert_eq!(UiInputRegistry::value(owner, &key, cx), "B only");
        assert!(panel.draft_files.is_empty());
    });
}

#[cfg(all(test, feature = "ui-tests"))]
#[::core::prelude::v1::test]
#[ignore = "run alone: installs a process-wide transport limit"]
fn restricted_ollama_terminal_drafts_and_restart() {
    use netcatty_transport::ai::ollama_test::{FILES, PROMPT, install};
    use std::process::{Command, Stdio};

    let temp = tempfile::tempdir().unwrap();
    let restart = std::env::var_os("NETCATTY_DRAFT_REOPEN");
    let root = restart.as_deref().map(std::path::Path::new).unwrap_or(temp.path());
    let live = std::env::var("NETCATTY_OLLAMA_TEST").as_deref() == Ok("live");
    let gate = install(live && restart.is_none());
    let mut app = TestAppContext::single();
    app.update(|cx| {
        gpui_kit::init(cx);
        netcatty_ui::init_markdown_editor(cx);
        crate::tokio_bridge::TokioRuntime::init(cx);
    });
    use gpui_kit::test::TestWindowExt;
    struct Terminal(AiChatPanelState);
    impl Render for Terminal {
        fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            sync_visible_panel(&self.0, true, w, cx);
            render_ai_chat_panel(&NetcattyTokens::midnight(), &self.0, "", Rc::new(|_, _, _| {}), w, cx)
        }
    }
    let states = ["left", "right"].map(|id| AiChatPanelState {
        terminal_scope: id.into(), vault_dir: Some(root.into()), ..Default::default()
    });
    let (view, ui) = app.add_window_view(|_, _| Terminal(states[0].clone()));
    let select = |ui: &mut VisualTestContext, i: usize| ui.update(|w, cx| {
        let state = &states[i];
        let owner = w.window_handle().window_id();
        view.update(cx, |view, cx| {
            view.0 = state.clone();
            cx.notify();
        });
        w.render_frame(cx);
        let (panel, service) = ensure_ai_runtime(owner, state, cx);
        let input = composer_input_key(state, &state.terminal_scope);
        (panel, service, UiInputRegistry::value(owner, &input, cx))
    });
    let edit = |ui: &mut VisualTestContext, i: usize, text: &str| ui.update(|w, cx| {
        let input = composer_input_key(&states[i], &states[i].terminal_scope);
        UiInputRegistry::set_value(&input, text, w, cx);
    });
    let drafts = ["左侧\ncedar", "右侧\nlinen"];
    let bytes = ["QS1jZWRh", "Qi1saW5l"];
    let store = ChatSessionStore::new(root.into());
    if restart.is_some() {
        let rows = store.read().unwrap();
        assert_eq!(rows.len(), 2);
        for i in [1, 0] {
            let (panel, _, text) = select(ui, i);
            assert!(text.is_empty() && panel.lock().draft_files.is_empty());
            let row = rows.iter().find(|r| r["scope"]["targetId"] == states[i].terminal_scope).unwrap();
            panel.lock().select_session(row["id"].as_str().unwrap());
            assert!(select(ui, i).2.is_empty());
            let p = panel.lock();
            assert!(p.draft_files.is_empty());
            let messages = &p.reply.messages;
            assert_eq!(messages[0].content, PROMPT);
            assert_eq!(messages[0].files.len(), 1);
            assert_eq!(messages[0].files[0].file.base64_data, bytes[i]);
            assert_eq!(messages[0].files[0].file.filename, FILES[i]);
            if live { assert!(messages[1].content.trim() == FILES[i]); }
        }
        app.quit();
        std::fs::write(root.join("reopened"), b"ok").unwrap();
        return;
    }
    let mut key = String::from("fixture");
    if live {
        key.clear();
        std::io::stdin().read_line(&mut key).unwrap();
        assert!(!key.trim().is_empty());
    }
    let paths = FILES.map(|name| {
        let path = root.join(name);
        std::fs::write(&path, &name[..6]).unwrap();
        path
    });
    let (left, _, _) = select(ui, 0);
    edit(ui, 0, drafts[0]);
    ui.update(|w, cx| attachments::pick_files(left.clone(), false, w, cx));
    let (right, _, text) = select(ui, 1);
    assert!(text.is_empty());
    edit(ui, 1, drafts[1]);
    ui.update(|_, cx| attachments::add_paths(right.clone(), vec![paths[1].clone()], cx));
    ui.cx.simulate_path_prompt_response(|_| Some(vec![paths[0].clone()]));
    ui.run_until_parked();
    for path in &paths { std::fs::remove_file(path).unwrap(); }
    for i in [1, 0, 1] {
        let (panel, _, text) = select(ui, i);
        assert_eq!(text, drafts[i]);
        let p = panel.lock();
        assert_eq!(p.draft_files.len(), 1);
        assert_eq!(p.draft_files[0].file.base64_data, bytes[i]);
    }
    for i in 0..2 {
        let (panel, service, _) = select(ui, i);
        edit(ui, i, PROMPT);
        let text = select(ui, i).2;
        let stamp = {
            let mut p = panel.lock();
            p.providers = parse_configured_providers(&[serde_json::json!({
                "id":"fixture","providerId":"ollama","enabled":true,
                "baseURL":"https://ollama.com/v1","apiKey":key.trim()
            })]);
            p.selected_provider_id = Some("fixture".into());
            p.selected_model_id = netcatty_transport::ai::ollama_test::MODEL.into();
            p.max_iterations = 1;
            p.response_idle_secs = 45;
            p.draft_stamp()
        };
        gate.arm(i);
        ui.update(|_, cx| submit_prompt_or_command(&text, &[], Some(&stamp), AiAgentKind::Catty,
            AiPermissionMode::Observer, "", None, None, &states[i].terminal_scope, panel.clone(), service, cx));
        let start = std::time::Instant::now();
        while panel.lock().is_streaming() {
            ui.run_until_parked();
            assert!(start.elapsed().as_secs() < 50);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        gate.verify(i);
        assert!(panel.lock().draft_files.is_empty());
        edit(ui, i, drafts[i]);
        panel.lock().draft_files.push(ChatFile::terminal_selection(drafts[i]).unwrap());
    }
    app.quit();
    assert!(Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "restricted_ollama_terminal_drafts_and_restart", "--nocapture"])
        .env("NETCATTY_DRAFT_REOPEN", root).stdin(Stdio::null()).status().unwrap().success());
    assert!(root.join("reopened").exists());
}

#[cfg(all(test, unix, feature = "ui-tests"))]
#[::core::prelude::v1::test]
fn external_privacy_rejects_direct_attachments_and_keeps_draft() {
    use netcatty_domain::ai_privacy::AiPrivacyConfig;
    use serde_json::{Value, json};
    const CHILD: &str = "NETCATTY_PRIVACY_DRAFT_FIXTURE";
    if std::env::var_os(CHILD).is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                std::thread::current().name().unwrap(),
                "--nocapture",
            ])
            .env(CHILD, "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut settings = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    settings
        .update_local_ui("netcatty_ai_privacy_v1", |p: &mut AiPrivacyConfig| {
            p.enabled = true
        })
        .unwrap();
    settings.update_local_ui("netcatty_ai_external_agents_v1", |v:&mut Value| {
        *v=json!([{"id":"claude","enabled":true,"sdkBackend":"claude","command":"/usr/bin/false"}]);
    }).unwrap();
    let mut app = TestAppContext::single();
    app.update(|cx| {
        gpui_kit::init(cx);
        netcatty_ui::init_markdown_editor(cx);
        crate::tokio_bridge::TokioRuntime::init(cx);
    });
    let window = app.add_empty_window();
    let state = AiChatPanelState {
        terminal_scope: "fixture".into(),
        ..Default::default()
    };
    let (panel, service) =
        window.update(|w, cx| ensure_ai_runtime(w.window_handle().window_id(), &state, cx));
    window.update(|_,cx|{
    let stamp = {
        let mut p=panel.lock();
        p.settings_dir=Some(dir.path().into());
        p.selected_agent_id=Some("claude".into());
        p.draft_files.push(ChatFile::from_record(&json!({"filename":"local.md","mediaType":"text/markdown","base64Data":"IyBEcmFmdAo="})).unwrap());
        p.refresh_providers_from_settings();
        assert!(p.resolve_external_agent_launch(AiAgentKind::Claude).is_some(),"agent not loaded, {:?}",p.external_agent_info);
        assert!(manager_titles::check_privacy_setting(&p).unwrap().unwrap().enabled);
        assert!(p.owns_draft(&p.draft_stamp()));
        assert!(!p.draft_files[0].inline());
        p.draft_stamp()
    };
        submit_prompt_or_command("summarize",&[],Some(&stamp),AiAgentKind::Claude,AiPermissionMode::Observer,
            "",None,None,"fixture",panel.clone(),service,cx);
        let p=panel.lock();
        let labels=netcatty_ui::i18n::Messages::current(cx);
        assert_eq!(p.panel_command_note.as_deref(),Some(labels.text("ai.privacy.agentAttachment")));
        assert!(p.keep_composer && p.reply.messages.is_empty() && !p.is_streaming());
        assert_eq!(p.draft_files[0].file.filename,"local.md");
    });
    app.quit();
}
