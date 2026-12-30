use super::*;
use crate::chrome::side_panel::state::{ScriptSnippet, ScriptsTab};
use crate::theme::NetcattyTokens;
use crate::ui_bridge::{to_ui_tokens, UiInputRegistry};
use crate::chrome::vault::snippets::{QuickCommand, SnippetsAction};
const EDITOR_HEIGHT: &str = "netcatty_snippet_script_editor_height_v1";
use gpui_kit::assets::IconName;
use netcatty_domain::models::{MultiLineRunMode, Snippet, SnippetKind as Kind};
use netcatty_terminal::{ComposeSnippet, SessionStatus};
use netcatty_ui::i18n::Messages;
use netcatty_forms::{NcInput, NcInputSize};
use netcatty_ui::prelude::*;
use std::collections::{BTreeSet, HashMap, HashSet};

#[derive(Clone, Default)]
pub(super) struct ScriptsTabViewState {
    pub active_tab: ScriptsTab,
    pub search_expanded: bool,
    pub search_query: String,
    pub expanded_packages: BTreeSet<String>,
}

#[derive(Default)]
pub(super) struct ScriptLibrary {
    pub menu: Option<(String, Point<Pixels>)>,
    pub delete: Vec<String>,
    command: Option<(Snippet, bool)>,
    editor: Option<QuickCommand>,
    recording_shortcut: bool,
    shortcut_error: Option<String>,
    mode_picker: bool,
    package_picker: bool,
    pub(super) active_tab: String,
    pub(super) tab_views: HashMap<String, ScriptsTabViewState>,
}
#[derive(Copy, Clone, PartialEq, Eq)]
pub(super) enum RunMode {
    Focused,
    Parallel,
    Sequential,
}
#[derive(Copy, Clone)]
enum RowAction {
    Run(RunMode),
    Copy,
    Edit,
    Delete,
}
const PREFIX: &str = "sp.library.command.";

impl ScriptLibrary {
    pub(super) fn editing_command(&self, id: &str) -> bool {
        self.command.as_ref().is_some_and(|(row, _)| row.id == id)
    }

    pub(super) fn prune(&mut self, valid_tab_ids: &HashSet<String>) {
        self.tab_views.retain(|tab_id, _| valid_tab_ids.contains(tab_id));
    }

    pub(super) fn captures_keystroke(&self, key: &Keystroke) -> bool {
        self.recording_shortcut || self.command.is_some() && (key.key == "escape"
            || key.key == "enter" && (key.modifiers.platform || key.modifiers.control))
    }

    fn cancel_recording(&mut self) -> bool {
        self.shortcut_error = None;
        std::mem::take(&mut self.recording_shortcut)
    }
}

impl NetcattyShell {
    pub(super) fn cancel_snippet_recording_in_window(&mut self, window: &Window, cx: &mut Context<Self>) {
        if window.window_handle().window_id() != self.input_owner {
            return;
        }
        let library_was_recording = self.script_library.cancel_recording();
        let snippets = &mut self.vault_subpages.snippets;
        let vault_was_recording = snippets.recording_shortkey;
        if vault_was_recording {
            snippets.cancel_shortkey_recording();
        }
        if library_was_recording || vault_was_recording {
            cx.notify();
        }
    }

    pub(super) fn handle_library_dialog_key(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) {
        if self.script_library.recording_shortcut {
            self.record_library_shortcut(keystroke, cx);
        } else if keystroke.key == "escape" {
            if self.script_library.editor.as_mut().is_some_and(QuickCommand::collapse) {
                cx.notify();
            } else if self.script_library.package_picker || self.script_library.mode_picker {
                self.script_library.package_picker = false;
                self.script_library.mode_picker = false;
                cx.notify();
            } else {
                self.close_library_dialog(cx);
            }
        } else {
            self.save_library_command(cx);
        }
    }

    fn record_library_shortcut(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) {
        if keystroke.key == "escape" {
            self.script_library.cancel_recording();
            cx.notify();
            return;
        }
        let id = self.script_library.command.as_ref().map(|(item, _)| item.id.as_str());
        match self.validate_snippet_keystroke(id, keystroke, cx) {
            Ok(Some(chord)) => {
                if let Some((item, _)) = &mut self.script_library.command {
                    item.shortkey = Some(chord);
                }
                self.script_library.shortcut_error = None;
                self.script_library.recording_shortcut = false;
            }
            Ok(None) => return,
            Err(error) => self.script_library.shortcut_error = Some(error),
        }
        cx.notify();
    }

    pub(super) fn validate_snippet_keystroke(
        &self,
        id: Option<&str>,
        keystroke: &Keystroke,
        cx: &App,
    ) -> Result<Option<String>, String> {
        let settings = self.settings_runtime.as_ref().map(|runtime| runtime.settings());
        use crate::chrome::settings::{matches_saved_snippet_shortcut, HotkeyScheme};
        let scheme = HotkeyScheme::from_id(settings
            .and_then(|settings| settings.extras.get("hotkeyScheme"))
            .and_then(|scheme| scheme.as_str())
            .unwrap_or_default());
        let mac = scheme == HotkeyScheme::Mac || scheme == HotkeyScheme::Disabled && cfg!(target_os = "macos");
        let Some(chord) = crate::chrome::settings::format_recorded_keystroke(keystroke, mac) else {
            return Ok(None);
        };
        let messages = Messages::current(cx);
        if let Some((action, fallback)) = crate::chrome::settings::active_shortcut_for_keystroke(settings, keystroke) {
            let name = messages.lookup(&format!("settings.shortcuts.binding.{action}")).unwrap_or(fallback);
            return Err(messages.format("snippets.shortkey.error.systemConflict", &[("name", name)]));
        }
        if let Some(other) = self.vault_runtime.as_ref().and_then(|vault| {
            vault.payload().snippets.iter().find(|item| {
                Some(item.id.as_str()) != id && item.shortkey.as_deref().is_some_and(|key| {
                    matches_saved_snippet_shortcut(key, keystroke, mac)
                })
            })
        }) {
            return Err(messages.format("snippets.shortkey.error.snippetConflict", &[("name", &other.label)]));
        }
        Ok(Some(chord))
    }

    pub(super) fn sync_script_library(&mut self) {
        let has_scripts = self.side_panel_state.has_tool(SidePanelTool::Scripts);
        let state = &mut self.side_panel_state.scripts;
        if self.script_library.active_tab != self.active_tab_id {
            if self.script_library.active_tab.is_empty()
                && !self.script_library.tab_views.contains_key(&self.active_tab_id)
            {
                self.script_library.active_tab = self.active_tab_id.clone();
            } else {
                if !self.script_library.active_tab.is_empty() {
                    self.script_library.tab_views.insert(
                        self.script_library.active_tab.clone(),
                        ScriptsTabViewState {
                            active_tab: state.active_tab,
                            search_expanded: state.search_expanded,
                            search_query: state.search_query.clone(),
                            expanded_packages: state.expanded_packages.clone(),
                        },
                    );
                }
                let restored = self
                    .script_library
                    .tab_views
                    .get(&self.active_tab_id)
                    .cloned()
                    .unwrap_or_default();
                state.active_tab = restored.active_tab;
                state.search_expanded = restored.search_expanded;
                state.search_query = restored.search_query;
                state.expanded_packages = restored.expanded_packages;
                state.selected_snippet_ids.clear();
                state.multi_select_mode = false;
                self.script_library.active_tab = self.active_tab_id.clone();
            }
        }
        if !has_scripts {
            return;
        }
        let Some(vault) = &self.vault_runtime else {
            return;
        };
        let data = vault.payload();
        state.packages.clone_from(&data.snippet_packages);
        let mut ordered: Vec<_> = data.snippets.iter().collect();
        ordered.sort_by_key(|s| s.order.unwrap_or(i64::MAX));
        if state.snippets.len() == ordered.len()
            && state.snippets.iter().zip(&ordered).all(|(row, s)| {
                row.id == s.id
                    && row.name == s.label
                    && row.command == s.command
                    && row.package_path == s.package.as_deref().unwrap_or_default()
                    && row.is_script == (s.kind == Some(Kind::Script))
            })
        {
            return;
        }
        state.snippets = ordered
            .into_iter()
            .map(|s| ScriptSnippet {
                id: s.id.clone(),
                name: s.label.clone(),
                package_path: s.package.clone().unwrap_or_default(),
                command: s.command.clone(),
                is_script: s.kind == Some(Kind::Script),
            })
            .collect();
    }

    fn library_item(&self, id: &str) -> Option<Snippet> {
        self.vault_runtime
            .as_ref()?
            .payload()
            .snippets
            .iter()
            .find(|s| s.id == id)
            .cloned()
    }
    pub(super) fn run_library_row(
        &mut self,
        id: &str,
        mode: RunMode,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(snippet) = self.library_item(id) else {
            return;
        };
        let messages = Messages::current(cx);
        let Some(ws) = self.workspace_controller.get_workspace(&self.active_tab_id) else {
            toast_error(messages.text("scripts.recording.noSession"), None);
            return;
        };
        let workspace = ws.read(cx);
        let Some(view) = workspace.panes.get(&workspace.focused_session_id).cloned() else {
            return;
        };
        let focused_command = mode == RunMode::Focused && snippet.kind != Some(Kind::Script);
        let ids = if mode == RunMode::Focused {
            vec![workspace.focused_session_id.clone()]
        } else {
            workspace.root.collect_session_ids()
        };
        let mut available = Vec::new();
        let mut connecting = 0;
        let mut sensitive = 0;
        for sid in ids {
            let Some(session) = self.workspace_controller.sessions.get_session(&sid) else {
                continue;
            };
            let pane = session.read(cx);
            match pane.status {
                SessionStatus::Connecting | SessionStatus::Reconnecting => connecting += 1,
                SessionStatus::Connected if pane.accepts_script_input()
                    || (focused_command && pane.active_prompt.is_none()) => {
                    available.push((sid, session))
                }
                SessionStatus::Connected => sensitive += 1,
                _ => {}
            }
        }
        for (count, key) in [
            (connecting, "scripts.actions.skippedConnectingSessions"),
            (sensitive, "scripts.actions.skippedSensitiveSessions"),
        ] {
            if count > 0 {
                toast_info(messages.format(key, &[("count", &count.to_string())]), None);
            }
        }
        if available.is_empty() {
            if connecting + sensitive == 0 {
                toast_error(messages.text("scripts.recording.noSession"), None);
            }
            return;
        }
        if snippet.kind != Some(Kind::Script) {
            let command = ComposeSnippet {
                id: snippet.id,
                label: snippet.label,
                command: snippet.command,
                package: snippet.package,
            };
            view.update(cx, |v, cx| {
                if focused_command {
                    v.send_focused_command(command, w, cx);
                } else {
                    let recipients = available.into_iter().map(|(_, entity)| entity).collect();
                    v.send_library_command(command, recipients, w, cx);
                }
            });
        } else if mode == RunMode::Sequential {
            let rt = TokioRuntime::handle(cx);
            cx.spawn(async move |shell, cx| {
                for (sid, session) in available {
                    let Ok(result) = shell.update(cx, |s, cx| {
                        if !session.read(cx).accepts_script_input() {
                            return Ok(None);
                        }
                        s.start_scoped_script(&sid, &snippet, cx).map(Some)
                    }) else {
                        break;
                    };
                    match result {
                        Ok(Some(run)) => {
                            let _ = rt.spawn(async move { run.wait().await }).await;
                        }
                        Ok(None) => {}
                        Err(error) => {
                            toast_error(error, None);
                        }
                    }
                }
            })
            .detach();
        } else {
            for (sid, _) in available {
                if let Err(e) = self.start_scoped_script(&sid, &snippet, cx) {
                    toast_error(e, None);
                }
            }
        }
        cx.notify();
    }
    pub(super) fn render_library_menu(
        &self,
        tokens: &NetcattyTokens,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (id, point) = self.script_library.menu.as_ref()?;
        let item = self.library_item(id)?;
        let script = item.kind == Some(Kind::Script);
        let messages = Messages::current(cx);
        let mut actions = vec![(
            "sp-run-all",
            if script {
                "scripts.actions.runParallel"
            } else {
                "scripts.actions.runOnAllTabs"
            },
            IconName::Layers,
            RowAction::Run(RunMode::Parallel),
        )];
        if script {
            actions.push((
                "sp-run-sequential",
                "scripts.actions.runSequential",
                IconName::Layers,
                RowAction::Run(RunMode::Sequential),
            ));
        }
        actions.extend([
            (
                "sp-copy-row",
                "scripts.actions.copyCommand",
                IconName::Copy,
                RowAction::Copy,
            ),
            (
                "sp-edit-row",
                "action.edit",
                IconName::Pencil,
                RowAction::Edit,
            ),
            (
                "sp-delete-row",
                "action.delete",
                IconName::Trash,
                RowAction::Delete,
            ),
        ]);
        let entries = actions
            .into_iter()
            .map(|(name, key, icon, action)| {
                let id = id.clone();
                let row = NcContextMenuEntry::item(name, messages.text(key)).with_icon(icon);
                let row = if matches!(action, RowAction::Delete) {
                    row.destructive()
                } else {
                    row
                };
                row.on_click(cx.listener(move |s, _, w, cx| s.library_action(&id, action, w, cx)))
            })
            .collect();
        let weak = cx.weak_entity();
        Some(
            NcContextMenu::new("sp-row-menu", entries, &to_ui_tokens(tokens))
                .min_w(220.)
                .position(point.x.into(), point.y.into())
                .on_close(move |_, cx| {
                    let _ = weak.update(cx, |s, cx| {
                        s.script_library.menu = None;
                        cx.notify();
                    });
                })
                .into_any_element(),
        )
    }
    fn library_action(
        &mut self,
        id: &str,
        action: RowAction,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input_owner = w.window_handle().window_id();
        self.script_library.menu = None;
        let Some(item) = self.library_item(id) else {
            cx.notify();
            return;
        };
        match action {
            RowAction::Run(mode) => self.run_library_row(id, mode, w, cx),
            RowAction::Copy if !item.command.is_empty() => {
                cx.write_to_clipboard(ClipboardItem::new_string(item.command));
                toast_success(
                    Messages::current(cx).text("scripts.actions.copyCommand.copied"),
                    Some(item.label),
                );
            }
            RowAction::Edit if item.kind == Some(Kind::Script) => {
                self.open_quick_script_editor(item)
            }
            RowAction::Edit => {
                UiInputRegistry::remove_prefix(input_owner, PREFIX, cx);
                self.begin_library_command(item, false, cx);
                w.on_next_frame(|w,cx|UiInputRegistry::focus("sp.library.command.name", w,cx));
            }
            RowAction::Delete => {
                self.script_library.delete = vec![id.to_owned()];
                self.confirm_library_delete(cx);
            }
            RowAction::Copy => {}
        }
        cx.notify();
    }
    fn confirm_library_delete(&mut self, cx: &mut Context<Self>) {
        let ids = &self.script_library.delete;
        let Some(vault) = self.vault_runtime.as_mut() else {
            return;
        };
        if let Err(e) = vault.delete_script_library_rows(ids) {
            toast_error(e.to_string(), None);
            return;
        }
        self.vault_subpages.snippets = vault.to_ui_subpages().snippets;
        Self::refresh_compose_snippets(&self.vault_subpages.snippets, cx);
        self.side_panel_state.scripts.selected_snippet_ids.clear();
        self.side_panel_state.scripts.multi_select_mode = false;
        self.script_library.delete.clear();
        cx.notify();
    }
    pub(super) fn new_library_command(&mut self, command: String, window: &mut Window, cx: &mut Context<Self>) {
        let item = serde_json::from_value(serde_json::json!({
            "id": uuid::Uuid::new_v4().to_string(),
            "label": "",
            "command": command,
            "package": "",
            "targets": [],
            "tags": [],
        })).expect("valid new snippet");
        UiInputRegistry::remove_prefix(self.input_owner, PREFIX, cx);
        let messages = Messages::current(cx);
        UiInputRegistry::ensure("sp.library.command.name", "", messages.text("snippets.field.descriptionPlaceholder"), window, cx);
        self.begin_library_command(item, true, cx);
        window.on_next_frame(|window, cx| UiInputRegistry::focus("sp.library.command.name", window, cx));
        cx.notify();
    }
    fn begin_library_command(&mut self, item: Snippet, new: bool, cx:&mut Context<Self>) {
        if let Some(old) = self.script_library.editor.take() { old.dispose(self.input_owner, cx); }
        let height = self.settings_runtime.as_ref().and_then(|s| s.local_ui::<f32>(EDITOR_HEIGHT));
        self.script_library.editor = Some(QuickCommand::new(&item.command, height));
        self.script_library.command = Some((item, new));
    }

    fn edit_library_command(&mut self, action:SnippetsAction, _: &mut Window, cx:&mut Context<Self>) {
        let Some(editor) = self.script_library.editor.as_mut() else { return; };
        if let Some(height) = editor.apply(action) {
            self.save_vault_list_value(EDITOR_HEIGHT, height);
        }
        cx.notify();
    }

    fn save_library_command(&mut self, cx: &mut Context<Self>) {
        let Some((mut item, new)) = self.script_library.command.clone() else {
            return;
        };
        let value = |key: &str| UiInputRegistry::value(self.input_owner, &format!("{PREFIX}{key}"), cx);
        item.label = value("name").trim().into();
        let Some(editor) = &self.script_library.editor else { return; };
        item.command = editor.value(self.input_owner,cx);
        if item.label.is_empty() || item.command.trim().is_empty() {
            return;
        }
        item.package = Some(value("package").trim().into());

        let Some(vault) = self.vault_runtime.as_mut() else {
            return;
        };
        if let Err(e) = vault.save_quick_script(item, new) {
            toast_error(e.to_string(), None);
            return;
        }
        self.vault_subpages.snippets = vault.to_ui_subpages().snippets;
        Self::refresh_compose_snippets(&self.vault_subpages.snippets, cx);
        self.close_library_dialog(cx);
    }
    fn close_library_dialog(&mut self, cx: &mut Context<Self>) {
        self.script_library.delete.clear();
        self.script_library.command = None;
        if let Some(editor) = self.script_library.editor.take() { editor.dispose(self.input_owner,cx); }
        self.script_library.cancel_recording();
        self.script_library.mode_picker = false;
        self.script_library.package_picker = false;
        UiInputRegistry::remove_prefix(self.input_owner, PREFIX, cx);
        cx.notify();
    }
    pub(super) fn render_library_dialog(
        &self,
        tokens: &NetcattyTokens,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let input_owner = w.window_handle().window_id();
        let t = Messages::current(cx);
        let ui = to_ui_tokens(tokens);
        let cancel = NcButton::new("sp-library-cancel", &ui)
            .variant(NcButtonVariant::Outline)
            .label(t.text("common.cancel"))
            .accessibility_label(t.text("common.cancel"))
            .on_click(cx.listener(|s, _, _, cx| s.close_library_dialog(cx)));
        let close = cx.listener(|s, _, _, cx| s.close_library_dialog(cx));
        let dialog = if !self.script_library.delete.is_empty() {
            let count = self
                .script_library
                .delete
                .iter()
                .filter(|id| self.library_item(id).is_some())
                .count();
            NcDialog::new(
                "sp-delete-library",
                t.format(
                    "snippets.selection.deleteConfirmTitle",
                    &[("count", &count.to_string())],
                ),
                &ui,
            )
            .on_close(close)
            .child(t.text("snippets.selection.deleteConfirmDesc"))
            .footer(
                div().flex().gap(px(8.)).child(cancel).child(
                    NcButton::new("sp-library-confirm", &ui)
                        .variant(NcButtonVariant::Destructive)
                        .label(t.text("action.delete"))
                        .on_click(cx.listener(|s, _, _, cx| s.confirm_library_delete(cx))),
                ),
            )
        } else {
            let (item, new) = self.script_library.command.as_ref()?;
            let field = |key: &str,
                         initial: &str,
                         label: &'static str,
                         w: &mut Window,
                         cx: &mut Context<Self>| {
                let placeholder = match key {
                    "name" => t.text("snippets.field.descriptionPlaceholder"),
                    "package" => t.text("snippets.field.packagePlaceholder"),
                    _ => "",
                };
                let input = UiInputRegistry::ensure(&format!("{PREFIX}{key}"), initial, placeholder, w, cx);
                NcField::new(t.text(label), &ui).control(NcInput::new(&input, &ui)
                    .size(NcInputSize::Sm)
                    .aria_label(t.text(label)))
            };
            let editor = self.script_library.editor.as_ref()?;
            let name = field("name", &item.label, "snippets.field.description", w, cx);
            let valid = !UiInputRegistry::value(input_owner, &format!("{PREFIX}name"), cx)
                .trim()
                .is_empty()
                && !editor.value(input_owner,cx).trim().is_empty();
            let new_key = |key: &'static str| t.text(key);
            let mut select_mode = div().relative().child(
                NcSelectTrigger::new(
                    "sp-library-mode",
                    new_key(
                        if item.multi_line_run_mode == Some(MultiLineRunMode::LineDelay) {
                            "snippets.field.multiLineRunMode.lineDelay"
                        } else {
                            "snippets.field.multiLineRunMode.paste"
                        },
                    ),
                    &ui,
                )
                .open(self.script_library.mode_picker)
                .on_click(cx.listener(|s, _, _, cx| {
                    s.script_library.mode_picker = !s.script_library.mode_picker;
                    cx.notify();
                })),
            );
            if self.script_library.mode_picker {
                let weak = cx.weak_entity();
                select_mode = select_mode.child(
                    NcSelectPopover::new(
                        "sp-library-mode-options",
                        vec![
                            NcSelectOption::new(
                                "paste",
                                t.text("snippets.field.multiLineRunMode.paste"),
                            ),
                            NcSelectOption::new(
                                "delay",
                                t.text("snippets.field.multiLineRunMode.lineDelay"),
                            ),
                        ],
                        &ui,
                    )
                    .portal_layer(netcatty_ui::overlay::NcPortalLayer::Dialog)
                    .on_close({
                        let weak = weak.clone();
                        move |_, cx| {
                            let _ = weak.update(cx, |s, cx| {
                                s.script_library.mode_picker = false;
                                cx.notify()
                            });
                        }
                    })
                    .on_select(move |choice, _, cx| {
                        let _ = weak.update(cx, |s, cx| {
                            s.script_library.mode_picker = false;
                            if let Some((item, _)) = &mut s.script_library.command {
                                item.multi_line_run_mode = Some(if choice == "delay" {
                                    MultiLineRunMode::LineDelay
                                } else {
                                    MultiLineRunMode::Paste
                                });
                            }
                            cx.notify();
                        });
                    }),
                );
            }
            let chord_label = if self.script_library.recording_shortcut {
                t.text("snippets.shortkey.recording")
            } else {
                item.shortkey.as_deref().unwrap_or_else(|| t.text("snippets.shortkey.placeholder"))
            };
            let shortcut = div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(
                    NcButton::new("sp-library-record-shortcut", &ui)
                        .variant(NcButtonVariant::Outline)
                        .full_width().icon(IconName::Keyboard).icon_size(px(14.))
                        .label(chord_label.to_owned())
                        .accessibility_label(chord_label.to_owned())
                        .on_click(cx.listener(|s, _, w, cx| {
                            s.sync_settings_from_disk(cx);
                            s.script_library.recording_shortcut = true;
                            s.script_library.shortcut_error = None;
                            UiInputRegistry::focus("sp.library.command.name", w, cx);
                            cx.notify();
                        })),
                )
                .when(item.shortkey.is_some(), |r| {
                    r.child(
                        NcButton::new("sp-library-clear-shortcut", &ui)
                            .variant(NcButtonVariant::Ghost)
                            .icon(IconName::X)
                            .accessibility_label(t.text("snippets.shortkey.clear"))
                            .on_click(cx.listener(|s, _, _, cx| {
                                if let Some((item, _)) = &mut s.script_library.command {
                                    item.shortkey = None;
                                }
                                s.script_library.shortcut_error = None;
                                cx.notify();
                            })),
                    )
                });
            let pkg = UiInputRegistry::ensure(&format!("{PREFIX}package"),
                item.package.as_deref().unwrap_or(""), t.text("snippets.field.packagePlaceholder"), w,cx);
            let mut package = div().relative().flex().flex_col().gap(px(6.))
                .child(div().flex().items_center().gap(px(6.)).text_size(px(12.))
                    .child(gpui_kit::component::Icon::new(IconName::Package).size(px(12.)))
                    .child(t.text("snippets.field.package")))
                .child(NcInput::new(&pkg, &ui).aria_label(t.text("snippets.field.package"))
                    .trailing(NcButton::new("sp-library-pick-package", &ui)
                        .variant(NcButtonVariant::Ghost)
                        .size(NcButtonSize::Xs)
                        .accessibility_label(t.text("snippets.field.package"))
                        .icon(IconName::ChevronDown)
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.script_library.package_picker = !s.script_library.package_picker;
                            cx.notify();
                        }))));
            if self.script_library.package_picker {
                let paths = self.side_panel_state.scripts.all_packages();
                let weak = cx.weak_entity();
                package = package.child(
                    NcSelectPopover::new(
                        "sp-library-package-options",
                        paths
                            .into_iter()
                            .map(|v| NcSelectOption::new(v.clone(), v))
                            .collect(),
                        &ui,
                    )
                    .portal_layer(netcatty_ui::overlay::NcPortalLayer::Dialog)
                    .on_close({
                        let weak = weak.clone();
                        move |_, cx| {
                            let _ = weak.update(cx, |s, cx| {
                                s.script_library.package_picker = false;
                                cx.notify();
                            });
                        }
                    })
                    .on_select(move |v, w, cx| {
                        let _ = weak.update(cx, |s, cx| {
                            UiInputRegistry::set_value("sp.library.command.package", &v, w, cx);
                            s.script_library.package_picker = false;
                            cx.notify();
                        });
                    }),
                );
            }
            let weak = cx.weak_entity();
            let content = div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(name)
                .child(editor.field(&ui, Self::edit_library_command,cx))
                .child(package)
                .child(
                    div().flex().gap(px(8.)).items_center().px(px(4.))
                        .text_size(px(12.)).text_color(ui.muted_foreground)
                        .child(div().debug_selector(|| "sp-library-noauto".into()).child(
                            NcCheckbox::new("sp-library-noauto-switch", item.no_auto_run == Some(true), &ui)
                                .on_change(move |checked, _, cx| {
                                    let _ = weak.update(cx, |s, cx| {
                                        if let Some((item, _)) = &mut s.script_library.command {
                                            item.no_auto_run = checked.then_some(true);
                                        }
                                        cx.notify();
                                    });
                                }),
                        ))
                        .child(t.text("snippets.field.noAutoRun")),
                )
                .child(
                    NcField::new(t.text("snippets.field.multiLineRunMode"), &ui)
                        .control(select_mode),
                )
                .child(div().flex().flex_col().gap(px(4.))
                    .child(NcField::new(t.text("snippets.field.shortkey"), &ui).control(shortcut))
                    .child(div().text_size(px(11.)).line_height(px(16.)).text_color(ui.muted_foreground)
                        .child(t.text("snippets.shortkey.hint"))))
                .when_some(self.script_library.shortcut_error.clone(), |d, msg| {
                    d.child(div().id("snippet-shortcut-error").role(Role::Paragraph)
                        .aria_label(msg.clone()).text_color(ui.destructive).child(msg))
                });
            NcDialog::new(
                "sp-library-edit-command",
                t.text(if *new {
                    "snippets.panel.newTitle"
                } else {
                    "snippets.panel.editTitle"
                }),
                &ui,
            )
            .description(t.text("snippets.empty.desc"))
            .backdrop_alpha(0.)
            .header_padding(24., 24., 12., 24.)
            .content_padding(8.,24.,8.,24.)
            .footer_padding(16.,24.,16.,24.)
            .width(672.0)
            .max_height_fraction(0.90)
            .scroll_within_viewport((f32::from(w.viewport_size().height) - 720.0).max(32.0))
            .on_close(close)
            .child(content)
            .footer(
                div().flex().gap(px(8.)).child(cancel).child(
                    NcButton::new("sp-library-save", &ui)
                        .disabled(!valid)
                        .label(t.text("common.save"))
                        .accessibility_label(t.text("common.save"))
                        .on_click(cx.listener(|s, _, _, cx| s.save_library_command(cx))),
                ),
            )
        };
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .capture_any_mouse_down(cx.listener(|s, _, _, cx| {
                    if s.script_library.cancel_recording() {
                        cx.notify();
                    }
                }))
                .on_key_down(cx.listener(|s, ev: &KeyDownEvent, _, cx| {
                    if !s.script_library.delete.is_empty() && ev.keystroke.key == "escape" {
                        cx.stop_propagation();
                        s.close_library_dialog(cx);
                    }
                }))
                .child(dialog)
                .children(self.script_library.editor.as_ref().and_then(|editor|
                    editor.expanded(f32::from(w.viewport_size().width), &ui, Self::edit_library_command, cx)))
                .into_any_element(),
        )
    }
}

#[cfg(all(test, feature = "ui-tests"))]
#[path = "script_library_tests.rs"]
mod tests;
