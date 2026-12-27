use super::*;
use crate::theme::NetcattyTokens;
use crate::ui_bridge::to_ui_tokens;
use netcatty_forms::NcInput;
use netcatty_ui::prelude::{NcButton, NcButtonVariant, NcDialog};

pub(super) struct NameDialog {
    tab: String,
    pane: Option<String>,
    pane_only: bool,
    field: Entity<InputState>,
    _input: Subscription,
}

pub(super) fn joined_workspace_labels(
    workspace: &netcatty_terminal::SplitWorkspaceView,
    cx: &App,
    label: impl Fn(&netcatty_terminal::TerminalSessionEntity) -> String,
) -> String {
    let mut seen = std::collections::HashSet::new();
    let mut title = String::new();
    for id in workspace.root.collect_session_ids() {
        let Some(session) = workspace.session(&id, cx) else { continue };
        let raw = label(session.read(cx));
        let name = raw.trim();
        if name.is_empty() || !seen.insert(name.to_owned()) {
            continue;
        }
        if !title.is_empty() {
            title.push('/');
        }
        title.push_str(name);
    }
    if title.is_empty() { "Workspace".into() } else { title }
}

// Search and rename use the connection identity even while tabs display live titles.
pub(super) fn workspace_name(workspace: &netcatty_terminal::SplitWorkspaceView, cx: &App) -> String {
    if let Some(name) = &workspace.custom_name {
        return name.clone();
    }
    if !workspace.generated_title {
        return "Workspace".into();
    }
    joined_workspace_labels(workspace, cx, |session| {
        session.custom_name.as_ref().filter(|name| !name.is_empty())
            .unwrap_or(&session.label).clone()
    })
}

impl NetcattyShell {
    pub(super) fn on_terminal_pane_action(
        &mut self,
        action: &netcatty_terminal::workspace::RequestPaneAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use netcatty_terminal::workspace::PaneCommand;
        let sid = &action.session_id;
        let tab = self.active_tab_id.clone();
        if self.app_locked
            || self.workspace_controller.workspace_for_session(sid, cx) != Some(tab.as_str())
        {
            return;
        }
        let workspace = self.is_workspace_add_target(&tab, cx);
        match action.command {
            PaneCommand::Detach if workspace => self.detach_terminal_pane(&tab, sid, cx),
            PaneCommand::Detach => {}
            PaneCommand::Rename if !workspace => self.begin_session_name(&tab, window, cx),
            PaneCommand::Rename => {
                let Some(session) = self.workspace_controller.sessions.get_session(sid) else {
                    return;
                };
                let session = session.read(cx);
                let name = session
                    .custom_name
                    .clone()
                    .unwrap_or_else(|| session.label.clone());
                self.open_name_input(&tab, Some(sid.clone()), name, true, window, cx);
            }
        }
    }

    pub(super) fn begin_session_name(&mut self, id: &str, w: &mut Window, cx: &mut Context<Self>) {
        let Some(workspace) = self.workspace_controller.get_workspace(id) else {
            return;
        };
        let ws = workspace.read(cx);
        let (pane, name) = if ws.panes.len() > 1 || self.workspace_tab_ids.contains(id) {
            (None, workspace_name(ws, cx))
        } else {
            let sid = &ws.focused_session_id;
            let Some(session) = self.workspace_controller.sessions.get_session(sid) else {
                return;
            };
            let session = session.read(cx);
            (
                Some(sid.clone()),
                session
                    .custom_name
                    .clone()
                    .unwrap_or_else(|| session.label.clone()),
            )
        };
        self.open_name_input(id, pane, name, false, w, cx);
    }

    fn open_name_input(
        &mut self,
        id: &str,
        pane: Option<String>,
        name: String,
        pane_only: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let messages = netcatty_ui::i18n::Messages::current(cx);
        let placeholder = messages.text(if pane.is_some() {
            "placeholder.sessionName"
        } else {
            "placeholder.workspaceName"
        });
        let field = cx.new(|cx| {
            let mut input = InputState::new(w, cx);
            input.set_placeholder(placeholder, w, cx);
            input.set_value(name, w, cx);
            input
        });
        let sub = cx.subscribe_in(&field, w, |shell, _, event, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                shell.save_session_name(cx);
            } else {
                cx.notify();
            }
        });
        field.update(cx, |input, cx| {
            input.focus(w, cx);
            input.select_all(w, cx);
        });
        self.session_name_dialog = Some(NameDialog {
            tab: id.into(),
            pane,
            pane_only,
            field,
            _input: sub,
        });
        cx.notify();
    }

    pub(super) fn save_session_name(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = &self.session_name_dialog else {
            return;
        };
        let name = dialog.field.read(cx).value().trim().to_owned();
        if name.is_empty() {
            return;
        }
        let tab = dialog.tab.clone();
        let pane = dialog.pane.clone();
        let pane_only = dialog.pane_only;
        self.session_name_dialog = None;
        if let Some(id) = pane {
            if pane_only
                && self.workspace_controller.workspace_for_session(&id, cx) != Some(tab.as_str())
            {
                cx.notify();
                return;
            }
            if let Some(session) = self.workspace_controller.sessions.get_session(&id) {
                session.update(cx, |s, cx| {
                    s.label = name.clone();
                    s.custom_name = Some(name.clone());
                    cx.notify();
                });
            }
        } else if let Some(ws) = self.workspace_controller.get_workspace(&tab) {
            ws.update(cx, |ws, cx| {
                ws.generated_title = false;
                ws.custom_name = Some(name.clone());
                cx.notify();
            });
        }
        if !pane_only {
            if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab) {
                tab.title = name;
            }
        }
        self.persist_session_tabs(cx);
        cx.notify();
    }

    pub(super) fn inline_rename_field_for_tab(&self, tab_id: &str) -> Option<Entity<InputState>> {
        self.session_name_dialog
            .as_ref()
            .filter(|d| !d.pane_only && d.tab == tab_id)
            .map(|d| d.field.clone())
    }

    pub(super) fn render_session_name(
        &self,
        tokens: &NetcattyTokens,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let dialog = self.session_name_dialog.as_ref()?;
        // When the target tab exists in the top tab bar, `top_tabs.rs` mounts
        // `SessionInlineRenameInput` directly inside the tab label slot (`APP-UI-08`).
        if !dialog.pane_only && self.tabs.iter().any(|t| t.id == dialog.tab) {
            return None;
        }
        let ui = to_ui_tokens(tokens);
        let messages = netcatty_ui::i18n::Messages::current(cx);
        let title = messages.text(if dialog.pane.is_some() {
            "dialog.renameSession.title"
        } else {
            "dialog.renameWorkspace.title"
        });
        let field = dialog.field.clone();
        let empty = field.read(cx).value().trim().is_empty();
        let dismiss = cx.weak_entity();
        let commit_owner = cx.weak_entity();
        let cancel_owner = cx.weak_entity();
        let inline_tokens = netcatty_terminal::inline_rename::SessionInlineRenameTokens {
            primary: tokens.accent,
            background: tokens.background,
            foreground: tokens.foreground,
        };
        Some(
            NcDialog::new("session-rename-dialog", title, &ui)
                .width(384.)
                .on_dismiss(move |_, cx| {
                    let _ = dismiss.update(cx, |shell, cx| {
                        shell.session_name_dialog = None;
                        cx.notify();
                    });
                })
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .py(px(8.))
                        .child(messages.text("field.name"))
                        .child(
                            div().debug_selector(|| "session-name-input".into()).child(
                                netcatty_terminal::inline_rename::SessionInlineRenameInput::new(
                                    "session-inline-rename-input",
                                    field,
                                    inline_tokens,
                                )
                                .min_width(320.0)
                                .on_commit(move |_name, _w, cx| {
                                    let _ = commit_owner.update(cx, |shell, cx| {
                                        shell.save_session_name(cx);
                                    });
                                })
                                .on_cancel(move |_w, cx| {
                                    let _ = cancel_owner.update(cx, |shell, cx| {
                                        shell.session_name_dialog = None;
                                        cx.notify();
                                    });
                                }),
                            ),
                        ),
                )
                .footer(
                    div()
                        .flex()
                        .gap(px(8.))
                        .justify_end()
                        .child(
                            NcButton::new("session-name-cancel", &ui)
                                .variant(NcButtonVariant::Ghost)
                                .label(messages.text("common.cancel"))
                                .on_click(cx.listener(|s, _, _, cx| {
                                    s.session_name_dialog = None;
                                    cx.notify();
                                })),
                        )
                        .child(
                            NcButton::new("session-name-save", &ui)
                                .label(messages.text("common.save"))
                                .disabled(empty)
                                .on_click(cx.listener(|s, _, _, cx| s.save_session_name(cx))),
                        ),
                )
                .into_any_element(),
        )
    }
}
