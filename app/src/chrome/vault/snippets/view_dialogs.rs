use super::*;
use gpui_kit::component::input::{Input, InputEvent};
use std::rc::Rc;

/// Focused-aware variable input for `snippets-run-modal` with unclipped 4-sided focus highlight
/// and full-height inner text box (zero vertical caret/selection clipping).
#[derive(IntoElement)]
struct SnippetRunVarInput {
    key: SharedString,
    debug_id: SharedString,
    initial: SharedString,
    placeholder: SharedString,
    tokens: UiTokens,
    invalid: bool,
    auto_focus: bool,
    on_submit: Rc<dyn Fn(&mut Window, &mut App)>,
    on_change: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
}

impl RenderOnce for SnippetRunVarInput {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let owner = window.window_handle().window_id();
        let existed = UiInputRegistry::contains(owner, &self.key, cx);
        let state = UiInputRegistry::ensure(&self.key, &self.initial, &self.placeholder, window, cx);
        if state.read(cx).presentation().placeholder() != &self.placeholder {
            state.update(cx, |input, cx| input.set_placeholder(self.placeholder, window, cx));
        }
        if !existed {
            let wh = window.window_handle();
            let on_change = self.on_change;
            cx.subscribe(&state, move |entity, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let cb = on_change.clone();
                    let val = entity.read(cx).value().to_string();
                    cx.defer(move |cx| {
                        let _ = wh.update(cx, |_, window, cx| cb(val, window, cx));
                    });
                }
            })
            .detach();
            if self.auto_focus {
                state.read(cx).focus_handle(cx).focus(window, cx);
            }
        }

        let t = self.tokens;
        let focused = state.read(cx).focus_handle(cx).is_focused(window);
        let border_col = if self.invalid {
            t.destructive
        } else if focused {
            t.ring
        } else {
            t.input
        };
        let ring_col = if self.invalid { t.destructive } else { t.ring };
        let debug_id = self.debug_id;
        let input = state.clone();
        div()
            .w_full()
            .h(px(40.0))
            .px(px(12.0))
            .rounded(px(RADIUS_MD))
            .border_1()
            .border_color(border_col)
            .bg(t.background)
            .when(focused, |el| {
                el.shadow(vec![
                    BoxShadow::new(px(0.0), px(0.0), ring_col.alpha(0.30))
                        .spread_radius(px(2.0)),
                ])
            })
            .flex()
            .flex_row()
            .items_center()
            .text_size(px(14.0))
            .text_color(t.foreground)
            .debug_selector(move || debug_id.to_string())
            .capture_key_down(move |event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "enter" && !event.keystroke.modifiers.shift
                    && !input.read(cx).is_composing()
                {
                    window.prevent_default();
                    cx.stop_propagation();
                    (self.on_submit)(window, cx);
                }
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(22.))
                    .child(
                        Input::new(&state)
                            .appearance(false)
                            .h_full()
                            .p_0()
                            .text_size(px(14.0)),
                    ),
            )
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn attach_snippets_dialogs<V: 'static>(
    root: Stateful<Div>,
    input_owner: gpui_kit::WindowId,
    tokens: &NetcattyTokens,
    ui: &UiTokens,
    state: &SnippetsState,
    fg: Hsla,
    muted: Hsla,
    groups: &[HostGroup],
    ungrouped: &[HostEntry],
    on_action: impl Fn(&mut V, SnippetsAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    root
        // New Package Dialog with real NcInput
        .when(state.new_package_dialog_open, |this| {
            let messages = Messages::current(cx);
            let parent = state.selected_package.as_deref().unwrap_or(messages.text("snippets.packageDialog.root"));
            let k_pkg = format!("{SNIPPETS_NEWPKG_PREFIX}{}.name", state.new_package_rev);
            let k_pkg_ok = k_pkg.clone();
            let weak_cancel = cx.entity().downgrade();
            let on_cancel = on_action.clone();
            let weak_close = cx.entity().downgrade();
            let on_close = on_action.clone();
            let weak_create = cx.entity().downgrade();
            let on_create = on_action.clone();
            let on_submit = view_text_callback(
                cx,
                on_action.clone(),
                SnippetsAction::CreatePackageWithName,
            );

            this.child(
                NcDialog::new("snippets-new-pkg-dialog", messages.text("snippets.packageDialog.title"), &ui)
                    .description(messages.format("snippets.packageDialog.parent", &[("parent", parent)]))
                    .width(384.0)
                    .on_close(move |_, window, cx| {
                        UiInputRegistry::remove_prefix(window.window_handle().window_id(), SNIPPETS_NEWPKG_PREFIX, cx);
                        if let Some(view) = weak_close.upgrade() {
                            let cb = on_close.clone();
                            view.update(cx, |v, cx| {
                                cb(v, SnippetsAction::CloseNewPackageDialog, window, cx);
                            });
                        }
                    })
                    .child(
                        NcField::new(messages.text("field.name"), &ui).control(
                            package_picker::NewPackageInput {
                                key: k_pkg.clone(),
                                input: VaultLiveInput::new(k_pkg, "", messages.text("snippets.packageDialog.placeholder"), &ui)
                                    .size(NcInputSize::Sm)
                                    .on_submit(on_submit),
                            },
                        ),
                    )
                    .child(div().text_size(px(11.)).text_color(muted).child(messages.text("snippets.packageDialog.hint")))
                    .footer(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                NcButton::new("snippets-newpkg-cancel", &ui)
                                    .variant(NcButtonVariant::Outline)
                                    .size(NcButtonSize::Sm)
                                    .label(messages.text("common.cancel"))
                                    .on_click(move |_, window, cx| {
                                        UiInputRegistry::remove_prefix(window.window_handle().window_id(), SNIPPETS_NEWPKG_PREFIX, cx);
                                        if let Some(view) = weak_cancel.upgrade() {
                                            let cb = on_cancel.clone();
                                            view.update(cx, |v, cx| {
                                                cb(
                                                    v,
                                                    SnippetsAction::CloseNewPackageDialog,
                                                    window,
                                                    cx,
                                                );
                                            });
                                        }
                                    }),
                            )
                            .child(
                                NcButton::new("snippets-newpkg-create", &ui)
                                    .variant(NcButtonVariant::Default)
                                    .size(NcButtonSize::Sm)
                                    .icon(IconName::FolderPlus)
                                    .label(messages.text("common.create"))
                                    .on_click(move |_, window, cx| {
                                        let name = UiInputRegistry::value(window.window_handle().window_id(), &k_pkg_ok, cx);
                                        if let Some(view) = weak_create.upgrade() {
                                            let cb = on_create.clone();
                                            view.update(cx, |v, cx| {
                                                cb(
                                                    v,
                                                    SnippetsAction::CreatePackageWithName(name),
                                                    window,
                                                    cx,
                                                );
                                            });
                                        }
                                    }),
                            ),
                    ),
            )
        })
        // REAL `{{var}}` Variable Prompt NcDialog before running
        .when_some(state.run_modal_item_id.as_ref(), |this, run_id| {
            let item_opt = state.items.iter().find(|i| i.id == *run_id);
            let title = item_opt
                .map(|i| format!("Run \"{}\"", i.name))
                .unwrap_or_else(|| "Run Script".into());
            let raw_code = item_opt.map(|i| i.code.as_str()).unwrap_or("");
            let is_script = item_opt.is_some_and(|item| item.kind.is_automation_script());
            let template = netcatty_domain::snippet_parameters::Template::parse(if is_script { "" } else { raw_code });
            let rev = state.run_modal_rev;

            // Collect live variable values from UiInputRegistry for real-time preview!
            let mut live_values = state.run_var_values.clone();
            for param in &template.parameters {
                let var_name = &param.name;
                let default_val = param.default.as_deref().unwrap_or_default();
                let k = format!("{SNIPPETS_RUNVAR_PREFIX}{rev}.{var_name}");
                let val = live_input_value(input_owner,
                    &k,
                    state
                        .run_var_values
                        .get(var_name)
                        .map(String::as_str)
                        .unwrap_or(default_val),
                    cx,
                );
                live_values.insert(var_name.clone(), val);
            }
            // Keep execution boundaries visible, including blank lines and indentation.
            let (resolved_preview, vars_valid) = if is_script {
                (raw_code.to_owned(), true)
            } else {
                template.preview(&live_values)
            };
            // A library command runs its saved snapshot. An editor for the same
            // command may still have uncommitted changes to its target list.
            let options = if is_script {
                state.editing_options(run_id)
            } else {
                state.item_options.get(run_id)
            };
            let count = targets::target_count(options, groups, ungrouped);
            let can_run = count > 0
                && vars_valid
                && item_opt.is_some_and(|item| !item.code.trim().is_empty());
            let run_id_ok = run_id.clone();
            let weak_close = cx.entity().downgrade();
            let on_close_run = on_action.clone();
            let weak_cancel = cx.entity().downgrade();
            let on_cancel_run = on_action.clone();
            let weak_confirm = cx.entity().downgrade();
            let on_confirm = on_action.clone();
            let submit: Rc<dyn Fn(&mut Window, &mut App)> = Rc::new(move |window, cx| {
                if !can_run { return; }
                if let Some(view) = weak_confirm.upgrade() {
                    UiInputRegistry::remove_prefix(window.window_handle().window_id(), SNIPPETS_RUNVAR_PREFIX, cx);
                    view.update(cx, |v, cx| {
                        on_confirm(v, SnippetsAction::ConfirmMultiHostRun(run_id_ok.clone()), window, cx);
                    });
                }
            });

            let messages = crate::chrome::i18n::Messages::current(cx);
            let var_inputs: Vec<AnyElement> = template.parameters
                .iter()
                .enumerate()
                .map(|(idx, param)| {
                    let var_name = &param.name;
                    let default_val = param.default.as_deref().unwrap_or_default();
                    let k = format!("{SNIPPETS_RUNVAR_PREFIX}{rev}.{var_name}");
                    let initial = state
                        .run_var_values
                        .get(var_name)
                        .cloned()
                        .unwrap_or_else(|| default_val.to_owned());
                    let live_val = live_values.get(var_name).map(String::as_str).unwrap_or("");
                    let missing_required = param.default.is_none() && live_val.trim().is_empty();
                    let v_name = var_name.clone();
                    let on_var_change = view_text_callback(cx, on_action.clone(), move |val| {
                        SnippetsAction::SetRunVarValue {
                            name: v_name.clone(),
                            value: val,
                        }
                    });
                    let placeholder: SharedString = if param.default.is_none() {
                        messages.text("snippets.variables.placeholder").into()
                    } else {
                        messages
                            .format(
                                "snippets.variables.placeholderDefault",
                                &[("value", default_val)],
                            )
                            .into()
                    };
                    let mut field = NcField::new(var_name.clone(), &ui)
                        .control(SnippetRunVarInput {
                            key: k.into(),
                            debug_id: format!("snippet-run-var-{var_name}").into(),
                            initial: initial.into(),
                            placeholder,
                            tokens: *ui,
                            invalid: missing_required,
                            auto_focus: idx == 0,
                            on_submit: submit.clone(),
                            on_change: on_var_change,
                        });
                    if missing_required {
                        field = field.error(messages.text("snippets.variables.required"));
                    }
                    field.into_any_element()
                })
                .collect();

            let title = if var_inputs.is_empty() {
                title
            } else {
                messages.text("snippets.variables.dialogTitle").to_owned()
            };
            let description = if count == 0 {
                messages.text("scripts.actions.noRunnableHosts").to_owned()
            } else if !var_inputs.is_empty() {
                messages.format("snippets.variables.dialogDesc", &[
                    ("label", item_opt.map_or("", |item| item.name.as_str()))
                ])
            } else {
                messages.text("scripts.actions.runNowHint").to_owned()
            };
            let mut dialog = NcDialog::new("snippets-run-modal", title, &ui)
                .shadcn_layout()
                .content_padding(0., 19., 0., 19.)
                .backdrop_alpha(0.)
                .description(description)
                .when(var_inputs.is_empty(), |d| d.child(
                    div()
                        .debug_selector(move || format!("snippet-run-target-count-{count}"))
                        .text_xs()
                        .text_color(ui.muted_foreground)
                        .child(messages.format("monitor.selectedCount", &[("count", &count.to_string())])),
                ))
                .width(520.0)
                .on_close(move |_, window, cx| {
                    UiInputRegistry::remove_prefix(window.window_handle().window_id(), SNIPPETS_RUNVAR_PREFIX, cx);
                    if let Some(view) = weak_close.upgrade() {
                        let cb = on_close_run.clone();
                        view.update(cx, |v, cx| {
                            cb(v, SnippetsAction::CloseRunModal, window, cx);
                        });
                    }
                });

            if !var_inputs.is_empty() {
                dialog = dialog.child(
                    div()
                        .w_full()
                        .debug_selector(|| "snippet-run-vars-card".into())
                        .flex()
                        .flex_col()
                        .gap(px(14.0))
                        .px(px(5.0))
                        .pb(px(5.0))
                        .child(
                            div()
                                .debug_selector(move || format!("snippet-run-target-count-{count}"))
                                .text_size(px(12.0))
                                .line_height(px(16.0))
                                .text_color(muted)
                                .child(messages.text("snippets.variables.hint")),
                        )
                        .children(var_inputs),
                );
            }

            dialog = dialog
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .px(px(5.))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(muted)
                                .child(messages.text("snippets.variables.preview")),
                        )
                        .child(
                            div()
                                .id("snippets-run-preview")
                                .debug_selector(|| "snippets-run-preview".into())
                                .w_full()
                                .max_h(px(128.0))
                                .overflow_y_scroll()
                                .p(px(12.0))
                                .rounded(px(RADIUS_MD))
                                .bg(ui.muted.alpha(0.30))
                                .border_1()
                                .border_color(ui.border.alpha(0.65))
                                .font_family(MONO_FONT_FAMILY)
                                .text_size(px(12.0))
                                .line_height(px(18.0))
                                .text_color(fg)
                                .child(resolved_preview),
                        ),
                )
                .footer(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            NcButton::new("snippets-run-cancel", &ui)
                                .variant(NcButtonVariant::Ghost)
                                .size(NcButtonSize::Default)
                                .label(messages.text("common.cancel"))
                                .on_click(move |_, window, cx| {
                                    UiInputRegistry::remove_prefix(window.window_handle().window_id(), SNIPPETS_RUNVAR_PREFIX, cx);
                                    if let Some(view) = weak_cancel.upgrade() {
                                        let cb = on_cancel_run.clone();
                                        view.update(cx, |v, cx| {
                                            cb(v, SnippetsAction::CloseRunModal, window, cx);
                                        });
                                    }
                                }),
                        )
                        .child(
                            NcButton::new("snippets-run-confirm", &ui)
                                .disabled(!can_run)
                                .variant(NcButtonVariant::Default)
                                .size(NcButtonSize::Default)
                                .label(messages.text("snippets.variables.run"))
                                .on_click(move |_, window, cx| submit(window, cx)),
                        ),
                );

            this.child(dialog)
        })
        // Snippet Import Dialog (`SnippetsManager.tsx:259-373`)
        .when(state.import_dialog_open, |this| {
            let messages = Messages::current(cx);
            let weak_close = cx.entity().downgrade();
            let on_close = on_action.clone();
            let weak_cancel = cx.entity().downgrade();
            let on_cancel = on_action.clone();
            let weak_dl = cx.entity().downgrade();
            let on_dl = on_action.clone();
            let weak_choose = cx.entity().downgrade();
            let on_choose = on_action.clone();
            let weak_skip = cx.entity().downgrade();
            let on_skip = on_action.clone();
            let weak_over = cx.entity().downgrade();
            let on_over = on_action.clone();

            let pending = state.pending_import.as_ref();
            let has_conflicts = pending.is_some_and(|p| p.conflicts > 0);
            let has_pending = pending.is_some();

            let summary_box = if let Some(p) = pending {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(fg)
                            .child(p.file_name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(muted)
                            .child(messages.format(
                                "snippets.import.modal.parsedSummary",
                                &[
                                    ("files", &p.file_count.to_string()),
                                    ("total", &p.payload.snippets.len().to_string()),
                                    ("packages", &p.payload.snippet_packages.len().to_string()),
                                    ("conflicts", &p.conflicts.to_string()),
                                ],
                            )),
                    )
                    .into_any_element()
            } else {
                div()
                    .text_size(px(13.0))
                    .text_color(muted)
                    .child(messages.text("snippets.import.modal.noFile"))
                    .into_any_element()
            };

            let mut footer = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    NcButton::new("snippets-import-cancel", &ui)
                        .variant(NcButtonVariant::Ghost)
                        .size(NcButtonSize::Sm)
                        .label(messages.text("common.cancel"))
                        .on_click(move |_, window, cx| {
                            if let Some(view) = weak_cancel.upgrade() {
                                let cb = on_cancel.clone();
                                view.update(cx, |v, cx| {
                                    cb(v, SnippetsAction::CloseImportDialog, window, cx);
                                });
                            }
                        }),
                )
                .child(
                    NcButton::new("snippets-import-choose-file", &ui)
                        .variant(NcButtonVariant::Secondary)
                        .size(NcButtonSize::Sm)
                        .icon(IconName::Upload)
                        .label(messages.text("snippets.import.modal.chooseFile"))
                        .on_click(move |_, window, cx| {
                            if let Some(view) = weak_choose.upgrade() {
                                let cb = on_choose.clone();
                                view.update(cx, |v, cx| {
                                    cb(v, SnippetsAction::ChooseImportFiles, window, cx);
                                });
                            }
                        }),
                );

            if has_conflicts {
                footer = footer
                    .child(
                        NcButton::new("snippets-import-skip", &ui)
                            .variant(NcButtonVariant::Secondary)
                            .size(NcButtonSize::Sm)
                            .label(messages.text("snippets.import.conflict.skip"))
                            .on_click(move |_, window, cx| {
                                if let Some(view) = weak_skip.upgrade() {
                                    let cb = on_skip.clone();
                                    view.update(cx, |v, cx| {
                                        cb(v, SnippetsAction::ConfirmImport { overwrite: false }, window, cx);
                                    });
                                }
                            }),
                    )
                    .child(
                        NcButton::new("snippets-import-overwrite", &ui)
                            .variant(NcButtonVariant::Default)
                            .size(NcButtonSize::Sm)
                            .label(messages.text("snippets.import.conflict.overwrite"))
                            .on_click(move |_, window, cx| {
                                if let Some(view) = weak_over.upgrade() {
                                    let cb = on_over.clone();
                                    view.update(cx, |v, cx| {
                                        cb(v, SnippetsAction::ConfirmImport { overwrite: true }, window, cx);
                                    });
                                }
                            }),
                    );
            } else {
                footer = footer.child(
                    NcButton::new("snippets-import-confirm", &ui)
                        .disabled(!has_pending)
                        .variant(NcButtonVariant::Default)
                        .size(NcButtonSize::Sm)
                        .label(messages.text("snippets.import.modal.confirm"))
                        .on_click(move |_, window, cx| {
                            if let Some(view) = weak_skip.upgrade() {
                                let cb = on_skip.clone();
                                view.update(cx, |v, cx| {
                                    cb(v, SnippetsAction::ConfirmImport { overwrite: false }, window, cx);
                                });
                            }
                        }),
                );
            }

            this.child(
                NcDialog::new(
                    "snippets-import-dialog",
                    messages.text("snippets.import.modal.title"),
                    &ui,
                )
                .description(messages.text("snippets.import.modal.desc"))
                .width(672.0)
                .on_dismiss(move |window, cx| {
                    if let Some(view) = weak_close.upgrade() {
                        let cb = on_close.clone();
                        view.update(cx, |v, cx| {
                            cb(v, SnippetsAction::CloseImportDialog, window, cx);
                        });
                    }
                })
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.0))
                        .child(
                            div()
                                .rounded(px(RADIUS_MD))
                                .border_1()
                                .border_color(ui.border.alpha(0.60))
                                .bg(ui.muted.alpha(0.25))
                                .p(px(12.0))
                                .flex()
                                .flex_col()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(12.0))
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(muted)
                                                .child(messages.text("snippets.import.modal.exampleTitle")),
                                        )
                                        .child(
                                            NcButton::new("snippets-import-download-samples", &ui)
                                                .variant(NcButtonVariant::Ghost)
                                                .size(NcButtonSize::Xs)
                                                .icon(IconName::Download)
                                                .label(messages.text("snippets.import.modal.downloadExamples"))
                                                .on_click(move |_, window, cx| {
                                                    if let Some(view) = weak_dl.upgrade() {
                                                        let cb = on_dl.clone();
                                                        view.update(cx, |v, cx| {
                                                            cb(v, SnippetsAction::DownloadImportExamples, window, cx);
                                                        });
                                                    }
                                                }),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("snippets-import-example-pre")
                                        .debug_selector(|| "snippets-import-example-pre".into())
                                        .max_h(px(192.0))
                                        .overflow_y_scroll()
                                        .rounded(px(6.0))
                                        .bg(ui.background.alpha(0.80))
                                        .p(px(12.0))
                                        .font_family(MONO_FONT_FAMILY)
                                        .text_size(px(12.0))
                                        .line_height(px(19.5))
                                        .text_color(muted)
                                        .child(SNIPPET_IMPORT_EXAMPLE_JSON),
                                ),
                        )
                        .child(
                            div()
                                .rounded(px(RADIUS_MD))
                                .border_1()
                                .border_color(ui.border.alpha(0.60))
                                .p(px(12.0))
                                .child(summary_box),
                        ),
                )
                .footer(footer),
            )
        })
        // Rename Package Dialog (`SnippetsPackageDialogs.tsx:58-89`)
        .when_some(state.rename_package_path.as_ref(), |this, renaming_path| {
            let messages = Messages::current(cx);
            let k_rename = format!("{SNIPPETS_RENAMEPKG_PREFIX}{}.name", state.rename_package_rev);
            let k_rename_ok = k_rename.clone();
            let weak_close = cx.entity().downgrade();
            let on_close = on_action.clone();
            let weak_cancel = cx.entity().downgrade();
            let on_cancel = on_action.clone();
            let weak_confirm = cx.entity().downgrade();
            let on_confirm = on_action.clone();
            let on_change = view_text_callback(
                cx,
                on_action.clone(),
                SnippetsAction::SetRenamePackageName,
            );
            let on_submit = view_text_callback(
                cx,
                on_action.clone(),
                SnippetsAction::ConfirmRenamePackage,
            );
            let error_msg = state
                .rename_package_error
                .map(|err| messages.text(err.i18n_key()).to_owned());
            let has_error = error_msg.is_some();

            this.child(
                NcDialog::new(
                    "snippets-rename-pkg-dialog",
                    messages.text("snippets.renameDialog.title"),
                    &ui,
                )
                .description(messages.format(
                    "snippets.renameDialog.currentPath",
                    &[("path", renaming_path.as_str())],
                ))
                .width(384.0)
                .on_dismiss(move |window, cx| {
                    UiInputRegistry::remove_prefix(window.window_handle().window_id(), SNIPPETS_RENAMEPKG_PREFIX, cx);
                    if let Some(view) = weak_close.upgrade() {
                        let cb = on_close.clone();
                        view.update(cx, |v, cx| {
                            cb(v, SnippetsAction::CloseRenamePackageDialog, window, cx);
                        });
                    }
                })
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            NcField::new(messages.text("field.name"), &ui)
                                .when_some(error_msg, |field, err| field.error(err))
                                .control(
                                    VaultLiveInput::new(
                                        k_rename,
                                        state.rename_package_name.clone(),
                                        messages.text("snippets.renameDialog.placeholder"),
                                        &ui,
                                    )
                                    .size(NcInputSize::Sm)
                                    .error(has_error)
                                    .on_change(on_change)
                                    .on_submit(on_submit),
                                ),
                        ),
                )
                .footer(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            NcButton::new("snippets-rename-pkg-cancel", &ui)
                                .variant(NcButtonVariant::Ghost)
                                .size(NcButtonSize::Sm)
                                .label(messages.text("common.cancel"))
                                .on_click(move |_, window, cx| {
                                    UiInputRegistry::remove_prefix(window.window_handle().window_id(), SNIPPETS_RENAMEPKG_PREFIX, cx);
                                    if let Some(view) = weak_cancel.upgrade() {
                                        let cb = on_cancel.clone();
                                        view.update(cx, |v, cx| {
                                            cb(v, SnippetsAction::CloseRenamePackageDialog, window, cx);
                                        });
                                    }
                                }),
                        )
                        .child(
                            NcButton::new("snippets-rename-pkg-confirm", &ui)
                                .variant(NcButtonVariant::Default)
                                .size(NcButtonSize::Sm)
                                .label(messages.text("common.rename"))
                                .on_click(move |_, window, cx| {
                                    let name = UiInputRegistry::value(window.window_handle().window_id(), &k_rename_ok, cx);
                                    if let Some(view) = weak_confirm.upgrade() {
                                        let cb = on_confirm.clone();
                                        view.update(cx, |v, cx| {
                                            cb(v, SnippetsAction::ConfirmRenamePackage(name), window, cx);
                                        });
                                    }
                                }),
                        ),
                ),
            )
        })
        // Vault Delete Confirm Dialog (`SnippetsManager.tsx:2021-2037`)
        .when_some(state.delete_target.as_ref(), |this, target| {
            let messages = Messages::current(cx);
            let (title, description) = match target {
                SnippetDeleteTarget::Package { path } => (
                    messages.format("vault.deleteConfirm.title", &[("name", path.as_str())]),
                    messages.text("vault.deleteConfirm.packageDesc").to_owned(),
                ),
                SnippetDeleteTarget::Selection { ids } => {
                    let existing_count = ids
                        .iter()
                        .filter(|id| state.items.iter().any(|item| &item.id == *id))
                        .count();
                    (
                        messages.format(
                            "snippets.selection.deleteConfirmTitle",
                            &[("count", &existing_count.to_string())],
                        ),
                        messages.text("snippets.selection.deleteConfirmDesc").to_owned(),
                    )
                }
                SnippetDeleteTarget::Snippet { name, .. } => {
                    let display = if name.trim().is_empty() {
                        messages.text("snippets.panel.editTitle")
                    } else {
                        name.as_str()
                    };
                    (
                        messages.format("vault.deleteConfirm.title", &[("name", display)]),
                        messages.text("vault.deleteConfirm.desc").to_owned(),
                    )
                }
            };
            let props = VaultDeleteConfirmDialogProps {
                title: title.into(),
                description: description.into(),
                confirm_label: messages.text("action.delete").into(),
                disabled: false,
            };
            let on_confirm = on_action.clone();
            let on_cancel = on_action.clone();
            this.child(render_generic_vault_delete_confirm_dialog(
                tokens,
                &props,
                state.delete_focus.as_ref().map(|(controls, _)| controls),
                move |v, w, cx| on_confirm(v, SnippetsAction::ConfirmDelete, w, cx),
                move |v, w, cx| on_cancel(v, SnippetsAction::CancelDelete, w, cx),
                cx,
            ))
        })
        // Package & Snippet Card Right-Click ContextMenu (`SnippetsManager.tsx:1799-1809, 1933-1960`)
        .when_some(state.context_menu.as_ref(), |this, menu| {
            let messages = Messages::current(cx);
            let owner = cx.weak_entity();
            let entries: Vec<NcContextMenuEntry> = match &menu.target {
                SnippetsContextTarget::Package(path) => {
                    let p_open = path.clone();
                    let p_export = path.clone();
                    let p_rename = path.clone();
                    let p_delete = path.clone();
                    let empty = state.package_snippet_count(path) == 0;
                    let (v_open, v_exp, v_ren, v_del) =
                        (owner.clone(), owner.clone(), owner.clone(), owner.clone());
                    let (cb_open, cb_exp, cb_ren, cb_del) = (
                        on_action.clone(),
                        on_action.clone(),
                        on_action.clone(),
                        on_action.clone(),
                    );
                    vec![
                        NcContextMenuEntry::item("snippets-pkg-ctx-open", messages.text("action.open"))
                            .with_icon(IconName::FolderOpen)
                            .on_click(move |_, w, cx| {
                                let _ = v_open.update(cx, |v, cx| {
                                    cb_open(v, SnippetsAction::SelectPackage(Some(p_open.clone())), w, cx);
                                });
                            }),
                        NcContextMenuEntry::item("snippets-pkg-ctx-export", messages.text("snippets.export.package"))
                            .with_icon(IconName::Download)
                            .disabled(empty)
                            .on_click(move |_, w, cx| {
                                let _ = v_exp.update(cx, |v, cx| {
                                    cb_exp(v, SnippetsAction::ExportPackage(p_export.clone()), w, cx);
                                });
                            }),
                        NcContextMenuEntry::item("snippets-pkg-ctx-rename", messages.text("common.rename"))
                            .with_icon(IconName::Pencil)
                            .on_click(move |_, w, cx| {
                                let _ = v_ren.update(cx, |v, cx| {
                                    cb_ren(v, SnippetsAction::OpenRenamePackageDialog(p_rename.clone()), w, cx);
                                });
                            }),
                        NcContextMenuEntry::item("snippets-pkg-ctx-delete", messages.text("action.delete"))
                            .with_icon(IconName::Trash)
                            .destructive()
                            .on_click(move |_, w, cx| {
                                let _ = v_del.update(cx, |v, cx| {
                                    cb_del(v, SnippetsAction::RequestDeletePackage(p_delete.clone()), w, cx);
                                });
                            }),
                    ]
                }
                SnippetsContextTarget::Snippet(id) => {
                    let runnable = targets::target_count(
                        state.item_options.get(id),
                        groups,
                        ungrouped,
                    ) > 0;
                    let id_run = id.clone();
                    let id_edit = id.clone();
                    let id_copy = id.clone();
                    let id_exp = id.clone();
                    let id_del = id.clone();
                    let (v_run, v_edit, v_copy, v_exp, v_del) = (
                        owner.clone(),
                        owner.clone(),
                        owner.clone(),
                        owner.clone(),
                        owner.clone(),
                    );
                    let (cb_run, cb_edit, cb_copy, cb_exp, cb_del) = (
                        on_action.clone(),
                        on_action.clone(),
                        on_action.clone(),
                        on_action.clone(),
                        on_action.clone(),
                    );
                    vec![
                        NcContextMenuEntry::item("snippets-item-ctx-run", messages.text("action.run"))
                            .with_icon(IconName::Play)
                            .disabled(!runnable)
                            .on_click(move |_, w, cx| {
                                let _ = v_run.update(cx, |v, cx| {
                                    cb_run(v, SnippetsAction::RunItem(id_run.clone()), w, cx);
                                });
                            }),
                        NcContextMenuEntry::Separator,
                        NcContextMenuEntry::item("snippets-item-ctx-edit", messages.text("action.edit"))
                            .with_icon(IconName::Pencil)
                            .on_click(move |_, w, cx| {
                                UiInputRegistry::remove_prefix(
                                    w.window_handle().window_id(),
                                    SNIPPETS_EDIT_PREFIX,
                                    cx,
                                );
                                let _ = v_edit.update(cx, |v, cx| {
                                    cb_edit(v, SnippetsAction::OpenEditor(id_edit.clone()), w, cx);
                                });
                            }),
                        NcContextMenuEntry::item("snippets-item-ctx-copy", messages.text("action.copy"))
                            .with_icon(IconName::Copy)
                            .on_click(move |_, w, cx| {
                                let _ = v_copy.update(cx, |v, cx| {
                                    cb_copy(v, SnippetsAction::CopyItemCommand(id_copy.clone()), w, cx);
                                });
                            }),
                        NcContextMenuEntry::item("snippets-item-ctx-export", messages.text("snippets.export.snippet"))
                            .with_icon(IconName::Download)
                            .on_click(move |_, w, cx| {
                                let _ = v_exp.update(cx, |v, cx| {
                                    cb_exp(v, SnippetsAction::ExportSnippet(id_exp.clone()), w, cx);
                                });
                            }),
                        NcContextMenuEntry::item("snippets-item-ctx-delete", messages.text("action.delete"))
                            .with_icon(IconName::Trash)
                            .destructive()
                            .on_click(move |_, w, cx| {
                                let _ = v_del.update(cx, |v, cx| {
                                    cb_del(v, SnippetsAction::RequestDeleteItem(id_del.clone()), w, cx);
                                });
                            }),
                    ]
                }
            };
            let close_view = owner;
            let cb_close = on_action.clone();
            this.child(
                NcContextMenu::new("snippets-context-menu", entries, &ui)
                    .position(menu.position.x.into(), menu.position.y.into())
                    .on_close(move |w, cx| {
                        let _ = close_view.update(cx, |v, cx| {
                            cb_close(v, SnippetsAction::CloseContextMenu, w, cx);
                        });
                    }),
            )
        })
}
