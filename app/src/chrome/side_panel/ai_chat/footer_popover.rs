use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_footer_popover(
    submit:ComposerSubmit,
    active_popover: Option<ActivePopover>,
    state: &AiChatPanelState,
    providers_view: bool,
    providers: &[ConfiguredProvider],
    active_provider: Option<&ConfiguredProvider>,
    active_model_id: &str,
    prefs:&model_prefs::Prefs,
    thinking_level: &str,
    permission_mode: AiPermissionMode,
    agent: AiAgentKind,
    composer_key: &str,
    ui: &UiTokens,
    rt_arc: Arc<Mutex<LiveAiPanelRuntime>>,
    dispatch: SidePanelDispatcher,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
        let input_owner = window.window_handle().window_id();
    let t = *ui;
    let active = active_popover?;
    let has_mentionable_notes = state.has_mentionable_notes;
    let close_rt = rt_arc.clone();

    match active {
        ActivePopover::Agent => None,
        ActivePopover::HistoryFiles | ActivePopover::Manager=>None,
        ActivePopover::Export => Some(export::menu(rt_arc, state, agent, composer_key, &t, window, cx)),
        // Official ComposerModelPicker.tsx (`w-[260px]`, providers subview + searchable models + pin + custom model)
        ActivePopover::Model => {
            let labels=netcatty_ui::i18n::Messages::current(cx);
            let menu_width=f32::from(window.viewport_size().width-px(16.)).clamp(1.,260.);
            let enabled: Vec<&ConfiguredProvider> =
                providers.iter().filter(|p| agent==AiAgentKind::Catty && p.enabled).collect();
            let has_providers = !enabled.is_empty();
            let bound = active_provider.filter(|_|has_providers);
            let preview=rt_arc.lock().preview_provider.clone();
            let active_provider=enabled.iter().copied().find(|p|Some(p.id.as_str())==preview.as_deref()).or(bound);
            let provider_id=active_provider.map(|p|p.id.as_str()).unwrap_or_default();
            // ChatInput renders this listbox as a single rounded shell. Its 4px
            // vertical inset surrounds the content; rows have no intervening gap.
            let model_menu=|| div().id("sp-ai-model-popover").debug_selector(||"ai-model-listbox".into())
                .role(Role::ListBox).aria_label(labels.text(if has_providers {"ai.chat.selectProviderAndModel"} else {"ai.chat.selectModel"}))
                .w(px(menu_width)).py(px(4.)).rounded(px(netcatty_ui::tokens::RADIUS_LG)).border_1()
                .border_color(t.border.alpha(0.5)).bg(t.popover).text_color(t.popover_foreground)
                .shadow(t.popover_shadow()).overflow_hidden().flex().flex_col()
                .on_mouse_down(MouseButton::Left,|_,_,cx|cx.stop_propagation());
            let pinned_models=prefs.ids(provider_id,true);
            let recent_models=prefs.ids(provider_id,false);

            if has_providers && (providers_view || active_provider.is_none()) {
                let no_preview = active_provider.is_none();
                let back_rt = rt_arc.clone();
                let mut rows: Vec<AnyElement> = vec![
                    div()
                        .id("sp-ai-providers-back").focusable().tab_index(0).role(Role::Button).aria_label(labels.text("ai.chat.providers")).debug_selector(||"ai-model-providers-back".into())
                        .h(px(32.0))
                        .w_full()
                        .px(px(10.0))
                        .cursor_pointer()
                        .hover(move |s| s.bg(t.list_item_hover_bg()))
                        .on_click(move |_, _, cx| {
                            let mut p = back_rt.lock();
                            if no_preview {
                                p.close_popovers();
                            } else {
                                p.model_picker_providers_view = false;
                                p.model_focus = Some(ModelSearchFocus::Preserve);
                            }
                            drop(p);
                            cx.refresh_windows();
                        })
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            Icon::new(IconName::ChevronLeft)
                                .size(px(12.0))
                                .text_color(t.muted_foreground.alpha(0.65)),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(t.muted_foreground.alpha(0.75))
                                .child(labels.text("ai.chat.providers")),
                        )
                        .into_any_element(),
                    div()
                        .mx(px(8.0))
                        .my(px(4.0))
                        .h(px(1.0))
                        .bg(t.border.alpha(0.40))
                        .into_any_element(),
                ];

                for (idx, prov) in enabled.iter().enumerate() {
                    let pid = prov.id.clone();
                    let row_id=format!("ai-model-provider-{pid}");
                    let is_bound = bound.is_some_and(|p| p.id == prov.id);
                    let rt_sel = rt_arc.clone();
                    rows.push(
                        div()
                            .id(("sp-ai-prov-row", idx)).focusable().tab_index(0).role(Role::ListBoxOption).aria_selected(is_bound).aria_label(prov.name.clone()).debug_selector(move||row_id.clone())
                            .h(px(32.0))
                            .w_full()
                            .px(px(10.0))
                            .cursor_pointer()
                            .when(is_bound, |d| d.bg(t.list_item_active_bg()))
                            .when(!is_bound, |d| d.hover(move |s| s.bg(t.list_item_hover_bg())))
                            .on_click(move |_, _, cx| {
                                let mut g = rt_sel.lock();
                                g.preview_provider = Some(pid.clone());
                                g.model_picker_providers_view = false;
                                g.model_focus = Some(ModelSearchFocus::Clear);
                                drop(g);
                                cx.refresh_windows();
                            })
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                prov.badge(),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(12.0))
                                    .text_color(t.foreground.alpha(0.88))
                                    .child(prov.name.clone()),
                            )
                            .when(is_bound, |this| {
                                this.child(
                                    Icon::new(IconName::Check)
                                        .size(px(11.0))
                                        .text_color(t.primary),
                                )
                            })
                            .into_any_element(),
                    );
                }

                return Some(
                    anchored_menu_with_limit(model_menu().children(rows), false, close_rt,Some(window.viewport_size().width-px(menu_width+8.))),
                );
            }

            let search_key=format!("{composer_key}.model-search");
            let search_input = UiInputRegistry::ensure(&search_key,"",labels.text("ai.chat.searchModels"),window,cx);
            let requested_focus = rt_arc.lock().model_focus.take();
            if let Some(focus) = requested_focus {
                if matches!(focus, ModelSearchFocus::Clear) { UiInputRegistry::set_value(&search_key,"",window,cx); }
                UiInputRegistry::focus(&search_key,window,cx);
            }
            let query=UiInputRegistry::value(input_owner, &search_key,cx);
            let trimmed_query = query.trim().to_string();

            let external = agent != AiAgentKind::Catty;
            let presets = if external {rt_arc.lock().external_presets.clone()} else {Vec::new()};
            let allow_manual = !external || {
                let rt = rt_arc.lock();
                (!presets.is_empty() || rt.harness_catalog.enabled())
                    && !rt.codex_model.pending_for(&rt.model_pref_scope)
                    && !rt.codex_model.restricts_picker(&rt.model_pref_scope)
            };
            let catalog=if external { presets.iter().map(|p|crate::chrome::settings::tab_ai::FetchedModel{id:p.id.clone(),name:Some(p.name.clone()),context_window:None}).collect() }
                else {active_provider.map(|p|{let (catalog,dir)={let state=rt_arc.lock();(state.catalog.clone(),state.settings_dir.clone())};model_catalog::models(p,dir.as_deref(),&catalog,cx)}).unwrap_or_default()};
            let models:Vec<String>=catalog.iter().map(|m|m.id.clone()).collect();
            let query_lower=trimmed_query.to_lowercase();
            let filtered:Vec<String>=catalog.iter().filter(|m|m.id.to_lowercase().contains(&query_lower)||m.name.as_ref().is_some_and(|n|n.to_lowercase().contains(&query_lower)) || presets.iter().any(|p|p.id==m.id && p.description.to_lowercase().contains(&query_lower))).map(|m|m.id.clone()).collect();
            let show_custom = allow_manual
                && !trimmed_query.is_empty()
                && !models
                    .iter()
                    .any(|m| m.eq_ignore_ascii_case(&trimmed_query));

            let mut entries: Vec<ModelListEntry> = Vec::new();
            let mut entry_keys: Vec<ModelRowKey> = Vec::new();
            let (catalog_loading,catalog_error)={let p=rt_arc.lock();let catalog=p.catalog.lock();(!external && catalog.loading,(!external).then(||catalog.error.clone()).flatten())};
            if catalog_loading {
                entries.push(ModelListEntry::Loading);
                entry_keys.push(ModelRowKey::Loading);
            }

            if show_custom {
                entries.push(ModelListEntry::Custom(trimmed_query.clone()));
                entry_keys.push(ModelRowKey::Custom(trimmed_query.clone()));
            }

            let active_provider_id = active_provider.map(|p| p.id.clone()).unwrap_or_default();
            let mut catalog_names: HashMap<&str, &str> = HashMap::with_capacity(catalog.len());
            for m in &catalog {
                if let Some(name) = m.name.as_deref().filter(|n| !n.is_empty()) {
                    catalog_names.entry(m.id.as_str()).or_insert(name);
                }
            }
            let make_model_entry = |prefix: &'static str, idx: usize, model: &str| {
                let is_selected = if external {
                    presets.iter().any(|p| p.id == model && p.matches(active_model_id))
                } else {
                    bound.is_some_and(|p| p.id == active_provider_id) && active_model_id == model
                };
                let is_pinned = pinned_models.iter().any(|p| p == model);
                let name = catalog_names
                    .get(model)
                    .copied()
                    .unwrap_or(model)
                    .to_string();
                let supports_vision =
                    netcatty_domain::model_vision::supports_vision(model) == Some(true);
                ModelListEntry::Model {
                    prefix,
                    idx,
                    id: model.to_string(),
                    name,
                    is_selected,
                    is_pinned,
                    supports_vision,
                }
            };

            let allow_missing=active_provider.is_some() && trimmed_query.is_empty();
            let visible_pref=|id:&String|allow_missing||filtered.contains(id);
            let pinned_in_list:Vec<&String>=pinned_models.iter().filter(|id|visible_pref(id)).collect();
            let recent_in_list:Vec<&String>=recent_models.iter().filter(|id|visible_pref(id)&&!pinned_in_list.contains(id)).collect();
            let rest_in_list:Vec<&String>=filtered.iter().filter(|id|!pinned_in_list.contains(id)&&!recent_in_list.contains(id)).collect();

            if !pinned_in_list.is_empty() {
                let section = labels.text("ai.chat.pinned");
                entries.push(ModelListEntry::Section(section));
                entry_keys.push(ModelRowKey::Section(section));
                for (i, m) in pinned_in_list.iter().enumerate() {
                    entries.push(make_model_entry("pin", i, m));
                    entry_keys.push(ModelRowKey::Model("pin", (*m).clone()));
                }
            }
            if !recent_in_list.is_empty() {
                let section = labels.text("ai.chat.recent");
                entries.push(ModelListEntry::Section(section));
                entry_keys.push(ModelRowKey::Section(section));
                for (i, m) in recent_in_list.iter().enumerate() {
                    entries.push(make_model_entry("rec", i, m));
                    entry_keys.push(ModelRowKey::Model("rec", (*m).clone()));
                }
            }
            if (!pinned_in_list.is_empty() || !recent_in_list.is_empty())
                && !rest_in_list.is_empty()
            {
                let section = labels.text("ai.chat.models");
                entries.push(ModelListEntry::Section(section));
                entry_keys.push(ModelRowKey::Section(section));
            }
            for (i, m) in rest_in_list.iter().enumerate() {
                entries.push(make_model_entry("all", i, m));
                entry_keys.push(ModelRowKey::Model("all", (*m).clone()));
            }

            if !catalog_loading && filtered.is_empty() && !show_custom {
                let notice = catalog_error
                    .unwrap_or_else(|| labels.text("ai.chat.noMatchingModels").into());
                entry_keys.push(ModelRowKey::Notice(notice.clone()));
                entries.push(ModelListEntry::Notice(notice));
            }

            let enter_rt = rt_arc.clone();
            let enter_pid = active_provider_id.clone();
            let list_search_key = search_key.clone();
            let list_provider_id = active_provider_id;
            let first_visible=pinned_in_list.first().or_else(||recent_in_list.first()).or_else(||rest_in_list.first()).map(|s|(*s).clone());
            let enter_models = models;

            let mut pop=model_menu();

            if let Some(prov) = active_provider {
                let sw_rt = rt_arc.clone();
                pop = pop.child(
                    div()
                        .id("sp-ai-provider-switch").focusable().tab_index(0).role(Role::Button).aria_label(labels.text("ai.chat.selectProvider"))
                        .debug_selector(||"ai-model-providers".into())
                        .h(px(32.0))
                        .w_full()
                        .px(px(10.0))
                        .rounded(px(RADIUS_SM))
                        .cursor_pointer()
                        .hover(move |s| s.bg(t.list_item_hover_bg()))
                        .on_click(move |_, _, cx| {
                            sw_rt.lock().model_picker_providers_view = true;
                            cx.refresh_windows();
                        })
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            prov.badge(),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.0))
                                .text_color(t.foreground.alpha(0.88))
                                .child(prov.name.clone()),
                        )
                        .child(
                            Icon::new(IconName::ChevronRight)
                                .size(px(12.0))
                                .text_color(t.muted_foreground.alpha(0.55)),
                        ),
                );
            }

            if has_providers || external {
                pop = pop.child(
                    div()
                        .px(px(8.0))
                        .pb(px(4.0))
                        .capture_action(move|_: &gpui_kit::component::input::Enter,w,cx|{
                            let q=UiInputRegistry::value(w.window_handle().window_id(), &search_key,cx);
                            if let Some(next)=resolve_composer_enter_selection(&q,&enter_models,allow_manual,first_visible.as_deref()) {
                                UiInputRegistry::set_value(&search_key,"",w,cx);
                                enter_rt.lock().select_provider_model(enter_pid.clone(),next);
                                cx.refresh_windows();
                            }
                            w.prevent_default();cx.stop_propagation();
                        })
                        .child(
                            div().debug_selector(||"ai-model-search-field".into())
                                .h(px(28.0))
                                .w_full()
                                .px(px(8.0))
                                .rounded(px(RADIUS_MD))
                                .bg(t.muted.alpha(0.40))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    Icon::new(IconName::Search)
                                        .size(px(11.0))
                                        .text_color(t.muted_foreground.alpha(0.55)),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(px(12.0))
                                        .when(query.is_empty(), |el| el.opacity(0.45))
                                        .child(Input::new(&search_input).appearance(false)),
                                ),
                        ),
                );
            }

            let single_notice = if entries.len() == 1 {
                if let ModelListEntry::Notice(msg) = &entries[0] {
                    Some(msg.clone())
                } else {
                    None
                }
            } else {
                None
            };
            let model_viewport = window.use_keyed_state(
                SharedString::from(format!("{composer_key}.model-list-viewport")),
                cx,
                |_, _| ModelListViewport {
                    list: ListState::new(0, ListAlignment::Top, px(160.)),
                    keys: Vec::new(),
                },
            );
            let list_state = model_viewport.update(cx, |state, _| {
                let count = if single_notice.is_some() { 0 } else { entries.len() };
                if state.keys != entry_keys {
                    state.keys = entry_keys;
                    state.list.reset_with_uniform_height(count, px(32.));
                }
                state.list.clone()
            });

            let mut scroll_box = div()
                .id("sp-ai-model-list-scroll")
                .debug_selector(|| "ai-model-scroll-list".into())
                .w_full()
                .max_h(px(280.0))
                .flex()
                .flex_col();
            if let Some(notice) = single_notice {
                scroll_box = scroll_box.child(
                    div()
                        .px(px(10.0))
                        .py(px(8.0))
                        .text_size(px(11.0))
                        .text_color(t.muted_foreground.alpha(0.55))
                        .child(notice),
                );
            } else if !entries.is_empty() {
                let list_height = entries
                    .iter()
                    .map(|entry| match entry {
                        ModelListEntry::Section(_) => 20.0_f32,
                        ModelListEntry::Loading
                        | ModelListEntry::Custom(_)
                        | ModelListEntry::Model { .. }
                        | ModelListEntry::Notice(_) => 32.0_f32,
                    })
                    .sum::<f32>()
                    .min(280.0);
                let entries = Rc::new(entries);
                let list_rt = rt_arc.clone();
                scroll_box = scroll_box.child(
                    gpui_kit::list(list_state, move |item_idx, _, _| {
                        render_model_list_entry(
                            &entries[item_idx],
                            &list_provider_id,
                            &list_search_key,
                            &list_rt,
                            labels,
                            &t,
                        )
                    })
                    .h(px(list_height))
                    .w_full(),
                );
            }
            pop = pop.child(scroll_box);
            let show_preset_source=external && {
                let panel=rt_arc.lock();
                !panel.codex_model.restricts_picker(&panel.model_pref_scope)
            };
            if show_preset_source {
                let panel=rt_arc.lock();
                let catalog=&panel.harness_catalog;
                let source=labels.text(catalog.source());
                let refresh=labels.text("ai.chat.refreshModelList");
                let rt=rt_arc.clone();
                let mut footer=div().id("ai-model-source-presets").debug_selector(||"ai-model-source-presets".into())
                    .flex().items_center().justify_between().gap(px(6.))
                    .border_t_1().border_color(t.border.alpha(0.40)).px(px(10.)).py(px(4.))
                    .text_size(px(11.)).text_color(t.muted_foreground)
                    .tooltip(move|w,cx|netcatty_ui::controls::text_tooltip(source).build(w,cx))
                    .child(div().min_w_0().truncate().child(source));
                if catalog.loading {
                    footer=footer.child(labels.text("ai.chat.loadingModels"));
                } else if catalog.enabled() {
                    footer=footer.child(div().id("ai-refresh-agent-models").focusable().tab_index(0)
                        .role(Role::Button).aria_label(refresh).cursor_pointer().text_color(t.foreground)
                        .on_click(move |_, _, cx| {
                            let mut panel = rt.lock();
                            panel.settings_mtime = None;
                            panel.harness_catalog.force = true;
                            drop(panel);
                            cx.refresh_windows();
                        })
                        .child(refresh));
                }
                pop=pop.child(footer);
                if catalog.failed() && !catalog.loading {
                    pop=pop.child(div().px(px(10.)).pb(px(4.)).text_size(px(11.))
                        .text_color(t.muted_foreground).child(labels.text("ai.chat.modelCatalogWarning")));
                }
            }

            Some(
                anchored_menu_with_limit(pop, false, close_rt,Some(window.viewport_size().width-px(menu_width+8.))),
            )
        }

        // Official ComposerThinkingChip.tsx (`Provider default` + `CATTY_REASONING_LEVELS`)
        ActivePopover::Thinking => {
            let labels=netcatty_ui::i18n::Messages::current(cx);
            let mut rows: Vec<AnyElement> = Vec::new();
            let panel=rt_arc.lock();
            let external=(agent!=AiAgentKind::Catty).then(||panel.external_presets.iter().find(|p|p.matches(active_model_id))).flatten();
            let options:Vec<Option<String>>=if let Some(p)=external {
                p.thinking_levels.iter().cloned().map(Some).collect()
            } else {
                let levels=panel.active_provider().map(|p|p.reasoning_profile(active_model_id).levels).unwrap_or_default();
                std::iter::once(None).chain(levels.into_iter().map(|s|Some(s.to_string()))).collect()
            };
            let thinking_level=external.map_or(thinking_level,|p|p.level(active_model_id).unwrap_or_default());
            let external_base=external.map(|p|p.id.clone());
            drop(panel);
            for (idx, opt) in options.iter().map(Option::as_deref).enumerate() {
                let is_default = opt.is_none();
                let is_selected = match opt {
                    None => thinking_level.trim().is_empty(),
                    Some(lvl) => thinking_level.eq_ignore_ascii_case(lvl),
                };
                let target_val = opt.unwrap_or("").to_string();
                let label = match opt {
                    None => labels.text("ai.chat.thinkingDefault").to_string(),
                    Some("off")=>labels.text("ai.chat.thinkingOff").to_owned(),
                    Some(lvl) => format_composer_thinking_label(lvl),
                };
                let rt_sel = rt_arc.clone();
                let external_base=external_base.clone();

                rows.push(
                    div()
                        .id(("sp-ai-think-lvl", idx)).focusable().tab_index(0).role(Role::ListBoxOption).aria_selected(is_selected).debug_selector(move||format!("ai-thinking-option-{idx}"))
                        .w_full()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(RADIUS_SM))
                        .cursor_pointer()
                        .when(is_selected, |d| d.bg(t.list_item_active_bg()))
                        .when(!is_selected, |d| d.hover(move |s| s.bg(t.list_item_hover_bg())))
                        .on_click(move |_, _, cx| {
                            let mut g = rt_sel.lock();
                            if !is_selected {
                                if let Some(base)=&external_base {
                                    let model=format!("{base}/{target_val}");
                                    let scope=g.model_pref_scope.clone();
                                    if let Some(dir)=&g.settings_dir {
                                        if let Err(error)=model_prefs::save_external_model(dir,&scope,&model) {
                                            crate::chrome::overlays::toast_error(error.to_string(),None);
                                            return;
                                        }
                                    }
                                    g.settings_mtime=None;
                                    g.selected_model_id=model;
                                } else {g.select_thinking(&target_val);}
                            }
                            g.close_popovers();
                            drop(g);
                            cx.refresh_windows();
                        })
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(if is_selected {
                            Icon::new(IconName::Check)
                                .size(px(11.0))
                                .text_color(t.primary)
                                .into_any_element()
                        } else {
                            div().w(px(11.0)).flex_shrink_0().into_any_element()
                        })
                        .child(
                            Icon::new(if is_default {
                                IconName::CircleSlash
                            } else {
                                IconName::Brain
                            })
                            .size(px(12.0))
                            .text_color(if is_default {
                                t.muted_foreground.alpha(0.60)
                            } else {
                                t.violet().alpha(0.75)
                            }),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(t.foreground.alpha(0.85))
                                .child(label),
                        )
                        .into_any_element(),
                );
            }

            Some(
                anchored_menu_with_limit(NcPopover::new("sp-ai-think-popover", &t).non_deferred()
                            .width(148.0)
                            .p(0.0)
                            .child(div().id("ai-thinking-list").role(Role::ListBox).aria_label(labels.text("ai.chat.thinkingLevel")).py(px(4.)).children(rows)), false, close_rt,Some(window.viewport_size().width-px(168.+8.))),
            )
        }

        // Official ChatInput.tsx:1938-1966 (`Auto`, `Confirm`, `Observer` order + left Check + inline desc)
        ActivePopover::Permission => {
            let labels=netcatty_ui::i18n::Messages::current(cx);
            let modes = [
                (AiPermissionMode::Auto,AiPermissionTone::Auto,"ai.chat.permAutoDesc"),
                (AiPermissionMode::Confirm,AiPermissionTone::Confirm,"ai.chat.permConfirmDesc"),
                (AiPermissionMode::Observer,AiPermissionTone::Observer,"ai.chat.permObserverDesc"),
            ];
            let rows: Vec<AnyElement> = modes
                .into_iter()
                .enumerate()
                .map(|(idx, (mode,tone,desc))| {
                    let label=labels.text(tone.label_key());
                    let desc=labels.text(desc);
                    let selected = permission_mode == mode;
                    let d = dispatch.clone();
                    let rt_sel = rt_arc.clone();
                    div()
                        .id(("sp-ai-perm-opt", idx)).debug_selector(move||format!("ai-permission-{}",mode.setting()))
                        .focusable().tab_index(0).role(Role::ListBoxOption).aria_selected(selected)
                        .w_full()
                        .line_height(px(18.))
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(RADIUS_SM))
                        .cursor_pointer()
                        .when(selected, |d| d.bg(t.list_item_active_bg()))
                        .when(!selected, |d| d.hover(move |s| s.bg(t.list_item_hover_bg())))
                        .on_click(move |_, w, cx| {
                            rt_sel.lock().close_popovers();
                            d(SidePanelAction::AiSetPermissionMode(mode), w, cx);
                            cx.refresh_windows();
                        })
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(if selected {
                            Icon::new(IconName::Check)
                                .size(px(11.0))
                                .text_color(t.primary)
                                .into_any_element()
                        } else {
                            div().w(px(11.0)).flex_shrink_0().into_any_element()
                        })
                        .child(Icon::new(tone.icon()).size(px(12.)).text_color(tone.color()))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_row()
                                .items_baseline()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(12.0))
                                        .text_color(t.foreground.alpha(0.85))
                                        .child(label),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(11.0))
                                        .text_color(t.muted_foreground.alpha(0.50))
                                        .child(desc),
                                ),
                        )
                        .into_any_element()
                })
                .collect();

            Some(
                anchored_menu_with_limit(div().id("sp-ai-perm-popover").debug_selector(||"ai-permission-menu".into())
                    .role(Role::ListBox).aria_label(labels.text("ai.safety.permissionMode")).w((window.viewport_size().width-px(16.)).clamp(px(1.),px(200.)))
                    .py(px(4.)).rounded(px(8.)).border_1().border_color(t.border.alpha(0.5)).bg(t.popover).shadow_lg()
                    .children(rows), false, close_rt,Some(window.viewport_size().width-px(200.+8.))),
            )
        }

        // Official ChatInput.tsx:1651-1721 Attach (`+`) menu
        ActivePopover::Attach => {
            let rt_files=rt_arc.clone(); let rt_images=rt_arc.clone(); let rt_mention=rt_arc.clone();
            let mention_available=!rt_arc.lock().mention.hosts.is_empty();
            let labels=netcatty_ui::i18n::Messages::current(cx);
            let notes_rt=rt_arc.clone();
            let slash_rt = rt_arc.clone();
            let slash_key = composer_key.to_owned();
            let key=format!("{composer_key}.note-search");
            Some(
                anchored_menu(div().id("sp-ai-attach-popover").role(Role::Menu)
                    .w(px(170.)).rounded(px(8.)).border_1().border_color(t.border.alpha(0.5))
                    .bg(t.popover).shadow_lg().py(px(4.))
                    .child(div().px(px(12.)).py(px(4.)).text_size(px(10.)).text_color(t.muted_foreground.alpha(0.4)).child(labels.text("ai.chat.menuContext")))
                    .child(popover_action_row("sp-ai-att-files", IconName::FileText,labels.text("ai.chat.menuFiles"),false,&t,move |w,cx|attachments::pick_files(rt_files.clone(),false,w,cx)))
                    .child(popover_action_row("sp-ai-att-images", IconName::Image,labels.text("ai.chat.menuImage"),false,&t,move |w,cx|attachments::pick_files(rt_images.clone(),true,w,cx)))
                    .when(agent==AiAgentKind::Catty,|menu| menu.child(popover_action_row("ai-attach-note",IconName::BookOpen,labels.text("ai.chat.menuMentionNote"),has_mentionable_notes,&t,move |w,cx|note_picker::open(&key,&notes_rt,w,cx))))
                    .when(agent!=AiAgentKind::Catty,|menu|menu.child(div().id("ai-note-unavailable").px(px(12.)).py(px(6.))
                        .opacity(0.4).text_size(px(12.)).flex().items_center().gap(px(8.))
                        .tooltip(move |w,cx|netcatty_ui::controls::text_tooltip(labels.text("ai.chat.mentionNoteUnavailable")).build(w,cx))
                        .child(Icon::new(IconName::BookOpen).size(px(13.))).child(labels.text("ai.chat.menuMentionNote"))))
                            .child(popover_action_row(
                                "sp-ai-att-mention",
                                IconName::AtSign,
                                labels.text("ai.chat.menuMentionHost"),
                                mention_available,
                                &t,
                                move |_, cx| {
                                    mention::open(&mut rt_mention.lock());
                                    cx.refresh_windows();
                                },
                            ))
                    .child(popover_action_row(
                        "sp-ai-att-slash", IconName::MessageSquare, labels.text("ai.chat.menuSlashCommands"),
                        true, &t, move |w, cx| slash::open_menu(&mut slash_rt.lock(),agent,&slash_key,w,cx)
                    )), false, close_rt),
            )
        }

        // Official ChatInput.tsx:1442-1496 `@` Host Mention popover
        ActivePopover::Notes => Some(note_picker::render(composer_key,rt_arc,&t,window,cx)),
        ActivePopover::Mention => mention::render(rt_arc,composer_key.to_owned(),t,window),
        ActivePopover::Slash => Some(slash::menu(rt_arc,composer_key.to_owned(),submit,t,window,cx)),
    }
}

#[derive(Clone, PartialEq, Eq)]
enum ModelRowKey {
    Loading,
    Custom(String),
    Section(&'static str),
    Model(&'static str, String),
    Notice(String),
}

enum ModelListEntry {
    Loading,
    Custom(String),
    Section(&'static str),
    Model {
        prefix: &'static str,
        idx: usize,
        id: String,
        name: String,
        is_selected: bool,
        is_pinned: bool,
        supports_vision: bool,
    },
    Notice(String),
}

struct ModelListViewport {
    list: ListState,
    keys: Vec<ModelRowKey>,
}

fn render_model_list_entry(
    entry: &ModelListEntry,
    provider_id: &str,
    search_key: &str,
    rt_arc: &Arc<Mutex<LiveAiPanelRuntime>>,
    labels: netcatty_ui::i18n::Messages,
    ui: &UiTokens,
) -> AnyElement {
    let t = *ui;
    match entry {
        ModelListEntry::Loading => div()
            .id("ai-model-loading").debug_selector(|| "ai-model-loading".into())
            .px(px(10.)).h(px(32.)).w_full().flex().items_center().gap(px(6.))
            .text_size(px(11.)).text_color(t.muted_foreground.alpha(0.55))
            .child(Icon::new(IconName::LoaderCircle).size(px(11.)).with_animation(
                "model-catalog-spinner",
                Animation::new(std::time::Duration::from_secs(1)).repeat(),
                |icon, p| icon.rotate(percentage(p)),
            ))
            .child(labels.text("ai.chat.loadingModels"))
            .into_any_element(),
        ModelListEntry::Custom(custom_id) => {
            let custom_id = custom_id.clone();
            let custom_label = labels.format("ai.chat.useCustomModel", &[("id", &custom_id)]);
            let pid = provider_id.to_owned();
            let rt_c = rt_arc.clone();
            let custom_search = search_key.to_owned();
            div()
                .id("sp-ai-model-custom").focusable().tab_index(0).role(Role::Button)
                .aria_label(custom_label.clone()).debug_selector(|| "ai-model-custom".into())
                .h(px(32.0)).w_full().px(px(10.0)).rounded(px(RADIUS_SM)).cursor_pointer()
                .hover(move |s| s.bg(t.list_item_hover_bg()))
                .on_click(move |_, w, cx| {
                    UiInputRegistry::set_value(&custom_search, "", w, cx);
                    rt_c.lock().select_provider_model(pid.clone(), custom_id.clone());
                    cx.refresh_windows();
                })
                .flex().flex_row().items_center().gap(px(8.0))
                .child(Icon::new(IconName::Pin).size(px(11.0)).text_color(t.muted_foreground.alpha(0.6)))
                .child(div().flex_1().min_w_0().truncate().text_size(px(12.0)).text_color(t.foreground.alpha(0.85)).child(custom_label))
                .into_any_element()
        }
        ModelListEntry::Section(label) => section_label(label, &t),
        ModelListEntry::Notice(msg) => div()
            .w_full().px(px(10.0)).py(px(8.0)).text_size(px(11.0))
            .text_color(t.muted_foreground.alpha(0.55)).child(msg.clone()).into_any_element(),
        ModelListEntry::Model { prefix, idx, id, name, is_selected, is_pinned, supports_vision } => {
            let (id_prefix, idx, is_selected, is_pinned, supports_vision) =
                (*prefix, *idx, *is_selected, *is_pinned, *supports_vision);
            let row_search = search_key.to_owned();
            let model_owned = id.clone();
            let model_for_pin = id.clone();
            let pid = provider_id.to_owned();
            let pin_provider = pid.clone();
            let name = name.clone();
            let hint = name.clone();
            let rt_sel = rt_arc.clone();
            let rt_pin = rt_arc.clone();

            let select = div()
                .id((SharedString::from(format!("sp-ai-m-{id_prefix}-{idx}")), idx))
                .debug_selector(move || format!("ai-model-{id_prefix}-{idx}"))
                .focusable().tab_index(0).role(Role::ListBoxOption)
                .aria_selected(is_selected).aria_label(name.clone())
                .h(px(32.0)).w_full().pl(px(10.0)).pr(px(28.0)).rounded(px(RADIUS_SM)).cursor_pointer()
                .when(is_selected, |d| d.bg(t.list_item_active_bg()))
                .when(!is_selected, |d| d.hover(move |s| s.bg(t.list_item_hover_bg())))
                .on_click(move |_, w, cx| {
                    UiInputRegistry::set_value(&row_search, "", w, cx);
                    rt_sel.lock().select_provider_model(pid.clone(), model_owned.clone());
                    cx.refresh_windows();
                })
                .flex().flex_row().items_center().gap(px(8.0))
                .child(if is_selected {
                    Icon::new(IconName::Check).size(px(11.0)).text_color(t.primary).into_any_element()
                } else {
                    div().w(px(11.0)).flex_shrink_0().into_any_element()
                })
                .child(
                    div().flex_1().min_w_0().truncate().text_size(px(12.0)).text_color(t.foreground.alpha(0.88))
                        .id(("model-title", idx))
                        .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(hint.clone()).build(w, cx))
                        .child(name),
                )
                .when(supports_vision, |d| {
                    d.child(
                        div().id(("vision", idx))
                            .debug_selector(move || format!("ai-model-vision-{id_prefix}-{idx}"))
                            .flex_shrink_0().text_color(t.muted_foreground.alpha(0.45))
                            .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(labels.text("ai.vision.modelSupportsVision")).build(w, cx))
                            .child(Icon::new(IconName::Eye).size(px(10.))),
                    )
                });
            div()
                .id((SharedString::from(format!("sp-ai-row-{id_prefix}")), idx))
                .relative().w_full().h(px(32.)).flex_shrink_0().group("ai-model-row")
                .child(select)
                .child(
                    div()
                        .id((SharedString::from(format!("sp-ai-mpin-{id_prefix}-{idx}")), idx))
                        .debug_selector(move || format!("ai-model-pin-{id_prefix}-{idx}"))
                        .focusable().tab_index(0).role(Role::Button)
                        .aria_label(labels.text(if is_pinned { "ai.chat.unpinModel" } else { "ai.chat.pinModel" }))
                        .absolute().right(px(6.)).top(px(8.5)).size(px(15.)).flex().items_center().justify_center()
                        .when(!is_pinned, |d| d.opacity(0.).group_hover("ai-model-row", |s| s.opacity(1.)).focus(|s| s.opacity(1.)))
                        .rounded(px(4.0)).cursor_pointer()
                        .text_color(if is_pinned { gpui_kit::Hsla::from(rgb(0xfbbf24)).alpha(0.9) } else { t.muted_foreground.alpha(0.45) })
                        .when(!is_pinned, |el| el.hover(move |s| s.text_color(t.foreground.alpha(0.7))))
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            rt_pin.lock().model_preference(&pin_provider, &model_for_pin, true, false);
                            cx.refresh_windows();
                        })
                        .child(
                            div().size(px(11.))
                                .debug_selector(move || format!("ai-model-star-{}-{id_prefix}-{idx}", if is_pinned { "filled" } else { "outline" }))
                                .child(Icon::empty().path(if is_pinned { "icons/ai/star-filled.svg" } else { "icons/ai/star.svg" }).size(px(11.))),
                        ),
                )
                .into_any_element()
        }
    }
}

pub(super) fn section_label(label: &'static str, ui: &UiTokens) -> AnyElement {
    div()
        .w_full()
        .h(px(20.0))
        .px(px(10.0))
        .pt(px(4.0))
        .pb(px(2.0))
        .text_size(px(10.0))
        .line_height(px(14.0))
        .text_color(ui.muted_foreground.alpha(0.45))
        .child(label)
        .into_any_element()
}

pub(super) fn popover_action_row(
    id: &'static str,
    icon: IconName,
    label: &str,
    has_submenu: bool,
    ui: &UiTokens,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let t = *ui;
    div()
        .id(id)
        .debug_selector(move || id.into())
        .focusable().tab_index(0).role(Role::MenuItem)
        .w_full()
        .px(px(12.0))
        .py(px(6.0))
        .cursor_pointer()
        .hover(move |s| s.bg(t.list_item_hover_bg()))
        .on_click(move |_, w, cx| on_click(w, cx))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .text_size(px(12.0))
        .text_color(t.foreground.alpha(0.85))
        .child(
            Icon::new(icon)
                .size(px(13.0))
                .text_color(t.muted_foreground.alpha(0.65)),
        )
        .child(div().flex_1().min_w_0().truncate().child(label.to_string()))
        .when(has_submenu, |this| {
            this.child(
                Icon::new(IconName::ChevronRight)
                    .size(px(10.0))
                    .text_color(t.muted_foreground.alpha(0.50)),
            )
        })
        .into_any_element()
}

// ---------------------------------------------------------------------------
// Unit Tests (porting official AI panel & picker assertions)
// ---------------------------------------------------------------------------
