use super::*;

pub fn render_ai_chat_panel(
    tokens: &NetcattyTokens,
    state: &AiChatPanelState,
    active_host_label: &str,
    dispatch: SidePanelDispatcher,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    render_terminal_chat(tokens, &to_ui_tokens(tokens), state, active_host_label, dispatch, window, cx)
}

// React portals inherit the window palette, even when the terminal pane has
// its own contrast-adjusted background and foreground.
pub(crate) fn render_terminal_chat(
    tokens: &NetcattyTokens,
    portal: &UiTokens,
    state: &AiChatPanelState,
    active_host_label: &str,
    dispatch: SidePanelDispatcher,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let input_owner = window.window_handle().window_id();
    let ui = to_ui_tokens(tokens);
    let (rt_arc, ai_service) = ensure_ai_runtime(input_owner, state, cx);

    rt_arc.lock().refresh_providers_from_settings();
    codex_model::sync(&rt_arc,cx);
    harness_catalog::sync(&rt_arc,cx);
    // The render snapshot reflects the selected chat and its own agent model.
    let (
        is_streaming,
        has_messages,
        active_popover,
        model_picker_providers_view,
        has_enabled_providers,
        providers_snapshot,
        active_provider_snapshot,
        active_model_id,
        model_prefs,
        thinking_level,
        empty_transcript,
        sessions_snapshot,
        active_session_id,
        panel_command_note,
        context_usage,
        scroll_handle,
    ) = {
        let mut rt = rt_arc.lock();
        if state.history_drawer_open || (rt.reply.messages.is_empty() && !rt.is_streaming()) {
            rt.transcript.release_layout();
            rt.transcript.find = None;
        }
        rt.mention.sync_hosts(&state.mention_hosts);
        (
            rt.is_streaming(),
            !rt.reply.messages.is_empty() || rt.active_record().is_some_and(|row|
                row["messages"].as_array().is_some_and(|messages| !messages.is_empty())
            ),
            rt.active_popover,
            rt.model_picker_providers_view,
            rt.providers.iter().any(|p| p.enabled),
            if rt.active_popover.is_some() { rt.providers.clone() } else { Vec::new() },
            rt.active_provider().cloned(),
            rt.active_model_id(),
            if rt.active_popover.is_some() { rt.model_prefs.clone() } else { Default::default() },
            rt.thinking_level.clone(),
            rt.reply.messages.is_empty(),
            rt.sessions.clone(),
            rt.active_session_id.clone(),
            rt.panel_command_note.clone(),
            rt.visible_usage(),
            rt.scroll_handle.clone(),
        )
    };

    // Panel controls can redraw this windowed slot independently of the shell.
    // Pin only a newly displayed conversation; a draft or a /rebind must keep its own anchor.
    if state.chat_scope.kind() == "workspace" && state.chat_scope.tab == state.terminal_scope {
        let mut panel = rt_arc.lock();
        if panel.displayed_workspace_chat != active_session_id {
            panel.displayed_workspace_chat.clone_from(&active_session_id);
            if let Some(chat) = &active_session_id {
                state.save_workspace_chat(crate::shell::chat_manager::WorkspaceChatUpdate::Displayed {
                    workspace: state.terminal_scope.clone(),
                    chat: chat.clone(),
                }, cx);
            }
        }
    }

    // Ensure persistent real multi-line TextareaState for composer & single-line search inputs
    let labels=netcatty_ui::i18n::Messages::current(cx);
    let (visible_agent,agent_label)=rt_arc.lock().visible_agent(state.agent);
    let composer_enabled = rt_arc.lock().agent_eligible(state.agent);
    let composer_placeholder=labels.format("ai.chat.placeholder", &[("agent", &agent_label)]);
    let composer_key = composer_input_key(state, &state.terminal_scope);
    let composer_input =
        UiInputRegistry::ensure_textarea(&composer_key, "", "", window, cx);
    let composer_text = UiInputRegistry::value(input_owner, &composer_key, cx);
    let draft_files=rt_arc.lock().draft_files.clone();
    let allow_empty=!state.attachments.is_empty() || draft_files.iter().any(ChatFile::can_send_without_text);
    let can_submit = should_submit_prompt_input(&composer_text, allow_empty);

    // Header (strict single-row 32px matching AIChatPanelContent.tsx:288-374)
    let panel_focus = {
        let mut g = rt_arc.lock();
        g.panel_focus
            .get_or_insert_with(|| cx.focus_handle())
            .clone()
    };
    let agent_menu_open=active_popover==Some(ActivePopover::Agent);
    let disclosure=window.use_keyed_state("agent-selector-angle",cx,|_,_|thinking::Disclosure::default());
    let agent_rotate_from=disclosure.update(cx,|state,_|state.update(agent_menu_open,std::time::Duration::from_millis(150)));
    let toggle_history: Rc<dyn Fn(&mut Window,&mut App)>={
        let dispatch=dispatch.clone();
        let runtime=rt_arc.clone();
        let search_key=format!("{composer_key}.history-search");
        let manager_key=format!("{composer_key}.manager-search");
        Rc::new(move|w,cx|{
            {
                let mut panel=runtime.lock();
                panel.hydrate();panel.close_popovers();
                panel.renaming=None;panel.manager.leave();
                global_manager::refresh_pointers(&mut panel);
                panel.history_search.request_reset();
            }
            UiInputRegistry::set_value(&search_key,"",w,cx);
            UiInputRegistry::set_value(&manager_key,"",w,cx);
            dispatch(SidePanelAction::AiToggleHistoryDrawer,w,cx);
        })
    };
    let skill_stamp = rt_arc.lock().draft_stamp();
    let undo_stamp = rt_arc.lock().draft_stamp();
    let header = ai_panel_header(
        "sp-ai-header",
        AiPanelHeaderProps {
            labels,
            agent_name: agent_label.clone().into(),
            agent_icon: {let p=rt_arc.lock();p.agent_icon(p.visible_agent_id(state.agent))},
            agent_menu_open,
            agent_rotate_from,
            can_undo: rt_arc.lock().can_undo(),
            can_export: has_messages,
            show_close: state.plugin.is_some(),
            on_toggle_agent_menu: if state.plugin.is_some() { None } else { Some({
                let rt = rt_arc.clone();
                let focus = panel_focus.clone();
                Box::new(move |bounds, window, cx| {
                    let mut guard = rt.lock();
                    guard.menu_trigger_bounds = bounds;
                    guard.toggle_popover(ActivePopover::Agent);
                    let opened = guard.active_popover == Some(ActivePopover::Agent);
                    drop(guard);
                    if opened {
                        focus.focus(window, cx);
                    }
                    cx.refresh_windows();
                })
            }) },
            on_undo: Some({
                let rt = rt_arc.clone();
                let state = state.clone();
                let key = composer_key.clone();
                Box::new(move |event, window, cx| {
                    if event.click_count() > 1 { return; }
                    let mut panel = rt.lock();
                    if !panel.owns_draft(&undo_stamp) { return; }
                    let Some((restored, mut files, skills)) = panel.undo_last_turn() else {
                        cx.refresh_windows();
                        return;
                    };
                    let previous = UiInputRegistry::value(input_owner, &key, cx);
                    files.extend(panel.draft_files.iter().cloned());
                    let selected = panel.selected_user_skills.clone();
                    // Park the source editor and its pending file picks before writing the branch.
                    panel.update_visible_scope(input_owner, &state, cx);
                    panel.draft_files = files;
                    slash::restore_skills(&mut panel, &skills, selected);
                    drop(panel);
                    let draft = if previous.trim().is_empty() { restored } else { format!("{restored}\n\n{previous}") };
                    replace_composer_text(&key, &draft, window, cx);
                    crate::chrome::overlays::toast_info(labels.text("ai.chat.undoLastTurnNotice"), None);
                    cx.refresh_windows();
                })
            }),
            on_export: Some({
                let rt=rt_arc.clone();
                let focus = panel_focus.clone();
                Box::new(move |bounds, window, cx|{
                    let mut control=rt.lock();control.menu_trigger_bounds=bounds;
                    control.toggle_popover(ActivePopover::Export);
                    let opened = control.active_popover == Some(ActivePopover::Export);
                    drop(control);
                    if opened {
                        focus.focus(window, cx);
                    }
                    cx.refresh_windows();
                })
            }),
            on_find: if !state.history_drawer_open && !empty_transcript {
                let rt = rt_arc.clone();
                let key = composer_key.clone();
                Some(Box::new(move |_, w, cx| conversation::dialogue_find::open(&rt, &key, w, cx)))
            } else { None },
            on_toggle_history: Some({
                let toggle=toggle_history.clone();
                Box::new(move |_,w,cx| toggle(w,cx))
            }),
            on_new_chat: Some({
                let rt = rt_arc.clone();
                let d = dispatch.clone();
                let agent = visible_agent;
                let history_open = state.history_drawer_open;
                let state = state.clone();
                let field=composer_key.clone();
                Box::new(move |_, w, cx| {
                    {
                        let mut panel=rt.lock();
                        panel.show_blank_chat(agent);
                        panel.update_visible_scope(input_owner, &state, cx);
                    }
                    UiInputRegistry::ensure_textarea(&field, "", "", w, cx);
                    UiInputRegistry::focus(&field, w, cx);
                    if history_open {
                        d(SidePanelAction::AiToggleHistoryDrawer, w, cx);
                    }
                    cx.refresh_windows();
                })
            }),
            on_close: if state.plugin.is_some() {
                let d = dispatch.clone();
                Some(Box::new(move |_, w, cx| d(SidePanelAction::ClosePanel, w, cx)))
            } else { None },
        },
        &ui,
    );

    // History Drawer replaces viewport + composer (AIChatPanelContent.tsx:431-444)
    if state.history_drawer_open {
        rt_arc.lock().composer_height.set(None);
        let search_key = format!("{composer_key}.history-search");
        let search_input = UiInputRegistry::ensure(
            &search_key,
            "",
            labels.text("ai.chat.searchSessions"),
            window,
            cx,
        );
        limit_input_length(&search_input, 256, window, cx);
        let search_value = UiInputRegistry::value(input_owner, &search_key, cx);
        let live_query = search_value.as_str();
        let sessions = if state.history_scope_global {Vec::new()} else {history_scope::ordered(
            &sessions_snapshot,
            state,
            &state.history_scope(),
            false,
            cx,
        )};
        let fallback = labels.text("ai.chat.untitled");
        let (found, limit, searching) =
            history_search::filter(&rt_arc, &sessions, live_query, fallback, cx);
        let filtered: Vec<_> = sessions
            .iter()
            .filter(|s| {
                live_query.trim().is_empty()
                    || found.as_ref().is_some_and(|ids| ids.contains(&s.id))
            })
            .collect();
        let hidden = filtered.len().saturating_sub(limit);
        let filtered_sessions: Vec<UiSessionSummary> = filtered
            .into_iter()
            .take(limit)
            .map(|s| UiSessionSummary {
                id: s.id.clone().into(),
                title: (if s.title.is_empty() {
                    fallback.to_owned()
                } else {
                    s.title.clone()
                })
                .into(),
                relative_time: s.relative_time(labels).into(),
                active: active_session_id.as_deref() == Some(s.id.as_str()),
            })
            .collect();

        let files_focus = history_files::focus_handles(&composer_key, window, cx);
        let drawer = ai_session_history_drawer(
            "sp-ai-history-drawer",
            AiSessionHistoryDrawerProps {
                scope: if state.history_scope_global {
                    AiHistoryScopeTab::Global
                } else {
                    AiHistoryScopeTab::Scoped
                },
                show_scope_tabs: true,
                global_content:state.history_scope_global.then(||global_manager::render(rt_arc.clone(),state,&composer_key,&sessions_snapshot,dispatch.clone(),&ui,window,cx)),
                rename_editor: (!state.history_scope_global).then(||history_rename::editor(rt_arc.clone(), &composer_key, search_input.focus_handle(cx), &ui, window, cx)).flatten(),
                labels,
                status: if searching {
                    Some((labels.text("ai.chat.searchingSessions"), true))
                } else if sessions.is_empty() {
                    Some((labels.text("ai.chat.noSessions"), false))
                } else if filtered_sessions.is_empty() {
                    Some((labels.text("ai.chat.noMatchingSessions"), false))
                } else {
                    None
                },
                load_more: (hidden > 0).then(|| {
                    let rt = rt_arc.clone();
                    (
                        labels.format("ai.chat.loadMoreSessions", &[("n", &hidden.to_string())]),
                        Box::new(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                            rt.lock().history_search.limit += 60;
                            cx.refresh_windows();
                        }) as netcatty_chat_ui::ai::ClickHandler,
                    )
                }),
                clear_search: (!search_value.is_empty()).then(|| {
                    let search_key = search_key.clone();
                    Box::new(move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                        UiInputRegistry::set_value(&search_key, "", window, cx);
                        UiInputRegistry::focus(&search_key, window, cx);
                    }) as netcatty_chat_ui::ai::ClickHandler
                }),
                on_files: Some((files_focus.trigger.clone(), {
                    let rt = rt_arc.clone();
                    let focus = files_focus.clone();
                    Box::new(move |bounds, w, cx| {
                        let mut panel = rt.lock();
                        panel.menu_trigger_bounds = bounds;
                        panel.toggle_popover(ActivePopover::HistoryFiles);
                        if panel.active_popover == Some(ActivePopover::HistoryFiles) {
                            focus.items[0].focus(w, cx);
                        } else {
                            focus.trigger.focus(w, cx);
                        }
                        cx.refresh_windows();
                    })
                })),
                search_input,
                sessions: filtered_sessions,
                on_scope_change: Some({
                    let d = dispatch.clone();
                    let rt=rt_arc.clone(); let key=composer_key.clone();
                    Rc::new(move |tab, w, cx| {
                        if tab==AiHistoryScopeTab::Global{global_manager::refresh_pointers(&mut rt.lock());}else {rt.lock().manager.leave(); UiInputRegistry::set_value(&format!("{key}.manager-search"),"",w,cx);}
                        rt.lock().close_popovers();
                        d(
                            SidePanelAction::AiSetHistoryScopeGlobal(
                                tab == AiHistoryScopeTab::Global,
                            ),
                            w,
                            cx,
                        );
                    })
                }),
                on_select: Some({
                    let rt = rt_arc.clone();
                    let d = dispatch.clone();
                    Rc::new(move |sid, w, cx| {
                        rt.lock().select_session(sid.as_ref());
                        d(SidePanelAction::AiToggleHistoryDrawer, w, cx);
                        cx.refresh_windows();
                    })
                }),
                on_rename: Some({
                    let view = rt_arc.clone();
                    let key = composer_key.clone();
                    Rc::new(move |id, w, cx| history_rename::begin(&view, &key, &id, w, cx))
                }),
                on_delete: Some({
                    let d=dispatch.clone();
                    Rc::new(move|sid,w,cx|d(SidePanelAction::AiManageChat(global_manager::Action::RemoveScoped(sid.to_string())),w,cx))
                }),
                on_close: Some({
                    let d = dispatch.clone();
                    Box::new(move |_, w, cx| d(SidePanelAction::AiToggleHistoryDrawer, w, cx))
                }),
            },
            &ui,
            window,
            cx,
        );

        let esc_d = dispatch.clone();
        let esc_rt = rt_arc.clone();
        return div()
            .id("sp-ai-root")
            .track_focus(&panel_focus)
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(ui.background)
            .flex()
            .flex_col()
            .overflow_hidden()
            .capture_key_down(move |ev, w, cx| {
                if ev.keystroke.key == "escape" {
                    let mut g = esc_rt.lock();
                    if g.renaming.is_some() {
                        // The focused rename input owns Escape. Its handler cancels
                        // the edit and keeps the history drawer open.
                        return;
                    }
                    if g.active_popover.is_some() || g.preview.is_some() || g.transcript.menu_open {
                        g.transcript.menu_open = false;
                        g.close_popovers();
                        drop(g);
                        cx.stop_propagation();
                        cx.refresh_windows();
                    } else if std::mem::take(&mut g.manager.replace_backup) || g.manager.title_confirmation.take().is_some() {
                        drop(g);
                        cx.stop_propagation();
                        cx.refresh_windows();
                    } else if g.manager.deleting.take().is_some(){drop(g);cx.stop_propagation();cx.refresh_windows();} else if g.manager.selection {g.manager.toggle_selection();drop(g);cx.stop_propagation();cx.refresh_windows();} else {
                        drop(g);
                        esc_d(SidePanelAction::AiToggleHistoryDrawer, w, cx);
                    }
                }
            })
            .child(header)
            .child(drawer)
            .when_some(history_files::replacement_dialog(&rt_arc, labels, &ui, dispatch.clone()),
                |root, dialog| root.child(dialog))
            .when(
                active_popover == Some(ActivePopover::HistoryFiles),
                |ui_root| {
                    ui_root.child(history_files::menu(
                        rt_arc.clone(),
                        labels,
                        &ui,
                        dispatch.clone(),
                        files_focus,
                        state.history_scope_global,
                        window,
                    ))
                },
            )
            .when_some(
                render_agent_popover(
                    active_popover == Some(ActivePopover::Agent),
                    visible_agent,
                    labels,
                    portal,
                    rt_arc,
                    dispatch,
                    window,
                    cx,
                ),
                |this, pop| this.child(pop),
            )
            .into_any_element();
    }

    // Main viewport: exact official ChatMessageList.tsx:497-505 empty state + AIChatPanelContent.tsx:490 Recent list
    let find_bar = conversation::dialogue_find::bar(&rt_arc, &composer_key, is_streaming, &ui, window, cx);
    let viewport: AnyElement = if empty_transcript && !is_streaming {
        let recent_summaries: Vec<UiSessionSummary> = history_scope::ordered(&sessions_snapshot,state,&state.history_scope(),false,cx).into_iter()
            .take(3)
            .map(|s| UiSessionSummary {
                id: s.id.clone().into(),
                title: s.title.clone().into(),
                relative_time: s.recent_time(labels).into(),
                active: active_session_id.as_deref() == Some(s.id.as_str()),
            })
            .collect();

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .justify_between()
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .px(px(24.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .debug_selector(|| "ai-empty-hint".into())
                            .w_full()
                            .text_center()
                            .text_size(px(13.0))
                            .line_height(px(19.5))
                            .text_color(ui.muted_foreground.alpha(0.40))
                            .child(labels.text("ai.chat.emptyHint")),
                    ),
            )
            .when(!recent_summaries.is_empty(), |this| {
                let rt_sel = rt_arc.clone();

                this.child(ai_recent_empty_state(
                    "sp-ai-empty-recent",
                    &recent_summaries,
                    labels,
                    Some(Rc::new(move |sid, _, cx| {
                        rt_sel.lock().select_session(sid.as_ref());
                        cx.refresh_windows();
                    })),
                    Some(toggle_history.clone()),
                    &ui,
                ))
            })
            .into_any_element()
    } else {
        let resume:Option<Rc<dyn Fn(&mut App)>>=active_session_id.as_ref().filter(|_|!is_streaming).map(|id| {
            let ai_service = ai_service.clone();
            let origin=id.clone();let rt=rt_arc.clone();let state=state.clone();let host=active_host_label.to_owned();
            Rc::new(move|cx:&mut App| {
                {let chat=rt.lock();if chat.active_session_id.as_ref()!=Some(&origin)||chat.is_streaming(){return;}}
                let labels=netcatty_ui::i18n::Messages::current(cx);
                submit_prompt_or_command(labels.text("ai.chat.continue"), &[], None, state.agent, state.permission_mode, &host,
                    None, state.read_tools.clone(), &state.terminal_scope, rt.clone(), ai_service.clone(), cx);
            }) as Rc<dyn Fn(&mut App)>
        });
        let open_snippets = Some(vault_navigation(dispatch.clone()));
        conversation::render(active_session_id.as_deref(), &panel_key(state), &ui,rt_arc.clone(),scroll_handle,resume,open_snippets,window,cx)
    };

    // Attachments strip
    let mut attachments: Vec<AiAttachmentChip> = state
        .attachments
        .iter()
        .map(|label| AiAttachmentChip {
            id: format!("context-{label}").into(),
            unavailable:false,
            label: label.clone().into(),
            preview: None,
            image_dimensions: None,
            icon: if label.starts_with('@') {
                IconName::AtSign
            } else {
                IconName::Terminal
            },
        })
        .collect();

    attachments.extend(draft_files.iter().map(|f|f.composer_chip(labels)));
    let is_catty = visible_agent == AiAgentKind::Catty;
    let perm_tone = is_catty.then_some(match state.permission_mode {
        AiPermissionMode::Observer => AiPermissionTone::Observer,
        AiPermissionMode::Confirm => AiPermissionTone::Confirm,
        AiPermissionMode::Auto => AiPermissionTone::Auto,
    });

    let (external_current, external_thinking, has_external_models) = {
        let panel=rt_arc.lock();
        let current=panel.external_presets.iter().find(|p|p.matches(&active_model_id));
        // An old or unversioned CLI may have no compatible offline choices.
        // Keep discovery reachable without bypassing a custom Codex catalog.
        let can_discover = panel.harness_catalog.enabled()
            && !panel.codex_model.restricts_picker(&panel.model_pref_scope);
        (current.map(|p|p.name.clone()),current.filter(|p|!p.thinking_levels.is_empty()).map(|p|p.level(&active_model_id).unwrap_or_default().to_owned()), !panel.external_presets.is_empty() || can_discover)
    };
    let has_model_picker = if is_catty {has_enabled_providers} else {has_external_models};
    let model_label:SharedString=if is_catty{
        active_provider_snapshot.as_ref().map(|p|if active_model_id.is_empty(){p.name.clone()}else{format!("{} · {}",p.name,active_model_id)})
            .unwrap_or_else(||labels.text("ai.chat.noModel").into())
    }else if let Some(name)=external_current{name}else if active_model_id.is_empty(){labels.text("ai.chat.noModel").into()}else{active_model_id.clone()}.into();

    // Submit handler wired to real CattyAiService + SettingsRuntime
    let on_submit_composer: ComposerSubmit = {
        let key = composer_key.clone();
        let state = state.clone();
        let host = active_host_label.to_owned();
        let rt = rt_arc.clone();
        let stamp = rt.lock().draft_stamp();
        let service = ai_service.clone();
        Rc::new(move |w: &mut Window, cx: &mut App| {
            if !rt.lock().owns_draft(&stamp) { return; }
            let raw = UiInputRegistry::value(w.window_handle().window_id(), &key, cx);
            if !rt.lock().agent_eligible(state.agent) || !should_submit_prompt_input(&raw, allow_empty) {
                return;
            }
            if rt.lock().is_streaming() && parse_system_slash_command(&raw).is_none() {
                send_native_steer(&rt, &key, &stamp, w, cx);
                return;
            }
            if parse_system_slash_command(&raw).is_none()&&!rt.lock().can_send(state.agent,labels){cx.refresh_windows();return;}
            if parse_system_slash_command(&raw).is_none() && !note_picker::allow_send(&rt.lock().draft_files,visible_agent,labels) {return;}
            rt.lock().keep_composer = false;
            if matches!(parse_system_slash_command(&raw), Some("chats" | "rebind")) {
                submit_chat_prompt(input_owner, &raw, &state, &host, None, cx);
            } else {
                submit_prompt_or_command(&raw, &state.attachments, Some(&stamp), state.agent,
                    state.permission_mode, &host, None, state.read_tools.clone(), &state.terminal_scope,
                    rt.clone(), service.clone(), cx);
            }
            if !rt.lock().keep_composer {
                rt.lock().mention.sync_text("");
                UiInputRegistry::set_value(&key, "", w, cx);
            }
        })
    };

    let saved_height = rt_arc.lock().composer_height.clone();
    let sizing = window.use_keyed_state(
        SharedString::from(format!("ai-composer-sizing:{}", state.terminal_scope)), cx,
        |_, cx| AiComposerSizing::with_desired_height(saved_height, cx),
    );
    let change:Rc<dyn Fn(&str,usize,&mut App)>={let runtime=rt_arc.clone();Rc::new(move|text,caret,cx|{let mut p=runtime.lock();if !mention::change(&mut p,text,cx){slash::change(&mut p,visible_agent,text,caret,cx);}})};
    let binding = window.use_keyed_state(SharedString::from(format!("ai-composer-enter.{}", composer_input.entity_id().as_u64())), cx, |window, cx| {
        composer_input.update(cx, |input, cx| input.set_submit_on_enter(true, cx));
        let subscription = cx.subscribe_in(&composer_input, window,
            |this: &mut ComposerEnterBinding, input, event, window, cx| {
                use gpui_kit::component::input::InputEvent;
                if input.read(cx).is_composing(){return;}
                if matches!(event, InputEvent::Change) && input.read(cx).text().len_utf16() > COMPOSER_MAX_UTF16 {
                    input.update(cx, |field, cx| {
                        let (value, caret) = limited_edit(&field.value(), field.cursor(), COMPOSER_MAX_UTF16);
                        field.set_value(value, window, cx);
                        field.set_selected_range(caret..caret, cx);
                    });
                }
                if matches!(event,InputEvent::Change){let field=input.read(cx);let text=field.value().to_string();let caret=field.selected_range().start;(this.change)(&text,caret,cx);}
                else if matches!(event,InputEvent::PressEnter{shift:false,..}){(this.submit)(window,cx);}
            });
        ComposerEnterBinding { submit: on_submit_composer.clone(), change:change.clone(), _subscription: subscription }
    });
    binding.update(cx, |binding, _| {binding.submit = on_submit_composer.clone();binding.change=change;});
    let composer = ai_composer_shell(
        "sp-ai-composer",
        AiComposerShellProps {
            open_menu: match active_popover {
                Some(ActivePopover::Attach) => Some(AiComposerMenu::Attach),
                Some(ActivePopover::Model) => Some(AiComposerMenu::Model),
                Some(ActivePopover::Thinking) => Some(AiComposerMenu::Thinking),
                Some(ActivePopover::Permission) => Some(AiComposerMenu::Permission),
                _ => None,
            },
            input_state: composer_input,
            placeholder: composer_text.is_empty().then(|| composer_placeholder.clone().into()),
            on_bounds:{let rt=rt_arc.clone();Rc::new(move|bounds|rt.lock().slash.bounds=bounds)},
            on_input_drop:{
                let rt = rt_arc.clone();
                let stamp = rt.lock().draft_stamp();
                Rc::new(move |paths,cx| {
                    if rt.lock().owns_draft(&stamp) { attachments::add_paths(rt.clone(),paths,cx); }
                })
            },
            on_input_paste:{
                let rt = rt_arc.clone();
                let stamp = rt.lock().draft_stamp();
                Rc::new(move |cx| {
                    if !rt.lock().owns_draft(&stamp) { return true; }
                    attachments::paste(rt.clone(),cx)
                })
            },
            on_input_key:{let rt=rt_arc.clone();let key=composer_key.clone();let submit=on_submit_composer.clone();Rc::new(move|action,shift,w,cx|mention::keydown(&rt,&key,action,shift,w,cx)||slash::keydown(&rt,&key,&submit,action,shift,w,cx))},
            sizing: sizing.clone(),
            model_label,
            model_badge:active_provider_snapshot.as_ref().filter(|_|is_catty).map(|p|p.badge().into_any_element()),
            has_provider_switcher:is_catty && has_enabled_providers,
            model_picker_available: has_model_picker,
            thinking_level: if is_catty {active_provider_snapshot.as_ref().is_some_and(|p|!p.reasoning_profile(&active_model_id).levels.is_empty()).then(||thinking_level.clone().into())} else {external_thinking.map(Into::into)},
            permission_tone: perm_tone,
            context_usage: context_usage.filter(|_|is_catty),
            attachments,
            is_streaming,
            can_submit,
            can_steer: is_streaming
                && !composer_text.trim().is_empty()
                && {
                    let rt = rt_arc.lock();
                    (is_catty && rt.reply.steer_tx.is_some()) || can_native_steer(&rt)
                },
            disabled: !composer_enabled,
            on_attach: Some({
                let rt = rt_arc.clone();
                let focus = panel_focus.clone();
                Box::new(move |bounds, window, cx| {
                    let mut guard = rt.lock();
                    guard.menu_trigger_bounds = bounds;
                    guard.toggle_popover(ActivePopover::Attach);
                    let opened = guard.active_popover == Some(ActivePopover::Attach);
                    drop(guard);
                    if opened {
                        focus.focus(window, cx);
                    }
                    cx.refresh_windows();
                })
            }),
            on_model_click: Some({
                let rt = rt_arc.clone();
                let focus = panel_focus.clone();
                Box::new(move |bounds, window, cx| {
                    let mut guard = rt.lock();
                    guard.menu_trigger_bounds = bounds;
                    guard.toggle_popover(ActivePopover::Model);
                    let opened = guard.active_popover == Some(ActivePopover::Model);
                    drop(guard);
                    if opened {
                        focus.focus(window, cx);
                    }
                    cx.refresh_windows();
                })
            }),
            on_thinking_click: Some({
                let rt = rt_arc.clone();
                let focus = panel_focus.clone();
                Box::new(move |bounds, window, cx| {
                    let mut guard = rt.lock();
                    guard.menu_trigger_bounds = bounds;
                    guard.toggle_popover(ActivePopover::Thinking);
                    let opened = guard.active_popover == Some(ActivePopover::Thinking);
                    drop(guard);
                    if opened {
                        focus.focus(window, cx);
                    }
                    cx.refresh_windows();
                })
            }),
            on_permission_click: Some({
                let rt = rt_arc.clone();
                let focus = panel_focus.clone();
                Box::new(move |bounds, window, cx| {
                    let mut guard = rt.lock();
                    guard.menu_trigger_bounds = bounds;
                    guard.toggle_popover(ActivePopover::Permission);
                    let opened = guard.active_popover == Some(ActivePopover::Permission);
                    drop(guard);
                    if opened {
                        focus.focus(window, cx);
                    }
                    cx.refresh_windows();
                })
            }),
            on_submit: Some({let submit=on_submit_composer.clone();Box::new(move |_, w, cx| submit(w, cx))}),
            on_stop: Some({
                let state = state.clone();
                Box::new(move |_, _, cx| stop_chat_turn(input_owner, &state, cx))
            }),
            on_steer: Some({
                let rt = rt_arc.clone();
                let key = composer_key.clone();
                let submit = on_submit_composer.clone();
                Box::new(move |_, window, cx| {
                    if !is_catty {
                        if rt.lock().is_streaming() {
                            submit(window, cx);
                        }
                        return;
                    }
                    let text = UiInputRegistry::value(window.window_handle().window_id(), &key, cx)
                        .trim()
                        .to_string();
                    if text.is_empty() {
                        return;
                    }
                    let sent = {
                        let mut guard = rt.lock();
                        let ok = guard
                            .reply
                            .steer_tx
                            .as_ref()
                            .is_some_and(|tx| tx.send(text).is_ok());
                        if ok {
                            guard.reply.steer_warning = None;
                        } else {
                            let warn_key = if guard.is_streaming() {
                                "ai.chat.steerFailed"
                            } else {
                                "ai.chat.steerInactive"
                            };
                            guard.reply.steer_warning = Some(labels.text(warn_key).into());
                        }
                        ok
                    };
                    if sent {
                        UiInputRegistry::set_value(&key, "", window, cx);
                    }
                    cx.refresh_windows();
                })
            }),
            on_remove_attachment: Some({
                let d = dispatch.clone();
                let scope_count=state.attachments.len(); let rt=rt_arc.clone();
                let stamp=rt.lock().draft_stamp();
                let files=draft_files.iter().map(|f|f.id).collect::<Vec<_>>();
                Rc::new(move |idx, w, cx| {
                    if idx<scope_count {d(SidePanelAction::AiRemoveAttachment(idx),w,cx);} else {
                        let mut rt=rt.lock();
                        if let (Some(id),Some(draft))=(files.get(idx-scope_count),rt.files_for_draft(&stamp)) {
                            draft.retain(|file| file.id!=*id);
                        }
                        cx.refresh_windows();
                    }
                })
            }),
            selected_skills: rt_arc.lock().selected_user_skills.clone(),
            on_remove_skill: Some({
                let rt = rt_arc.clone();
                Rc::new(move |slug, _, cx| {
                    let mut panel = rt.lock();
                    if !panel.owns_draft(&skill_stamp) { return; }
                    panel.remove_selected_user_skill(slug.as_ref());
                    drop(panel);
                    cx.refresh_windows();
                })
            }),
        },
        &ui, window, cx,
    );

    let vision_context=draft_files.iter().any(ChatFile::is_image) || state.mention_hosts.iter().any(|h|h.remote_desktop);
    let vision_warning=vision_context && attachments::text_only_model(&active_model_id);
    let remote_prompts=!is_streaming && draft_files.iter().any(|f|f.is_image() && f.file.filename.starts_with("remote-screen-"));
    let warning_bounds=sizing.read(cx).model_bounds.clone();
    let warning_label=labels.text("ai.vision.unsupportedModelWarning").replace("{model}",&active_model_id);
    let warning_runtime=rt_arc.clone();
    let root_esc_rt = rt_arc.clone();
    let find_key = composer_key.clone();

    div()
        .id("sp-ai-root")
        .track_focus(&panel_focus)
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .bg(ui.background)
        .flex()
        .flex_col()
        .overflow_hidden()
        .capture_key_down(move |ev, w, cx| {
            let mods = ev.keystroke.modifiers;
            if !empty_transcript && !mods.alt && !mods.shift && (mods.control || mods.platform)
                && ev.keystroke.key.eq_ignore_ascii_case("f") {
                let panel = root_esc_rt.lock();
                if panel.active_popover.is_some() || panel.preview.is_some() || panel.link_prompt.is_some() {
                    return;
                }
                drop(panel);
                w.prevent_default();
                cx.stop_propagation();
                conversation::dialogue_find::open(&root_esc_rt, &find_key, w, cx);
                return;
            }
            if ev.keystroke.key == "escape" {
                let mut g = root_esc_rt.lock();
                if g.active_popover==Some(ActivePopover::Notes) {return;}
                if g.active_popover.is_some() || g.preview.is_some() || g.transcript.menu_open {
                    g.transcript.menu_open=false;
                    g.close_popovers();
                    drop(g);
                    cx.stop_propagation();
                    cx.refresh_windows();
                }
            }
        })
        .child(canvas(move |bounds, _, cx| {
            sizing.update(cx, |state, cx| state.measure_panel(bounds.size.height.as_f32(), cx));
        }, |_, _, _, _| {}).absolute().inset_0())
        .child(header)
        .when_some(find_bar, |panel, bar| panel.child(bar))
        .when_some(plugin_panel::context_header(state, &ui, window, cx), |d, context| d.child(context))
        .child(viewport)
        .when_some(if empty_transcript {plugin_panel::suggestions(state, &ui, !is_streaming && has_enabled_providers)} else {None}, |this, chips| this.child(chips))
        .when_some(recovery::pending(state.vault_dir.as_deref().filter(|_|state.plugin.is_none()), cx), |this, queue| {
            let count = queue.lock().len();
            this.child(div().id("ai-recover-chat").mx(px(12.)).py(px(6.)).cursor_pointer()
                .text_size(px(12.)).text_color(ui.foreground).flex_shrink_0()
                .child(format!("Catty recovery · {count} unsaved · Save a copy…"))
                .on_click(move |_, w, cx| recovery::prompt(queue.clone(), w, cx)))
        })
        // Official panelCommandNote above composer (`AIChatPanelContent.tsx:525-539`)
        .when_some(panel_command_note, |this, note| {
            let dismiss_rt = rt_arc.clone();
            this.child(
                div()
                    .mx(px(12.0))
                    .mb(px(6.0))
                    .px(px(10.0))
                    .py(px(6.0))
                    .flex_shrink_0()
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(ui.border.alpha(0.50))
                    .bg(ui.muted.alpha(0.30))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div().id("ai-panel-note-body").debug_selector(||"ai-panel-note-body".into())
                            .max_h(px(192.)).overflow_y_scroll()
                            .text_size(px(11.0))
                            .line_height(px(16.0))
                            .text_color(ui.muted_foreground)
                            .child(note),
                    )
                    .child(
                        div()
                            .id("sp-ai-note-dismiss")
                            .self_start()
                            .cursor_pointer()
                            .text_size(px(11.0))
                            .text_color(ui.muted_foreground.alpha(0.65))
                            .hover(move |s| s.text_color(ui.foreground))
                            .on_click(move |_, _, cx| {
                                dismiss_rt.lock().panel_command_note = None;
                                cx.refresh_windows();
                            })
                            .child(labels.text("common.close")),
                    ),
            )
        })
        // Pre-composer `steerWarning` & `modelCatalogWarning` amber banners (`AIChatPanelContent.tsx:540-571`, `06a-049`)
        .when_some(
            model_catalog::render_pre_composer_banner(
                is_catty,
                &rt_arc,
                labels,
                &ui,
            ),
            |this, banner| this.child(banner),
        )
        .when(vision_warning, |this| this.child(
            div().id("ai-vision-warning").debug_selector(||"ai-vision-warning".into()).mx(px(16.)).mb(px(8.)).px(px(10.)).py(px(6.))
                .rounded(px(6.)).border_1().border_color(gpui_kit::rgb(0xf59e0b).opacity(0.3))
                .bg(gpui_kit::rgb(0xf59e0b).opacity(0.1)).text_color(gpui_kit::rgb(if ui.is_dark {0xfbbf24}else{0xb45309}))
                .flex().items_center().gap(px(8.)).text_size(px(11.))
                .child(Icon::new(IconName::TriangleAlert).size(px(12.)).flex_shrink_0())
                .child(div().flex_1().min_w_0().child(warning_label))
                .when(has_model_picker,|this|this.child(div().id("ai-vision-switch-model").debug_selector(||"ai-vision-switch-model".into()).flex_shrink_0().rounded(px(4.)).px(px(6.)).py(px(2.)).font_weight(FontWeight::MEDIUM).cursor_pointer().child(labels.text("ai.vision.switchModel"))
                    .on_click(move |_,_,cx|{let mut rt=warning_runtime.lock();rt.menu_trigger_bounds=warning_bounds.get();rt.toggle_popover(ActivePopover::Model);cx.refresh_windows();})))
        ))
        .when(remote_prompts,|this|{
            let mut row=div().id("ai-remote-quick-prompts").debug_selector(||"ai-remote-quick-prompts".into())
                .mx(px(16.)).mb(px(6.)).flex().flex_wrap().items_center().gap(px(6.));
            for (id,key) in [
                ("explain","ai.vision.quickPrompt.explainError"),
                ("diagnose","ai.vision.quickPrompt.diagnoseUi"),
                ("summarize","ai.vision.quickPrompt.summarizeScreen")
            ] {
                let label=labels.text(key);
                let submit=on_submit_composer.clone();
                let field=composer_key.clone();
                let rt=rt_arc.clone();
                row=row.child(div().id(id).debug_selector(move||format!("ai-remote-{id}"))
                    .flex().items_center().h(px(24.)).gap(px(4.)).rounded_full().border_1().border_color(ui.border.alpha(0.60))
                    .bg(ui.muted.alpha(0.30)).px(px(10.)).text_size(px(11.)).text_color(ui.foreground.alpha(0.82))
                    .hover(move|style|style.border_color(ui.primary.alpha(0.40)).bg(ui.primary.alpha(0.10)).text_color(ui.foreground))
                    .cursor_pointer().child(Icon::new(IconName::Sparkles).size(px(10.)).text_color(ui.primary.alpha(0.70)))
                    .child(label).on_click(move|_,w,cx|{
                        { let mut panel=rt.lock();
                            if panel.is_streaming() || !panel.can_send(visible_agent,labels){return;}
                        }
                        if !note_picker::allow_send(&rt.lock().draft_files,visible_agent,labels){return;}
                        replace_composer_text(&field,label,w,cx);
                        submit(w,cx);
                    }));
            }
            this.child(row)
        })
        .child(composer)
        .when_some(
            render_agent_popover(
                active_popover == Some(ActivePopover::Agent),
                visible_agent,
                labels,
                portal,
                rt_arc.clone(),
                dispatch.clone(),
                window,
                cx,
            ),
            |this, pop| this.child(pop),
        )
        .when_some(
            render_footer_popover(
                on_submit_composer.clone(),active_popover,state,
                model_picker_providers_view,
                &providers_snapshot,
                active_provider_snapshot.as_ref(),
                &active_model_id,
                &model_prefs,
                &thinking_level,
                state.permission_mode,
                visible_agent,
                &composer_key,
                portal,
                rt_arc.clone(),
                dispatch,
                window,
                cx,
            ),
            |this, pop| {
                let composer_menu = matches!(active_popover, Some(
                    ActivePopover::Model | ActivePopover::Thinking | ActivePopover::Permission |
                    ActivePopover::Attach | ActivePopover::Mention | ActivePopover::Notes | ActivePopover::Slash
                ));
                this.when(composer_menu, |el| el.child(composer_menu_backdrop(rt_arc.clone(), window)))
                    .child(pop)
            },
        )
        .when_some(markdown_link::render(rt_arc.clone(),window,&ui,cx),|el,overlay|el.child(overlay))
        .when_some(image_preview::render(rt_arc,window,&ui,cx),|el,overlay|el.child(overlay))
        .into_any_element()
}

// ---------------------------------------------------------------------------
// Message Row (`ChatMessageList.tsx`, `ThinkingBlock.tsx`, `ToolCallGroup.tsx`)
// ---------------------------------------------------------------------------

fn can_native_steer(rt: &LiveAiPanelRuntime) -> bool {
    rt.reply.native_steer_tx.as_ref().is_some_and(|tx| !tx.is_closed())
        && !rt.reply.native_steer_pending
        && rt.reply.approvals.is_empty()
        && rt.reply.pending_codex_inputs.is_empty()
        && rt.reply.pending_elicitations.is_empty()
        && rt.draft_files.is_empty()
        && rt.selected_user_skills.is_empty()
}

fn send_native_steer(
    runtime: &Arc<Mutex<LiveAiPanelRuntime>>,
    key: &str,
    stamp: &draft_scope::Stamp,
    window: &mut Window,
    cx: &mut App,
) {
    use netcatty_transport::external_agent::ExternalSteerRequest;

    let handle = window.window_handle();
    let raw = UiInputRegistry::value(handle.window_id(), key, cx);
    let text = raw.trim();
    if text.is_empty() {
        return;
    }
    let (accepted_tx, accepted_rx) = async_channel::bounded(1);
    let tx = {
        let mut rt = runtime.lock();
        if !rt.owns_draft(stamp) || !can_native_steer(&rt) {
            return;
        }
        let tx = rt.reply.native_steer_tx.as_ref().unwrap().clone();
        let request = ExternalSteerRequest { text: text.to_owned(), accepted: accepted_tx };
        if tx.try_send(request).is_err() {
            rt.reply.steer_warning = Some(
                netcatty_ui::i18n::Messages::current(cx).text("ai.chat.steerFailed").into(),
            );
            cx.refresh_windows();
            return;
        }
        rt.reply.native_steer_pending = true;
        rt.reply.steer_warning = None;
        tx
    };
    let runtime = runtime.clone();
    let key = key.to_owned();
    let stamp = stamp.clone();
    cx.spawn(async move |cx| {
        let accepted = accepted_rx.recv().await.unwrap_or(false);
        let _ = handle.update(cx, |_, window, cx| {
            let mut rt = runtime.lock();
            let current = rt.owns_draft(&stamp);
            let ((_, chat), generation) = &stamp;
            let active = rt.active_session_id == *chat;
            let reply = if active {
                Some(&mut rt.reply)
            } else {
                chat.as_ref().and_then(|chat| rt.background_replies.get_mut(chat))
            };
            let same_turn = reply.is_some_and(|reply| {
                let matches = reply.native_steer_tx.as_ref().is_some_and(|sender| sender.same_channel(&tx));
                if matches {
                    reply.native_steer_pending = false;
                }
                matches
            });
            if current && !accepted && (same_turn || !rt.is_streaming()) {
                let warning = if rt.is_streaming() {
                    "ai.chat.steerFailed"
                } else {
                    "ai.chat.steerInactive"
                };
                rt.reply.steer_warning = Some(netcatty_ui::i18n::Messages::current(cx).text(warning).into());
            }
            let draft_key = if current { key } else { format!("{key}.draft.{generation}") };
            let clear = accepted && UiInputRegistry::value(handle.window_id(), &draft_key, cx) == raw;
            if clear && current {
                rt.mention.sync_text("");
            }
            drop(rt);
            if clear {
                UiInputRegistry::set_value(&draft_key, "", window, cx);
            }
            cx.refresh_windows();
        });
    })
    .detach();
    cx.refresh_windows();
}
