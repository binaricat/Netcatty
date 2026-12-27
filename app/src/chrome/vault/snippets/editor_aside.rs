use super::*;

fn snippet_card(label: impl Into<SharedString>, ui: &UiTokens, action: Option<NcButton>) -> Div {
    div().w_full().flex().flex_col().gap(px(8.)).p(px(12.))
        .rounded(px(10.)).border_1().border_color(ui.border.alpha(0.8))
        .bg(ui.card).shadow_sm()
        .child(div().flex().items_center().justify_between()
            .text_size(px(12.)).line_height(px(16.)).text_color(ui.muted_foreground)
            .font_weight(FontWeight::MEDIUM).child(label.into())
            .when_some(action, |row, button| row.child(button)))
}

pub(super) fn render_snippet_editor_aside<V: 'static>(input_owner: gpui_kit::WindowId,
    ui: &UiTokens,
    aside_width: f32,
    state: &SnippetsState,
    item: &SnippetItem,
    groups: &[HostGroup],
    ungrouped: &[HostEntry],
    on_action: impl Fn(&mut V, SnippetsAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let opts = state
        .editing_options(&item.id)
        .cloned()
        .unwrap_or_default();
    let is_script = item.kind.is_automation_script();
    let is_new = state.draft_for(&item.id).is_some_and(|d| d.is_new);
    let can_save = !item.name.trim().is_empty() && !item.code.trim().is_empty();
    let can_run = can_save && targets::target_count(Some(&opts), groups, ungrouped) > 0;
    let rev = state.editor_rev;

    let k_name = format!("{SNIPPETS_EDIT_PREFIX}{}.{rev}.name", item.id);
    let k_pkg = format!("{SNIPPETS_EDIT_PREFIX}{}.{rev}.pkg", item.id);
    let k_pat = format!("{SNIPPETS_EDIT_PREFIX}{}.{rev}.pat", item.id);
    let k_code = format!("{SNIPPETS_EDIT_PREFIX}{}.{rev}.code", item.id);

    let live_code = live_input_value(input_owner, &k_code, &item.code, cx);
    let detected_vars = extract_template_vars(&live_code);
    let line_count = live_code.split('\n').count().to_string();

    let id_for_name = item.id.clone();
    let on_name_change = view_text_callback(cx, on_action.clone(), move |val| {
        SnippetsAction::SetItemName(id_for_name.clone(), val)
    });
    let id_for_pkg = item.id.clone();
    let on_pkg_change = view_text_callback(cx, on_action.clone(), move |val| {
        SnippetsAction::SetItemPackage(id_for_pkg.clone(), val)
    });
    let id_for_pat = item.id.clone();
    let on_pat_change = view_text_callback(cx, on_action.clone(), move |val| {
        SnippetsAction::SetItemTriggerPattern(id_for_pat.clone(), val)
    });
    let id_del = item.id.clone();
    let id_trig = item.id.clone();
    let id_expand_hdr = item.id.clone();
    let id_no_autorun = item.id.clone();
    let id_multiline = item.id.clone();

    let weak_close = cx.entity().downgrade();
    let on_close = on_action.clone();
    let weak_del = cx.entity().downgrade();
    let on_del = on_action.clone();
    let weak_trig = cx.entity().downgrade();
    let on_trig = on_action.clone();
    let weak_run_hdr = cx.entity().downgrade();
    let on_run_hdr = on_action.clone();
    let weak_expand_hdr = cx.entity().downgrade();
    let on_expand_hdr = on_action.clone();
    let weak_run_footer = cx.entity().downgrade();
    let on_run_footer = on_action.clone();
    let weak_no_autorun = cx.entity().downgrade();
    let on_no_autorun = on_action.clone();
    let weak_multiline = cx.entity().downgrade();
    let on_multiline = on_action.clone();

    let messages_aside = Messages::current(cx);
    let mut panel = NcAsidePanel::new(
        "snippets-editor-aside",
        if is_new {
            messages_aside.text(if is_script { "snippets.panel.newAutomationTitle" } else { "snippets.panel.newTitle" })
        } else if is_script {
            messages_aside.text("snippets.panel.editAutomationTitle")
        } else {
            messages_aside.text("snippets.panel.editTitle")
        },
        ui,
    )
    .width(aside_width)
    .header_actions(
        div().flex().items_center().gap(px(4.0))
        .when(!is_new, |row| row.child(NcButton::new("snippets-aside-delete", ui)
            .variant(NcButtonVariant::Ghost)
            .size(NcButtonSize::IconSm)
            .icon(IconName::Trash)
            .text_colors(ui.destructive,ui.destructive)
            .accessibility_label(messages_aside.text("common.delete"))
            .on_click(move |_, window, cx| {
                if let Some(view) = weak_del.upgrade() {
                    let cb = on_del.clone();
                    let id = id_del.clone();
                    view.update(cx, |v, cx| {
                        cb(v, SnippetsAction::RequestDeleteItem(id), window, cx);
                    });
                }
            })))
        .child(targets::save_button(ui, on_action.clone(), cx).disabled(!can_save)),
    )
    .on_close(move |_, window, cx| {
        UiInputRegistry::remove_prefix(window.window_handle().window_id(), SNIPPETS_EDIT_PREFIX, cx);
        if let Some(view) = weak_close.upgrade() {
            let cb = on_close.clone();
            view.update(cx, |v, cx| {
                cb(v, SnippetsAction::CloseEditor, window, cx);
            });
        }
    })
    .footer(div().w_full().child(
        NcButton::new("snippets-aside-primary-cta", ui)
            .full_width()
            .disabled(!can_save)
            .variant(NcButtonVariant::Default)
            .size(NcButtonSize::Default)

            .label(messages_aside.text(if can_run { "snippets.variables.run" } else { "common.save" }))
            .on_click(move |_, window, cx| {
                UiInputRegistry::remove_prefix(window.window_handle().window_id(), SNIPPETS_RUNVAR_PREFIX, cx);
                if let Some(view) = weak_run_footer.upgrade() {
                    let cb = on_run_footer.clone();
                    view.update(cx, |v, cx| {
                        cb(v, if can_run { SnippetsAction::SaveAndRun } else { SnippetsAction::SaveEditor }, window, cx);
                    });
                }
            })),
    );

    // 1. Snippet-only Description (Label) card (`SnippetsRightPanel.tsx:199-210`)
    if !is_script {
        panel = panel.child(
            snippet_card(messages_aside.text("snippets.field.description"), ui, None).child(
                div().debug_selector(|| "snippet-draft-name".into()).child(VaultLiveInput::new(k_name.clone(), item.name.clone(), messages_aside.text("snippets.field.descriptionPlaceholder"), ui)
                    .size(NcInputSize::Default)
                    .on_change(on_name_change.clone())),
            ),
        );
    }

    // 2. Package card (`SnippetsRightPanel.tsx:212-236`)
    panel = panel.child(
        snippet_card(messages_aside.text("snippets.field.package"), ui, None)
            .child(package_picker::PackagePicker {
                key: k_pkg,
                selected: item.package_path.clone(),
                options: state.package_choices(),
                ui: *ui,
                on_select: on_pkg_change,
            }),
    );

    // 3. Body: Official Automation Script (`ScriptEditorPanel.tsx` + `ScriptMetaFields.tsx`)
    //    vs Official Code Snippet (`SnippetScriptEditor.tsx` — ZERO Language switcher, ZERO Python!).
    if is_script {
        let description_id = item.id.clone();
        let description = state.draft_for(&item.id).and_then(|d| d.description.clone()).unwrap_or_default();
        // Match ScriptMetaFields' inline label baseline. Editor controls already
        // include their own insets, so only add the remaining padding outside.
        let field = |label: &'static str| {
            div().w_full().flex().flex_col().gap(px(6.)).child(
                div().relative().top(px(4.)).text_size(px(12.)).line_height(px(18.)).font_weight(FontWeight::MEDIUM)
                    .text_color(ui.muted_foreground).child(messages_aside.text(label))
            )
        };
        let mut meta_card = div().flex().flex_col().gap(px(12.)).w_full().flex_shrink_0()
            .child(
                field("scripts.meta.name").child(
                    VaultLiveInput::new(k_name, item.name.clone(), messages_aside.text("scripts.recording.namePlaceholder"), ui)
                        .size(NcInputSize::Sm)
                        .typography(14., 2.)
                        .on_change(on_name_change),
                ),
            )
            .child(
                field("scripts.meta.description").child(
                    div().debug_selector(|| "snippet-script-description".into()).child(
                        VaultLiveTextarea::new(
                            format!("{SNIPPETS_EDIT_PREFIX}{}.{rev}.description", item.id),
                            description, messages_aside.text("scripts.meta.descriptionPlaceholder"), ui,
                        ).min_h(58.).max_h(58.).typography(14., 2., 2.)
                        .on_change(view_text_callback(cx, on_action.clone(), move |val| {
                            SnippetsAction::SetItemDescription(description_id.clone(), val)
                        })),
                    ),
                ),
            )
            .child(
                div().w(px(if item.trigger == ScriptTrigger::OnOutput { 192. } else { 168. })).max_w_full().child(
                    field("scripts.meta.trigger").child({
                            let open = state.draft_for(&item.id).is_some_and(|d| d.trigger_menu);
                            let label = |trigger| messages_aside.text(match trigger {
                                ScriptTrigger::Manual => "scripts.trigger.manual",
                                ScriptTrigger::OnConnect => "scripts.trigger.onConnect",
                                ScriptTrigger::OnOutput => "scripts.trigger.onOutput",
                            });
                            let toggle = on_action.clone();
                            let close = on_action.clone();
                            let weak = cx.entity().downgrade();
                            let popup = open.then(|| {
                                NcSelectPopover::new("snippet-trigger-menu",
                                    ScriptTrigger::ALL.iter().map(|&t| NcSelectOption::new(t.label(), label(t))).collect(), ui)
                                    .selected(item.trigger.label())
                                    .on_close(move |w, cx| {
                                        let _ = weak.update(cx, |v, cx| close(v, SnippetsAction::TriggerMenu(false), w, cx));
                                    })
                                    .on_select(move |sel, w, cx| {
                                        let trig = ScriptTrigger::from_label(sel.as_ref());
                                        let _ = weak_trig.update(cx, |v, cx| {
                                            on_trig(v, SnippetsAction::SetItemTrigger(id_trig.clone(), trig), w, cx);
                                        });
                                    })
                            });
                            NcSelectTrigger::new("snippet-trigger", label(item.trigger), ui)
                                .h(36.).open(open)
                                .on_click(cx.listener(move |v, _, w, cx| toggle(v, SnippetsAction::TriggerMenu(!open), w, cx)))
                                .with_popover(popup)
                        }),
                ),
            );

        if item.trigger == ScriptTrigger::OnOutput {
            meta_card = meta_card.child(
                field("scripts.meta.triggerPattern").child(
                        div().w_full().flex().flex_col().gap(px(6.))
                            .child(div().w_full().debug_selector(|| "snippet-output-pattern".into())
                                .child(VaultLiveInput::new(k_pat, opts.trigger_pattern.clone(), "sudo.*password", ui)
                                    .size(NcInputSize::Sm)
                                    .monospace(true)
                                    .typography(12., 2.)
                                    .on_change(on_pat_change)))
                            .child(div().text_size(px(11.)).line_height(px(17.875))
                                .text_color(ui.muted_foreground)
                                .child(messages_aside.text("scripts.trigger.onOutputHint"))),
                    ),
            );
        }
        panel = panel.child(meta_card);

        // JavaScript Code editor (`ScriptEditorPanel.tsx:96-160`)
        let run_hint = messages_aside.text("scripts.actions.runNowHint");
        let open_editor_hint = messages_aside.text("scripts.actions.openEditorHint");
        let open_editor_label = messages_aside.text("scripts.actions.openEditor");
        let run_now_label = messages_aside.text("scripts.actions.runNow");
        panel = panel.child(
            div().w_full().flex().flex_col().gap(px(6.)).flex_shrink_0()
                .child(
                    div().h(px(28.)).text_color(ui.muted_foreground)
                        .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child(messages_aside.text("scripts.meta.code")))
                        .child(div().flex_1().min_w_0().truncate().text_size(px(10.)).text_color(ui.muted_foreground.alpha(0.8))
                            .child(messages_aside.format("scripts.editor.lineCount", &[("count", &line_count)])))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .when(!live_code.trim().is_empty() && targets::target_count(Some(&opts), groups, ungrouped) > 0, |bar| bar.child(
                            div()
                                .id("snippets-aside-run-now-tip")
                                .tooltip(move |w, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new(run_hint).build(w, cx)
                                })
                                .child(
                                    NcButton::new("snippets-aside-run-now", ui)
                                        .variant(NcButtonVariant::Ghost)
                                        .size(NcButtonSize::Xs)
                                        .height(px(28.))
                                        .icon_size(px(13.))
                                        .text_colors(ui.muted_foreground, ui.foreground)
                                        .icon(IconName::Play)
                                        .label(run_now_label)
                                        .on_click(move |_, window, cx| {
                                            UiInputRegistry::remove_prefix(window.window_handle().window_id(), SNIPPETS_RUNVAR_PREFIX, cx);
                                            if let Some(view) = weak_run_hdr.upgrade() {
                                                let cb = on_run_hdr.clone();
                                                view.update(cx, |v, cx| {
                                                    cb(v, SnippetsAction::RunScriptDraft, window, cx);
                                                });
                                            }
                                        }),
                                ),
                        ))
                        .child(
                            div()
                                .id("snippets-aside-open-editor-tip")
                                .tooltip(move |w, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new(open_editor_hint).build(w, cx)
                                })
                                .child(
                                    NcButton::new("snippets-aside-open-editor", ui)
                                        .variant(NcButtonVariant::Ghost)
                                        .size(NcButtonSize::Xs)
                                        .height(px(28.))
                                        .icon_size(px(13.))
                                        .text_colors(ui.muted_foreground, ui.foreground)
                                        .icon(IconName::Maximize2)
                                        .label(open_editor_label)
                                        .on_click(move |_, window, cx| {
                                            if let Some(view) = weak_expand_hdr.upgrade() {
                                                let cb = on_expand_hdr.clone();
                                                let id = id_expand_hdr.clone();
                                                view.update(cx, |v, cx| {
                                                    cb(v, SnippetsAction::ExpandScriptEditor(id), window, cx);
                                                });
                                            }
                                        }),
                                ),
                        ),
                )
                .child(
                    command_editor::command_editor(state, item, ui, on_action.clone(), cx),
                ),
        );
    } else {
        // Code Snippet editor (`SnippetsRightPanel.tsx:248-279`)
        panel = panel.child(
            snippet_card(messages_aside.text("snippets.field.scriptRequired"), ui,
                Some(command_editor::expand_button(item, rev, ui, on_action.clone(), cx)))
                .when(!state.command_expanded, |card| {
                    card.child(command_editor::command_editor(state, item, ui, on_action.clone(), cx))
                })
                .when(state.command_expanded, |card| card.child(command_editor::inline_preview(item, state.command_height, ui)))
                .child(
                    div()
                        .text_size(px(11.0))
                        .line_height(px(18.))
                        .text_color(ui.muted_foreground)
                        .child(messages_aside.text("snippets.field.variablesHelp")),
                )
                .when(!detected_vars.is_empty(), |card| {
                    card.child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.0)).pt(px(2.))
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(ui.muted_foreground)
                                    .child(format!("{}:", messages_aside.text("snippets.field.variablesDetected").trim_end_matches([':','：']))),
                            )
                            .children(detected_vars.into_iter().map(|(var, def)| {
                                div().flex().items_center().max_w_full().gap(px(4.))
                                    .px(px(8.)).py(px(2.)).rounded_full().bg(ui.primary.alpha(0.10))
                                    .text_size(px(10.)).line_height(px(15.))
                                    .child(div().min_w_0().truncate().font_family(MONO_FONT_FAMILY)
                                        .text_color(ui.primary).child(var))
                                    .when(!def.is_empty(), |chip| {
                                        let default = messages_aside.format("snippets.field.variableDefault", &[("value", def.as_str())]);
                                        chip.child(div().min_w_0().truncate().text_color(ui.muted_foreground)
                                            .child(format!("({default})")))
                                    })
                            })),
                    )
                }),
        );
    }

    panel=panel.child(render_target_section(ui,state,item,groups,ungrouped,false,on_action.clone(),cx));

    // 5. Snippet-only options (`SnippetsRightPanel.tsx:296-378`): noAutoRun, Multi-line run mode, Shortkey
    if !is_script {
        panel = panel
            .child(
                div()
                    .px(px(4.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        NcCheckbox::new("snippets-aside-no-autorun", opts.no_auto_run, ui)
                            .on_change(move |_, window, cx| {
                                if let Some(view) = weak_no_autorun.upgrade() {
                                    let cb = on_no_autorun.clone();
                                    let id = id_no_autorun.clone();
                                    view.update(cx, |v, cx| {
                                        cb(v, SnippetsAction::ToggleNoAutoRun(id), window, cx);
                                    });
                                }
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(ui.muted_foreground)
                            .child(messages_aside.text("snippets.field.noAutoRun")),
                    ),
            )
            .child(
                snippet_card(messages_aside.text("snippets.field.multiLineRunMode"), ui, None)
                    .child({
                        let line_by_line = opts.line_by_line;
                        crate::chrome::vault::aside::choice::host_choice(
                            "snippets-aside-multiline-select",
                            40.,
                            if line_by_line { "lineDelay" } else { "paste" }.to_owned(),
                            vec![
                                ("paste".to_owned(), messages_aside.text("snippets.field.multiLineRunMode.paste").to_owned()),
                                ("lineDelay".to_owned(), messages_aside.text("snippets.field.multiLineRunMode.lineDelay").to_owned()),
                            ],
                            &ui,
                            move |sel, window, cx| {
                                let want_delay = sel == "lineDelay";
                                if want_delay != line_by_line {
                                    if let Some(view) = weak_multiline.upgrade() {
                                        let cb = on_multiline.clone();
                                        let id = id_multiline.clone();
                                        view.update(cx, |v, cx| {
                                            cb(
                                                v,
                                                SnippetsAction::ToggleMultiLineDelay(id),
                                                window,
                                                cx,
                                            );
                                        });
                                    }
                                }
                            },
                        )
                    })
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(ui.muted_foreground)
                            .child(messages_aside.text("snippets.field.multiLineRunModeHint")),
                    ),
            )
            .child(render_shortkey_card(ui, state, opts.shortkey.as_deref(), on_action, cx));
    }

    panel
}

pub(super) fn render_shortkey_card<V: 'static>(
    ui: &UiTokens,
    state: &SnippetsState,
    saved: Option<&str>,
    on_action: impl Fn(&mut V, SnippetsAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let messages = Messages::current(cx);
    let shortkey = state.visible_shortkey(saved);
    let recording = state.recording_shortkey;
    let label = if recording {
        messages.text("snippets.shortkey.recording")
    } else {
        shortkey.unwrap_or_else(|| messages.text("snippets.shortkey.placeholder"))
    }.to_owned();
    let mut card = NcSectionCard::new(messages.text("snippets.field.shortkey"), ui);
    if shortkey.is_some() {
        let clear = messages.text("snippets.shortkey.clear");
        let weak = cx.weak_entity();
        let on_clear = on_action.clone();
        card = card.header_action(div().id("vault-snippet-clear-shortkey-hint")
            .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(clear).build(w, cx))
            .child(NcButton::new("vault-snippet-clear-shortkey", ui)
                .variant(NcButtonVariant::Ghost)
                .size(NcButtonSize::IconXs)
                .height(px(24.0))
                .icon(IconName::RotateCcw)
                .icon_size(px(12.0))
                .accessibility_label(clear)
                .on_click(move |_, w, cx| {
                    let _ = weak.update(cx, |v, cx| on_clear(v, SnippetsAction::ClearShortkey, w, cx));
                })));
    }
    let weak = cx.weak_entity();
    let hover_border = ui.primary.alpha(0.5);
    let recorder = div().id("vault-snippet-record-shortkey")
        .role(Role::Button)
        .aria_label(label.clone())
        .aria_toggled(recording.into())
        .focusable()
        .tab_index(0)
        .w_full()
        .h(px(40.0))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(8.0))
        .px(px(12.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(if recording { ui.primary } else { ui.border })
        .bg(if recording { ui.primary.alpha(0.1) } else { ui.background })
        .hover(move |e| e.border_color(hover_border))
        .cursor_pointer()
        .font_family(MONO_FONT_FAMILY)
        .text_size(px(14.0))
        .child(Icon::new(IconName::Keyboard).size(px(14.0)).text_color(ui.muted_foreground))
        .child(div().min_w_0().truncate().child(label))
        .on_click(move |_, w, cx| {
            let _ = weak.update(cx, |v, cx| on_action(v, SnippetsAction::RecordShortkey, w, cx));
        });
    card = card.child(recorder);
    if let Some(error) = &state.shortkey_error {
        card = card.child(div().id("vault-snippet-shortkey-error")
            .role(Role::Paragraph)
            .aria_label(error.clone())
            .text_size(px(12.0))
            .text_color(ui.destructive)
            .child(error.clone()));
    }
    card.child(div().text_size(px(11.0)).text_color(ui.muted_foreground)
        .child(messages.text("snippets.shortkey.hint")))
}
