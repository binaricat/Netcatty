use super::*;
use crate::chrome::side_panel::state::format_script_run_duration;
use crate::chrome::vault::snippets::SnippetsState;
use crate::theme::{MONO_FONT_FAMILY, NetcattyTokens};
use crate::ui_bridge::to_ui_tokens;
use netcatty_forms::NcInputSize;
use gpui_kit::assets::IconName;
use netcatty_domain::models::{ScriptTrigger, Snippet};
use netcatty_domain::collation::js_whitespace;
use netcatty_ui::i18n::Messages;
use netcatty_forms::NcInput;
use netcatty_ui::prelude::{
    NcButton, NcButtonSize, NcButtonVariant, NcDialog, NcSelectOption,
    NcSelectPopover, NcSelectTrigger,
};

pub(super) struct QuickScriptEditor {
    pub(super) original: Snippet,
    is_new: bool,
    pub(super) from_vault: bool,
    pub(super) prefix: String,
    pub(super) targets: SnippetsState,
    trigger: ScriptTrigger,
    pub(super) trigger_open: bool,
}

impl NetcattyShell {
    pub(super) fn new_quick_script(&mut self) {
        let snippet = Snippet {
            id: uuid::Uuid::new_v4().to_string(),
            label: String::new(),
            command: include_str!("../../assets/default-script.js").into(),
            package: Some(String::new()),
            targets: Some(vec![]),
            kind: Some(netcatty_domain::models::SnippetKind::Script),
            language: Some(netcatty_domain::models::ScriptLanguage::Javascript),
            trigger: Some(ScriptTrigger::Manual),
            target_groups: None,
            targets_all_hosts: None,
            tags: None,
            shortkey: None,
            no_auto_run: None,
            multi_line_run_mode: None,
            order: None,
            description: None,
            trigger_pattern: None,
            extras: Default::default(),
        };
        self.open_quick_script_editor(snippet);
    }

    pub(super) fn open_quick_script_editor(&mut self, snippet: Snippet) {
        let is_new = self
            .vault_runtime
            .as_ref()
            .is_some_and(|v| !v.payload().snippets.iter().any(|s| s.id == snippet.id));
        let mut targets = self.vault_subpages.snippets.clone();
        targets.clear_draft();
        if is_new {
            use crate::chrome::vault::snippets::{ScriptTrigger, SnippetItem, SnippetKind};
            targets.items.push(SnippetItem {
                id: snippet.id.clone(),
                package_path: snippet.package.clone().unwrap_or_default(),
                name: snippet.label.clone(),
                code: snippet.command.clone(),
                variables: vec![],
                kind: SnippetKind::ScriptJs,
                trigger: ScriptTrigger::Manual,
            });
            targets.item_options.entry(snippet.id.clone()).or_default();
        }
        self.quick_script_editor = Some(QuickScriptEditor {
            prefix: format!("quick-script.{}.", uuid::Uuid::new_v4()),
            targets,
            is_new,
            from_vault: false,
            trigger: snippet.trigger.unwrap_or(ScriptTrigger::Manual),
            trigger_open: false,
            original: snippet,
        });
    }

    pub(super) fn open_vault_script_editor_modal(
        &mut self,
        snippet: Snippet,
        targets: SnippetsState,
        is_new: bool,
    ) {
        self.quick_script_editor = Some(QuickScriptEditor {
            prefix: format!("quick-script.{}.", uuid::Uuid::new_v4()),
            targets,
            is_new,
            from_vault: true,
            trigger: snippet.trigger.unwrap_or(ScriptTrigger::Manual),
            trigger_open: false,
            original: snippet,
        });
    }

    pub(super) fn close_quick_script_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input_owner = window.window_handle().window_id();
        if let Some(draft) = self.quick_script_editor.take() {
            draft.targets.release_picker_inputs(input_owner, cx);
            if draft.from_vault && self.vault_subpages.snippets.editing_id.as_deref() == Some(draft.original.id.as_str()) {
                let value = |field: &str| {
                    UiInputRegistry::value(input_owner, &format!("{}{field}", draft.prefix), cx)
                };
                let name = value("name");
                let code = value("code");
                let pattern = value("pattern");
                if let Some(editor) = self.vault_subpages.snippets.draft_for_mut(&draft.original.id) {
                    let item = &mut editor.item;
                    if UiInputRegistry::contains(input_owner, &format!("{}description", draft.prefix), cx) {
                        editor.description = Some(value("description"));
                    }
                    if !name.is_empty() || UiInputRegistry::contains(input_owner, &format!("{}name", draft.prefix), cx) {
                        item.name = name;
                    }
                    if UiInputRegistry::contains(input_owner, &format!("{}code", draft.prefix), cx) {
                        item.code = code;
                    }
                    item.trigger = match draft.trigger {
                        ScriptTrigger::Manual => crate::chrome::vault::snippets::ScriptTrigger::Manual,
                        ScriptTrigger::OnConnect => crate::chrome::vault::snippets::ScriptTrigger::OnConnect,
                        ScriptTrigger::OnOutput => crate::chrome::vault::snippets::ScriptTrigger::OnOutput,
                    };
                }
                if let (Some(opts), Some(editor)) = (draft.targets.item_options.get(&draft.original.id),
                    self.vault_subpages.snippets.draft_for_mut(&draft.original.id)) {
                    let target_opts = &mut editor.options;
                    target_opts.target_ids = opts.target_ids.clone();
                    target_opts.target_ids_explicit = opts.target_ids_explicit;
                    target_opts.target_groups = opts.target_groups.clone();
                    target_opts.targets_all_hosts = opts.targets_all_hosts;
                    if UiInputRegistry::contains(input_owner, &format!("{}pattern", draft.prefix), cx) {
                        target_opts.trigger_pattern = pattern;
                    }
                }
                crate::chrome::vault::snippets::clear_editor_inputs(input_owner, cx);
                self.vault_subpages.snippets.editor_rev =
                    self.vault_subpages.snippets.editor_rev.wrapping_add(1);
            }
            UiInputRegistry::remove_prefix(input_owner, &draft.prefix, cx);
        }
        if let Some(ws) = self.workspace_controller.get_workspace(&self.active_tab_id) {
            let ws = ws.read(cx);
            if let Some(pane) = ws.panes.get(&ws.focused_session_id) {
                let handle = pane.read(cx).focus_handle.clone();
                handle.focus(window, cx);
            }
        } else {
            self.focus_handle.focus(window, cx);
        }
        cx.notify();
    }

    pub(super) fn persist_quick_script_editor(
        &mut self,
        run: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input_owner = window.window_handle().window_id();
        let Some(draft) = self.quick_script_editor.as_ref() else {
            return;
        };
        let mut snippet = draft.original.clone();
        let value = |field: &str| UiInputRegistry::value(input_owner, &format!("{}{field}", draft.prefix), cx);
        let name = value("name");
        let code = value("code");
        if name.trim_matches(js_whitespace).is_empty() || code.trim_matches(js_whitespace).is_empty() {
            return;
        }
        let from_vault = draft.from_vault;
        snippet.label = name.trim_matches(js_whitespace).into();
        snippet.command = code;
        if !from_vault {
            let package = snippet.package.as_deref().unwrap_or_default().trim_matches(js_whitespace);
            snippet.package = Some(package.to_owned());
            snippet.tags.get_or_insert_default();
            snippet.kind = Some(netcatty_domain::models::SnippetKind::Script);
            snippet.language.get_or_insert(netcatty_domain::models::ScriptLanguage::Javascript);
        }
        snippet.description = Some(value("description")).filter(|v| !v.is_empty());
        snippet.trigger = Some(draft.trigger);
        // A hidden, never-mounted field must leave the original pattern intact.
        if UiInputRegistry::contains(input_owner, &format!("{}pattern", draft.prefix), cx) {
            snippet.trigger_pattern = Some(value("pattern")).filter(|s| !s.is_empty());
        }
        if let Some(opts) = draft.targets.item_options.get(&snippet.id) {
            snippet.targets_all_hosts = opts.targets_all_hosts.then_some(true);
            snippet.targets = Some(if opts.targets_all_hosts {
                Vec::new()
            } else {
                opts.target_ids.clone()
            });
            snippet.target_groups = if opts.targets_all_hosts {
                None
            } else {
                opts.target_groups.clone()
            };
        }
        if from_vault && run {
            if let Err(error) = self.run_snippet_snapshot(snippet, cx) {
                toast_error(error, None);
            } else {
                self.close_quick_script_editor(window, cx);
            }
            return;
        }
        let Some(vault) = self.vault_runtime.as_mut() else {
            toast_error("Vault unavailable", None);
            return;
        };
        let result = vault.save_quick_script(snippet.clone(), draft.is_new);
        if let Err(error) = result {
            toast_error(error.to_string(), None);
            return;
        }
        // Saving reloads the store. A target can disappear while the editor is open.
        let missing_targets = run
            && Self::runnable_snippet_hosts(&snippet, &vault.payload().hosts).next().is_none();
        let preserved_pkg = self.vault_subpages.snippets.selected_package.clone();
        let preserved_view = self.vault_subpages.snippets.view_mode;
        let preserved_sort = self.vault_subpages.snippets.sort_mode;
        let preserved_kind = self.vault_subpages.snippets.kind_filter;
        let preserved_query = self.vault_subpages.snippets.search_query.clone();
        let preserved_search_rev = self.vault_subpages.snippets.search_rev;
        self.vault_subpages.snippets = vault.to_ui_subpages().snippets;
        self.vault_subpages.snippets.selected_package = preserved_pkg;
        self.vault_subpages.snippets.view_mode = preserved_view;
        self.vault_subpages.snippets.sort_mode = preserved_sort;
        self.vault_subpages.snippets.kind_filter = preserved_kind;
        self.vault_subpages.snippets.search_query = preserved_query;
        self.vault_subpages.snippets.search_rev = preserved_search_rev;
        if from_vault {
            crate::chrome::vault::snippets::clear_editor_inputs(input_owner, cx);
            self.vault_subpages.snippets.editing_id = None;
        }
        Self::refresh_compose_snippets(&self.vault_subpages.snippets, cx);
        let rows = &mut self.side_panel_state.scripts.snippets;
        let item = crate::chrome::side_panel::state::ScriptSnippet {
            id: snippet.id.clone(),
            name: snippet.label.clone(),
            package_path: snippet.package.clone().unwrap_or_default(),
            command: snippet.command.clone(),
            is_script: true,
        };
        if let Some(existing) = rows.iter_mut().find(|s| s.id == snippet.id) {
            *existing = item;
        } else {
            rows.insert(0, item);
        }
        if let Some(d) = self.quick_script_editor.as_mut() {
            d.from_vault = false;
            d.is_new = false;
        }
        if missing_targets {
            toast_error(Messages::current(cx).text("scripts.actions.noRunnableHosts"), None);
            cx.notify();
            return;
        }
        self.close_quick_script_editor(window, cx);
        if run {
            if let Err(error) = self.run_vault_snippet(&snippet.id, cx) {
                toast_error(error, None);
            }
        }
    }

    pub(super) fn render_quick_script_editor(
        &self,
        tokens: &NetcattyTokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut overlays = Vec::new();
        if let Some(editor) = self.render_quick_script_editor_inner(tokens, window, cx) {
            overlays.push(editor);
        }
        if let Some(log_dialog) = self.render_script_run_log_dialog(tokens, window, cx) {
            overlays.push(log_dialog);
        }
        overlays
    }

    fn render_quick_script_editor_inner(
        &self,
        tokens: &NetcattyTokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let input_owner = window.window_handle().window_id();
        let draft = self.quick_script_editor.as_ref()?;
        let ui = to_ui_tokens(tokens);
        let t = Messages::current(cx);
        let key = |field: &str| format!("{}{field}", draft.prefix);
        let name = UiInputRegistry::ensure(&key("name"), &draft.original.label, "", window, cx);
        let raw_name = name.read(cx).value().to_string();
        let title = if raw_name.trim_matches(js_whitespace).is_empty() {
            t.text("scripts.editor.modalTitle").to_owned()
        } else {
            raw_name.trim_matches(js_whitespace).to_owned()
        };
        let code = if UiInputRegistry::contains(input_owner, &key("code"), cx) {
            UiInputRegistry::value(input_owner, &key("code"), cx)
        } else {
            draft.original.command.clone()
        };
        let trigger_label = |trigger| match trigger {
            ScriptTrigger::Manual => "scripts.trigger.manual",
            ScriptTrigger::OnConnect => "scripts.trigger.onConnect",
            ScriptTrigger::OnOutput => "scripts.trigger.onOutput",
        };
        let mut select = div().relative().child(
            NcSelectTrigger::new(
                "quick-script-trigger",
                t.text(trigger_label(draft.trigger)),
                &ui,
            )
            .h(32.)
            .open(draft.trigger_open)
            .on_click(cx.listener(|s, _, _, cx| {
                if let Some(d) = s.quick_script_editor.as_mut() {
                    d.trigger_open = !d.trigger_open;
                }
                cx.notify();
            })),
        );
        if draft.trigger_open {
            let weak = cx.entity().downgrade();
            select = select.child(
                NcSelectPopover::new(
                    "quick-trigger-choices",
                    vec![
                        NcSelectOption::new("manual", t.text(trigger_label(ScriptTrigger::Manual))),
                        NcSelectOption::new(
                            "onConnect",
                            t.text(trigger_label(ScriptTrigger::OnConnect)),
                        ),
                        NcSelectOption::new(
                            "onOutput",
                            t.text(trigger_label(ScriptTrigger::OnOutput)),
                        ),
                    ],
                    &ui,
                )
                .portal_layer(netcatty_ui::overlay::NcPortalLayer::Dialog)
                .on_close({
                    let weak = weak.clone();
                    move |_, cx| {
                        let _ = weak.update(cx, |s, cx| {
                            if let Some(d) = s.quick_script_editor.as_mut() {
                                d.trigger_open = false;
                            }
                            cx.notify()
                        });
                    }
                })
                .on_select(move |v, _, cx| {
                    let _ = weak.update(cx, |s, cx| {
                        if let Some(d) = s.quick_script_editor.as_mut() {
                            d.trigger = match v.as_ref() {
                                "onOutput" => ScriptTrigger::OnOutput,
                                "onConnect" => ScriptTrigger::OnConnect,
                                _ => ScriptTrigger::Manual,
                            };
                            d.trigger_open = false;
                        }
                        cx.notify();
                    });
                }),
            );
        }
        let field = |key: &'static str| {
            div().flex().flex_col().gap(px(4.)).flex_shrink_0()
                .child(div().text_size(px(11.)).line_height(px(16.5))
                    .text_color(ui.muted_foreground).font_weight(FontWeight::MEDIUM)
                    .child(t.text(key)))
        };
        let mut fields =
            div()
                .id("quick-script-meta")
                .debug_selector(|| "quick-script-meta".into())
                .overflow_y_scroll()
                .max_h((window.viewport_size().height * 0.85 - px(176.)).max(px(56.)))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(px(12.))
                .px(px(16.))
                .py(px(12.))
                .bg(ui.muted.alpha(0.20))
                .border_b_1()
                .border_color(ui.border.alpha(0.40))
                .child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .when(window.viewport_size().width < px(640.), |e| e.flex_col())
                        .gap(px(8.))
                        .child(
                            div().flex_1().min_w_0().child(
                                field("scripts.meta.name").child(
                                    div()
                                        .debug_selector(|| "quick-script-name".into())
                                        .child(NcInput::new(&name, &ui).size(NcInputSize::Compact).font_size(px(14.))),
                                ),
                            ),
                        )
                        .child(div().w(px(if draft.trigger == ScriptTrigger::OnOutput { 200. } else { 148. })).child(
                            field("scripts.meta.trigger").child(select),
                        )),
                );
        if draft.trigger == ScriptTrigger::OnOutput {
            let pattern = UiInputRegistry::ensure(
                &key("pattern"),
                draft
                    .original
                    .trigger_pattern
                    .as_deref()
                    .unwrap_or_default(),
                "sudo.*password",
                window,
                cx,
            );
            fields = fields.child(
                field("scripts.meta.triggerPattern")
                    .child(div().debug_selector(|| "quick-script-pattern".into())
                        .child(NcInput::new(&pattern, &ui).size(NcInputSize::Compact).monospace(true).font_size(px(12.))))
                    .child(div().debug_selector(|| "quick-script-trigger-hint".into())
                        .text_size(px(10.)).line_height(px(16.25))
                        .text_color(ui.muted_foreground).child(t.text("scripts.trigger.onOutputHint"))),
            );
        }
        let description = UiInputRegistry::ensure(
            &key("description"), draft.original.description.as_deref().unwrap_or_default(),
            t.text("scripts.meta.descriptionPlaceholder"), window, cx,
        );
        fields = fields.child(
            field("scripts.meta.description").child(
                div().debug_selector(|| "quick-script-description".into())
                    .child(NcInput::new(&description, &ui).size(NcInputSize::Compact).font_size(px(14.))),
            ),
        );
        let opts = draft.targets.item_options.get(&draft.original.id);
        let can_run = !code.trim_matches(js_whitespace).is_empty() &&
            crate::chrome::vault::snippets::target_count(opts, &self.groups, &self.ungrouped_hosts)
                > 0;
        let change_target = |shell: &mut NetcattyShell,
                             action: SnippetsAction,
                             _window: &mut Window,
                             cx: &mut Context<NetcattyShell>| {
            if let Some(edit) = shell.quick_script_editor.as_mut() {
                edit.targets.dispatch_target(action, shell.input_owner, cx);
            }
            cx.notify();
        };
        if let Some(item) = draft
            .targets
            .items
            .iter()
            .find(|i| i.id == draft.original.id)
        {
            fields = fields.child(crate::chrome::vault::snippets::render_target_section(
                &ui,
                &draft.targets,
                item,
                &self.groups,
                &self.ungrouped_hosts,
                true,
                change_target,
                cx,
            ));
        }
        let picker = crate::chrome::vault::snippets::render_target_picker(
            self.input_owner,
            0., // Embedded pickers always open as dialogs.
            &ui,
            &draft.targets,
            self.vault_runtime.as_ref().map(|vault| vault.payload().custom_groups.as_slice()).unwrap_or_default(),
            &self.groups,
            &self.ungrouped_hosts,
            change_target,
            cx,
        );
        let pane = div()
            .id("quick-script-pane")
            .debug_selector(|| "quick-script-pane".into())
            .occlude()
            .flex()
            .flex_col()
            .min_h_0()
            .w_full()
            .max_w(px(1024.))
            .shadow(ui.dialog_shadow())
            .h(window.viewport_size().height * 0.85)
            .bg(ui.background)
            .rounded(px(8.))
            .border_1()
            .border_color(ui.border)
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(36.)).flex_shrink_0()
                    .px(px(12.))
                    .border_b_1()
                    .border_color(ui.border.alpha(0.60))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                NcButton::new("quick-script-save", &ui)
                                    .size(NcButtonSize::Xs).height(px(24.))
                                    .variant(NcButtonVariant::Outline)
                                    .label(t.text("scripts.actions.save"))
                                    .on_click(cx.listener(|s, _, w, cx| {
                                        s.persist_quick_script_editor(false, w, cx)
                                    })),
                            )
                            .when(can_run, |bar| bar.child({
                                let run_hint = t.text("scripts.actions.runNowHint");
                                div()
                                    .id("quick-script-run-tip")
                                    .tooltip(move |w, cx| {
                                        gpui_kit::component::tooltip::Tooltip::new(run_hint).build(w, cx)
                                    })
                                    .child(
                                        NcButton::new("quick-script-run", &ui)
                                            .size(NcButtonSize::Xs).height(px(24.))
                                            .disabled(!can_run)
                                            .icon(IconName::Play)
                                            .label(t.text("scripts.actions.runNow"))
                                            .on_click(cx.listener(|s, _, w, cx| {
                                                s.persist_quick_script_editor(true, w, cx)
                                            })),
                                    )
                            }))
                            .child(
                                NcButton::new("quick-script-close", &ui)
                                    .size(NcButtonSize::IconXs).height(px(24.)).width(px(24.))
                                    .variant(NcButtonVariant::Ghost)
                                    .icon(IconName::X)
                                    .on_click(cx.listener(|s, _, w, cx| {
                                        s.close_quick_script_editor(w, cx)
                                    })),
                            ),
                    ),
            )
            .child(fields)
            .child(
                div().debug_selector(|| "quick-script-code".into()).flex().flex_col().flex_1().min_h_0().overflow_hidden().child(
                    crate::chrome::vault::snippets::ScriptEditor {
                        expanded: true,
                        key: key("code").to_string(),
                        initial: draft.original.command.clone(),
                        ui,
                        changed: None,
                    },
                ),
            )
            .child(
                div()
                    .px(px(16.))
                    .py(px(8.))
                    .flex()
                    .justify_between()
                    .border_t_1()
                    .border_color(ui.border.alpha(0.6))
                    .bg(ui.muted.alpha(0.3))
                    .flex_shrink_0().line_height(px(16.))
                    .text_size(px(12.))
                    .text_color(ui.muted_foreground)
                    .child("JavaScript")
                    .child(t.format(
                        "scripts.editor.lineCount",
                        &[("count", &(code.split('\n').count()).to_string())],
                    )),
            );
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .p(px(16.))
                .child(
                    div()
                        .id("quick-script-backdrop")
                        .absolute()
                        .inset_0()
                        .bg(black().alpha(0.))
                        .on_click(cx.listener(|s, _, w, cx| s.close_quick_script_editor(w, cx))),
                )
                .child(pane)
                .children(picker)
                .into_any_element(),
        )
    }

    pub(super) fn render_script_run_log_dialog(
        &self,
        tokens: &NetcattyTokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let run_id = self.side_panel_state.scripts.log_run_id.as_deref()?;
        let t = Messages::current(cx);
        let ui = to_ui_tokens(tokens);

        let (label, status_key, operations, started_at, ended_at, error, waiting_for, log_text) =
            if let Some(handle) = self.active_script_handles.get(run_id) {
                let summary = handle.summary();
                let activity = handle.activity();
                let label = if !summary.script_label.trim().is_empty() {
                    summary.script_label
                } else if !summary.script_id.trim().is_empty() {
                    summary.script_id
                } else {
                    t.text("scripts.running.unnamed").to_owned()
                };
                let status_key = match summary.status {
                    TransportScriptRunStatus::Running => "scripts.running.status.running",
                    TransportScriptRunStatus::Paused => "scripts.running.status.paused",
                    TransportScriptRunStatus::Completed => "scripts.running.status.completed",
                    TransportScriptRunStatus::Failed | TransportScriptRunStatus::Cancelled => {
                        "scripts.running.status.failed"
                    }
                };
                let log_text = summary
                    .logs
                    .into_iter()
                    .map(|entry| entry.message)
                    .collect::<Vec<_>>()
                    .join("\n");
                (
                    label,
                    status_key,
                    activity.operations,
                    summary.started_at,
                    summary.ended_at,
                    summary.error,
                    activity.waiting_for,
                    log_text,
                )
            } else if let Some(run) = self
                .side_panel_state
                .scripts
                .runs
                .iter()
                .find(|r| r.id == run_id)
            {
                let label = if !run.name.trim_matches(js_whitespace).is_empty() {
                    run.name.clone()
                } else if !run.snippet_id.trim().is_empty() {
                    run.snippet_id.clone()
                } else {
                    t.text("scripts.running.unnamed").to_owned()
                };
                let status_key = match run.status {
                    UiScriptRunStatus::Running => "scripts.running.status.running",
                    UiScriptRunStatus::Paused => "scripts.running.status.paused",
                    UiScriptRunStatus::Completed => "scripts.running.status.completed",
                    UiScriptRunStatus::Stopped => "scripts.running.status.failed",
                };
                let log_text = if run.logs.is_empty() {
                    run.output_preview.clone()
                } else {
                    run.logs.join("\n")
                };
                (
                    label,
                    status_key,
                    run.operations,
                    run.started_at,
                    run.ended_at,
                    run.error.clone(),
                    run.waiting_for.clone(),
                    log_text,
                )
            } else {
                return None;
            };

        let elapsed = format_script_run_duration(started_at, ended_at);
        let title = t.format("scripts.running.logTitle", &[("name", &label)]);
        let status_label = t.text(status_key).to_owned();
        let ops_label = t.format(
            "scripts.running.operationsCount",
            &[("count", &operations.to_string())],
        );
        let elapsed_label = t.format("scripts.running.elapsed", &[("elapsed", &elapsed)]);
        let log_empty = log_text.trim().is_empty();
        let log_max_h = (f32::from(window.viewport_size().height) * 0.60).min(420.0).max(120.0);

        let weak = cx.entity().downgrade();
        let pre_text = if log_empty {
            t.text("scripts.running.logEmpty").to_owned()
        } else {
            log_text
        };

        let mut pre = div()
            .id("script-run-log-pre")
            .debug_selector(|| "script-run-log-pre".into())
            .w_full()
            .rounded(px(6.0))
            .bg(ui.secondary.alpha(0.40))
            .p(px(12.0))
            .max_h(px(log_max_h))
            .overflow_y_scroll()
            .font_family(MONO_FONT_FAMILY)
            .text_size(px(12.0))
            .line_height(px(19.5));
        if log_empty {
            pre = pre.italic().text_color(ui.muted_foreground);
        } else {
            pre = pre.text_color(ui.foreground);
        }
        pre = pre.child(pre_text);

        let body = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_x(px(8.0))
                    .gap_y(px(4.0))
                    .text_size(px(12.0))
                    .text_color(ui.muted_foreground)
                    .child(status_label)
                    .child("·")
                    .child(ops_label)
                    .child("·")
                    .child(elapsed_label),
            )
            .when_some(error.filter(|e| !e.trim().is_empty()), |col, err| {
                col.child(
                    div()
                        .text_size(px(12.0))
                        .text_color(ui.destructive)
                        .child(err),
                )
            })
            .when_some(waiting_for.filter(|w| !w.trim().is_empty()), |col, pat| {
                col.child(
                    div()
                        .text_size(px(12.0))
                        .text_color(ui.muted_foreground)
                        .child(t.format("scripts.running.waitingFor", &[("pattern", &pat)])),
                )
            })
            .child(pre);

        Some(
            NcDialog::new("script-run-log-dialog", title, &ui)
                .width(672.0)
                .on_dismiss(move |_, cx| {
                    let _ = weak.update(cx, |s, cx| {
                        s.side_panel_state.apply(SidePanelAction::ScriptsCloseRunLogs);
                        cx.notify();
                    });
                })
                .child(body)
                .into_any_element(),
        )
    }
}
