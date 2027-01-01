use crate::chrome::settings::sidebar_search::SearchTarget as _;
use super::*;
mod code;

pub(super) fn open_mcp_editor(
    this: &mut SettingsWindowView,
    existing: Option<&McpServerConfig>,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
        let input_owner = window.window_handle().window_id();
    UiInputRegistry::remove_prefix(input_owner, "settings.ai.mcp.", &mut *cx);
    if let Some(m) = existing {
        this.state.ai_mcp_editing_id = Some(m.id.clone());
        this.state.ai_mcp_editor_transport = m.transport;
        let _ = UiInputRegistry::ensure(
            "settings.ai.mcp.name",
            &m.name,
            "postgres-mcp",
            window,
            &mut *cx,
        );
        let _ = UiInputRegistry::ensure(
            "settings.ai.mcp.command",
            &m.command,
            "npx",
            window,
            &mut *cx,
        );
        let _ = UiInputRegistry::ensure(
            "settings.ai.mcp.args",
            &netcatty_domain::shell_args::format(&m.args),
            "-y @modelcontextprotocol/server-filesystem /tmp",
            window,
            &mut *cx,
        );
        let _ = UiInputRegistry::ensure(
            "settings.ai.mcp.url",
            &m.url,
            "https://mcp.example.com/sse",
            window,
            &mut *cx,
        );
    } else {
        this.state.ai_mcp_editing_id = None;
        this.state.ai_mcp_editor_transport = McpServerTransport::Stdio;
        let _ = UiInputRegistry::ensure(
            "settings.ai.mcp.name",
            "",
            "filesystem-mcp",
            window,
            &mut *cx,
        );
        let _ = UiInputRegistry::ensure(
            "settings.ai.mcp.command",
            "npx",
            "npx or /usr/local/bin/mcp-server",
            window,
            &mut *cx,
        );
        let _ = UiInputRegistry::ensure(
            "settings.ai.mcp.args",
            "",
            "-y @modelcontextprotocol/server-...",
            window,
            &mut *cx,
        );
        let _ = UiInputRegistry::ensure(
            "settings.ai.mcp.url",
            "",
            "https://mcp.example.com/sse",
            window,
            &mut *cx,
        );
    }
    this.state.ai_mcp_servers_expanded = true;
    this.state.ai_mcp_editor_open = true;
    this.state.ai_mcp_editor_error = None;
    UiInputRegistry::focus("settings.ai.mcp.name", window, &mut *cx);
    cx.notify();
}

impl SettingsWindowView {
    pub(in crate::chrome::settings) fn tool_editor_keys(&self, dialog: NcDialog, cx: &mut Context<Self>) -> NcDialog {
        let close = self.select_trigger("tool-editor-close", cx);
        let save = self.select_trigger("tool-editor-save", cx);
        dialog.confirm_keyboard(&close.clone(), cx.listener(move |v, e: &KeyDownEvent, w, cx| {
            match e.keystroke.key.as_str() {
                "tab" if e.keystroke.modifiers.shift && close.is_focused(w) => w.focus(&save, cx),
                "tab" if !e.keystroke.modifiers.shift && save.is_focused(w) => w.focus(&close, cx),
                "tab" if e.keystroke.modifiers.shift => w.focus_prev(cx),
                "tab" => w.focus_next(cx),
                "enter" | "space" if close.is_focused(w) && !e.is_held => {
                    if v.state.ai_mcp_editor_open { v.close_mcp_editor(w, cx); }
                    else { crate::chrome::settings::quick_messages::close(v, w, cx); }
                }
                _ => return,
            }
            w.prevent_default();
            cx.stop_propagation();
        }))
    }

    pub(in crate::chrome::settings) fn close_mcp_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let trigger = self.state.ai_mcp_editing_id.take()
            .map(|id| format!("ai-mcp-edit-{id}"))
            .unwrap_or_else(|| "ai-mcp-add-btn".into());
        self.state.ai_mcp_editor_open = false;
        self.state.ai_mcp_editor_error = None;
        window.focus(&self.select_trigger(&trigger, cx), cx);
        cx.notify();
    }
}

pub(super) fn guidance_button(view: &SettingsWindowView, cx: &mut Context<SettingsWindowView>) -> NcButton {
    use super::external_mcp::{Dialog, guidance};
    let skills = view.state.ai_tool_integration_mode == "Built-in Only";
    let label = crate::chrome::i18n::Messages::current(cx).text(if skills {
        "ai.toolSettings.viewSkills"
    } else {
        "ai.toolSettings.viewPrompt"
    });
    view.tool_opener("ai-mcp-guidance", label, &view.mcp_focus.guidance, cx, move |view, w, cx| {
            view.mcp_focus.guide_scroll = ScrollHandle::new();
            view.mcp_copy_feedback = None;
            view.state.mcp_dialog = Some(if skills {
                guidance::skills(view, w, cx)
            } else {
                w.focus(&view.mcp_focus.copy_guide, cx);
                Dialog::Guidance(guidance::Prompt::new(view))
            });
            cx.notify();
        })
}

pub(super) fn render_tools_subtab(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
        let input_owner = window.window_handle().window_id();
    let messages = crate::chrome::i18n::Messages::current(cx);
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);

    let servers_title = messages.text("ai.mcpServers.title");
    let mut mcp_section = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(section_header(&tokens, servers_title))
                .child(
                    NcButton::new("ai-mcp-add-btn", &ui)
                        .track_focus(&view.select_trigger("ai-mcp-add-btn", cx))
                        .accessibility_label(messages.text("ai.mcpServers.add"))
                        .variant(NcButtonVariant::Outline)
                        .size(NcButtonSize::Compact)
                        .icon(IconName::Plus)
                        .label(messages.text("ai.mcpServers.add"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            open_mcp_editor(this, None, window, cx);
                        })),
                ),
        );

    if view.state.ai_mcp_editor_open {
        let name_state = UiInputRegistry::ensure(
            "settings.ai.mcp.name",
            "",
            "filesystem-mcp",
            window,
            &mut *cx,
        );
        let cmd_state = UiInputRegistry::ensure(
            "settings.ai.mcp.command",
            "npx",
            "npx",
            window,
            &mut *cx,
        );
        let args_state = UiInputRegistry::ensure(
            "settings.ai.mcp.args",
            "",
            "-y @modelcontextprotocol/server-...",
            window,
            &mut *cx,
        );
        let url_state = UiInputRegistry::ensure(
            "settings.ai.mcp.url",
            "",
            "https://mcp.example.com/sse",
            window,
            &mut *cx,
        );
        let transport = view.state.ai_mcp_editor_transport;
        let is_editing = view.state.ai_mcp_editing_id.is_some();

        let title = messages.text(if is_editing { "ai.mcpServers.edit" } else { "ai.mcpServers.add" });
        mcp_section = mcp_section.child(
            view.tool_editor_keys(NcDialog::new("ai-mcp-editor", title, &ui), cx)
                .width(520.)
                .scroll_within_viewport(32.)
                .content_gap(12.)
                .on_close(cx.listener(|v, _, w, cx| v.close_mcp_editor(w, cx)))
                .child(
                            NcSegmentedControl::new(
                                "ai-mcp-transport-seg",
                                vec![
                                    NcSegmentItem::new("stdio", "Stdio"),
                                    NcSegmentItem::new("http", "HTTP / SSE"),
                                ],
                                transport.id(),
                                &ui,
                            )
                            .full_width(false)
                            .item_height(26.0)
                            .on_select(view_value_cb(cx, |this, id: SharedString, _, cx| {
                                this.state.ai_mcp_editor_transport = if id.as_ref() == "http" {
                                    McpServerTransport::Http
                                } else {
                                    McpServerTransport::Stdio
                                };
                                cx.notify();
                            })),
                )
                .child(
                    NcField::new(messages.text("ai.mcpServers.name"), &ui)
                        .required(true)
                        .control(NcInput::new(&name_state, &ui).size(NcInputSize::Sm)),
                )
                .when(transport == McpServerTransport::Stdio, |el| {
                    el.child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .child(
                                NcField::new(messages.text("ai.mcpServers.command"), &ui).required(true).control(
                                    NcInput::new(&cmd_state, &ui)
                                        .size(NcInputSize::Sm)
                                        .monospace(true),
                                ),
                            )
                            .child(
                                NcField::new(messages.text("ai.mcpServers.args"), &ui).control(
                                    NcInput::new(&args_state, &ui)
                                        .size(NcInputSize::Sm)
                                        .monospace(true),
                                ),
                            ),
                    )
                })
                .when(transport == McpServerTransport::Http, |el| {
                    el.child(
                        NcField::new(messages.text("ai.mcpServers.url"), &ui)
                            .required(true)
                            .control(
                                NcInput::new(&url_state, &ui)
                                    .size(NcInputSize::Sm)
                                    .monospace(true),
                            ),
                    )
                })
                .when_some(view.state.ai_mcp_editor_error.clone(), |el, err| {
                    el.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(tokens.destructive)
                            .child(err),
                    )
                })
                .footer(
                    div()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .gap(px(8.0))
                        .child(
                            NcButton::new("ai-mcp-cancel", &ui)
                                .accessibility_label(messages.text("common.cancel"))
                                .variant(NcButtonVariant::Outline)
                                .size(NcButtonSize::Compact)
                                .label(messages.text("common.cancel"))
                                .on_click(cx.listener(|v, _, w, cx| v.close_mcp_editor(w, cx))),
                        )
                        .child(
                            NcButton::new("ai-mcp-save", &ui)
                                .track_focus(&view.select_trigger("tool-editor-save", cx))
                                .accessibility_label(messages.text("ai.mcpServers.save"))
                                .variant(NcButtonVariant::Default)
                                .size(NcButtonSize::Compact)
                                .icon(IconName::Check)
                                .label(messages.text("ai.mcpServers.save"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let name = UiInputRegistry::value(input_owner, "settings.ai.mcp.name", &*cx)
                                        .trim()
                                        .to_string();
                                    let command =
                                        UiInputRegistry::value(input_owner, "settings.ai.mcp.command", &*cx)
                                            .trim()
                                            .to_string();
                                    let args = UiInputRegistry::value(input_owner, "settings.ai.mcp.args", &*cx);
                                    let url = UiInputRegistry::value(input_owner, "settings.ai.mcp.url", &*cx)
                                        .trim()
                                        .to_string();
                                    let transport = this.state.ai_mcp_editor_transport;
                                    if name.is_empty() {
                                        this.state.ai_mcp_editor_error =
                                            Some(messages.text("ai.mcpServers.missingName").to_string());
                                        cx.notify();
                                        return;
                                    }
                                    if transport == McpServerTransport::Stdio && command.is_empty()
                                    {
                                        this.state.ai_mcp_editor_error = Some(
                                            messages.text("ai.mcpServers.missingCommand").to_string(),
                                        );
                                        cx.notify();
                                        return;
                                    }
                                    if transport == McpServerTransport::Http && url.is_empty() {
                                        this.state.ai_mcp_editor_error = Some(
                                            messages.text("ai.mcpServers.missingUrl").to_string(),
                                        );
                                        cx.notify();
                                        return;
                                    }
                                    let args = if transport == McpServerTransport::Stdio {
                                        let Some(argv) = netcatty_domain::shell_args::parse_balanced(&args) else {
                                            this.state.ai_mcp_editor_error = Some(messages.text("ai.mcpServers.invalidArgs").to_string());
                                            cx.notify();
                                            return;
                                        };
                                        argv
                                    } else {
                                        Vec::new()
                                    };
                                    if let Some(edit_id) = this.state.ai_mcp_editing_id.clone() {
                                        if let Some(existing) = this
                                            .state
                                            .ai_mcp_servers
                                            .iter_mut()
                                            .find(|m| m.id == edit_id)
                                        {
                                            existing.name = name;
                                            existing.transport = transport;
                                            existing.command = command;
                                            existing.args = args;
                                            existing.url = url;
                                        }
                                    } else {
                                        let id = format!(
                                            "mcp-{}",
                                            uuid::Uuid::new_v4()
                                                .simple()
                                                .to_string()
                                                .chars()
                                                .take(8)
                                                .collect::<String>()
                                        );
                                        this.state.ai_mcp_servers.push(McpServerConfig {
                                            id,
                                            name,
                                            transport,
                                            command,
                                            args,
                                            url,
                                            enabled: true,
                                        });
                                    }
                                    this.persist_settings(&*cx);
                                    this.close_mcp_editor(window, cx);
                                })),
                        ),
                ),
        );
    }

    if view.state.ai_mcp_servers.is_empty() {
        mcp_section = mcp_section.child(setting_card(
            &tokens,
            vec![
                div()
                    .w_full()
                    .py(px(18.0))
                    .text_size(px(12.5))
                    .text_color(tokens.muted_foreground)
                    .child(messages.text("ai.mcpServers.empty"))
                    .into_any_element(),
            ],
        ));
    } else {
        mcp_section = mcp_section.child(setting_card(
            &tokens,
            view.state
                .ai_mcp_servers
                .iter()
                .enumerate()
                .map(|(idx, srv)| {
                    let srv_clone = srv.clone();
                    setting_row(
                        &tokens,
                        srv.name.clone(),
                        None,
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                NcBadge::new(srv.transport.label(), &ui)
                                    .variant(NcBadgeVariant::Secondary),
                            )
                            .child(
                                NcButton::new(
                                    SharedString::from(format!("ai-mcp-edit-{}", srv.id)),
                                    &ui,
                                )
                                .track_focus(&view.select_trigger(&format!("ai-mcp-edit-{}", srv.id), cx))
                                .accessibility_label(messages.text("ai.mcpServers.edit"))
                                .variant(NcButtonVariant::Outline)
                                .size(NcButtonSize::Xs)
                                .label(messages.text("common.edit"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    open_mcp_editor(this, Some(&srv_clone), window, cx);
                                })),
                            )
                            .child(render_toggle(
                                SharedString::from(format!("ai-mcp-toggle-{}", srv.id)),
                                &tokens,
                                srv.enabled,
                                move |this, _, cx| {
                                    if let Some(m) = this.state.ai_mcp_servers.get_mut(idx) {
                                        m.enabled = !m.enabled;
                                        this.persist_settings(&*cx);
                                    }
                                },
                                cx,
                            ))
                            .child(
                                NcButton::new(
                                    SharedString::from(format!("ai-mcp-rm-{}", srv.id)),
                                    &ui,
                                )
                                .variant(NcButtonVariant::Ghost)
                                .size(NcButtonSize::IconXs)
                                .icon(IconName::Trash)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if idx < this.state.ai_mcp_servers.len() {
                                        this.state.ai_mcp_servers.remove(idx);
                                        this.persist_settings(&*cx);
                                    }
                                    cx.notify();
                                })),
                            ),
                    )
                })
                .collect(),
        ));
    }

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(24.0))
        .capture_key_down(cx.listener(|v, e: &KeyDownEvent, w, cx| {
            if e.keystroke.key == "escape" && v.state.ai_mcp_editor_open {
                v.close_mcp_editor(w, cx);
            } else if e.keystroke.key == "escape" && v.quick_editor.is_some() {
                crate::chrome::settings::quick_messages::close(v, w, cx);
            } else if matches!(e.keystroke.key.as_str(), "enter" | "space")
                && e.keystroke.modifiers == Default::default() && !e.is_held
                && v.state.ai_mcp_servers_expanded && !v.state.ai_mcp_editor_open
                && v.quick_editor.is_none()
            {
                if v.select_trigger("ai-mcp-add-btn", cx).is_focused(w) {
                    open_mcp_editor(v, None, w, cx);
                } else if let Some(server) = v.state.ai_mcp_servers.iter().find(|s| {
                    v.select_trigger(&format!("ai-mcp-edit-{}", s.id), cx).is_focused(w)
                }).cloned() {
                    open_mcp_editor(v, Some(&server), w, cx);
                } else { return; }
            } else { return; }
            w.prevent_default();
            cx.stop_propagation();
        }))
        .child(div().w_full().flex().flex_col().gap(px(8.))
            .child(div().w_full().min_h(px(32.)).flex().justify_between().items_center()
                .child(section_header(&tokens, messages.text("ai.toolAccess.title")))
                .child(div().id("ai-mcp-servers-tip")
                    .tooltip(move |w, cx| netcatty_ui::controls::nc_tooltip_builder(servers_title, ui)(w, cx))
                    .child(NcButton::new("ai-mcp-servers-toggle", &ui)
                    .size(NcButtonSize::IconXs)
                    .variant(NcButtonVariant::Ghost)
                    .icon(IconName::Server)
                    .accessibility_label(servers_title)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.state.ai_mcp_servers_expanded = !view.state.ai_mcp_servers_expanded;
                        cx.notify();
                    })))))
            .child(setting_card(
                &tokens,
                vec![
                    div().w_full().flex().items_center().gap(px(16.)).py(px(12.))
                        .child(div().flex_1().min_w_0().text_size(px(12.)).line_height(px(16.))
                            .text_color(tokens.muted_foreground).child(messages.text("ai.toolAccess.description")))
                        .child(div().flex_shrink_0().flex().items_center().gap(px(8.)).child(render_select_dropdown(
                            "ai-tool-integration",
                            view,
                            &tokens,
                            view.state.ai_tool_integration_mode,
                            &[
                                ("MCP + Built-in Tools", messages.text("ai.toolAccess.mode.mcp")),
                                ("Built-in Only", messages.text("ai.toolAccess.mode.skills")),
                                ("Disabled", messages.text("common.disabled")),
                            ],
                            192.0,
                            |this, chosen, _, cx| {
                                this.state.ai_tool_integration_mode = match chosen.as_ref() {
                                    "MCP + Built-in Tools" => "MCP + Built-in Tools",
                                    "Built-in Only" => "Built-in Only",
                                    _ => "Disabled",
                                };
                                this.persist_settings(&*cx);
                            },
                            cx,
                        )).when(view.state.ai_tool_integration_mode == "Built-in Only", |row| {
                            row.child(guidance_button(view, cx))
                        }),
                    ).at_setting("ai-tool-access-mode", view, cx),
                ],
            )),
        )
        .when(view.state.ai_mcp_servers_expanded, |d| d.child(mcp_section))
        .child(super::external_mcp::section(view,window,cx))
        .child(crate::chrome::settings::ai_privacy::render_section(view, cx))
        .child(div().w_full().flex().flex_col().gap(px(8.))
            .child(section_header(&tokens, messages.text("ai.chatShortcuts.title")).min_h(px(32.)))
            .child(setting_card(&tokens, vec![
                    setting_row(
                        &tokens,
                        messages.text("ai.chatShortcuts.selectionAction"),
                        Some(messages.text("ai.chatShortcuts.selectionAction.description")),
                        render_toggle(
                            "ai-selection-action",
                            &tokens,
                            view.state.ai_terminal_selection_action,
                            |this, _, cx| {
                                this.state.ai_terminal_selection_action =
                                    !this.state.ai_terminal_selection_action;
                                cx.set_global(netcatty_terminal::SelectionAiAction(this.state.ai_terminal_selection_action));
                                cx.refresh_windows();
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ).at_setting("ai-chat-shortcuts-selection", view, cx),
            ]))
        )
        .child(crate::chrome::settings::title_preferences::section(view,window,cx))
        .child(crate::chrome::settings::user_skills::section(view, cx)
            .at_setting("ai-user-skills", view, cx))
        .child(crate::chrome::settings::quick_messages::section(view, cx)
            .at_setting("ai-quick-messages", view, cx))
}


/// Resolve displayed text and empty-state muted flag matching Electron `CopyableCodeBlock.tsx:35-52`.
pub(super) fn copyable_code_display<'a>(value: &'a str, empty_label: &'a str) -> (&'a str, bool) {
    if value.is_empty() {
        (empty_label, true)
    } else {
        (value, false)
    }
}

/// Reusable copyable code block matching Electron's `CopyableCodeBlock.tsx` (`settings-851` / `settings-854`).
pub(in crate::chrome::settings) fn copyable_code_block(
    id: &'static str,
    label: Option<&str>,
    code: impl Into<SharedString>,
    view: &SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
    resolve: impl Fn(&mut SettingsWindowView, &mut Context<SettingsWindowView>) -> Option<String> + 'static,
) -> AnyElement {
    let code = code.into();
    let empty = code.is_empty();
    let guide = matches!(id, "tool-access-mcp-prompt" | "cli-skill-file");
    crate::assets::ensure_mono_fonts_registered(cx);
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let copied = !empty && view.mcp_copy_feedback.is_some_and(|(key, _)| key == id);
    let labels = netcatty_ui::i18n::Messages::current(cx);
    let tip = labels.text(if copied { "ai.externalMcp.copied" } else { "ai.externalMcp.copy" });
    let on_copy = cx.listener(move |view, _, window, cx| {
        let Some(text) = resolve(view, cx).filter(|s| !s.is_empty()) else { return };
        let ok = crate::chrome::clipboard::write_text(cx, text);
        if matches!(view.state.mcp_dialog, Some(super::external_mcp::Dialog::Http { .. })) {
            // Keep clipboard failures independent of apply/retry and status polling.
            view.mcp_http_copy_failed = !ok;
            if !ok {
                let controls = &view.mcp_focus.http_controls;
                controls.scroll.set_offset(point(px(0.), px(0.)));
                window.focus(&controls.error, cx);
            }
        } else {
            view.mcp_block_copy_failed = (!ok).then_some(id);
            if guide { view.mcp_focus.guide_reveal.request(!ok); }
        }
        if !ok {
            view.mcp_copy_feedback = None;
            cx.notify();
            return;
        }
        // A second copy, even of the same field, gets its own full feedback interval.
        let ticket = (id, uuid::Uuid::new_v4());
        view.mcp_copy_feedback = Some(ticket);
        cx.notify();
        let delay = cx.background_executor().timer(std::time::Duration::from_millis(1200));
        cx.spawn(async move |weak, cx| {
            delay.await;
            let _ = weak.update(cx, |view, cx| {
                if view.mcp_copy_feedback == Some(ticket) {
                    view.mcp_copy_feedback = None;
                    cx.notify();
                }
            });
        }).detach();
    });
    let border = tokens.border.alpha(0.60);
    let bg = tokens.muted.alpha(0.20);
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let unavailable = labels.text("ai.externalMcp.unavailable");
    let (empty_text, _) = copyable_code_display("", unavailable);
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .when_some(label, |col, lbl| {
            col.child(
                div()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(muted)
                    .child(lbl.to_string()),
            )
        })
        .child(
            div()
                .relative()
                .w_full()
                .rounded(px(RADIUS_MD))
                .border_1()
                .border_color(border)
                .bg(bg)
                .child(
                    div()
                        .id(SharedString::from(format!("code-block-{id}")))
                        .w_full()
                        .when(id != "tool-access-mcp-prompt", |block| {
                            block.max_h(px(160.0)).overflow_y_scroll()
                        })
                        .px(px(12.0))
                        .py(px(10.0))
                        .pr(px(if guide { 44. } else { 80. }))
                        .font_family(MONO_FONT_FAMILY)
                        .font_weight(FontWeight::NORMAL)
                        .text_size(px(12.))
                        .line_height(px(20.0))
                        .text_color(fg)
                        .when(empty && !guide, |body| body
                            .debug_selector(move || format!("code-block-{id}-unavailable"))
                            .text_color(muted)
                            .child(empty_text))
                        .when(!empty, |body| body.child(code::Preview(code))),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(6.0))
                        .right(px(6.0))
                        .child(
                            div()
                                .when(guide, |row| view.mcp_focus.guide_reveal.track(row, &view.mcp_focus.guide_scroll, false))
                                .id(SharedString::from(format!("code-block-copy-{id}")))
                                .debug_selector(move || format!("code-block-{id}-{}", if copied { "copied" } else { "copy" }))
                                .tooltip(move |w, cx| {
                                    netcatty_ui::controls::nc_tooltip_builder(tip, ui)(w, cx)
                                })
                                .child(
                                    NcButton::new(
                                        SharedString::from(format!("code-block-btn-{id}")),
                                        &ui,
                                    )
                                    .variant(NcButtonVariant::Ghost)
                                    .size(NcButtonSize::IconXs)
                                    .icon(if copied { IconName::Check } else { IconName::Copy })
                                    .icon_size(px(14.))
                                    .text_colors(if copied { rgb(0x10b981).into() } else { muted }, fg)
                                    .when(guide && !empty, |button| button.track_focus(&view.mcp_focus.copy_guide))
                                    .when_some(view.mcp_focus.http_controls.copy.get(id).filter(|_| !empty && matches!(view.state.mcp_dialog, Some(super::external_mcp::Dialog::Http { .. }))), |button, handle| button.track_focus(handle))
                                    .when(!empty, |button| {
                                        if matches!(view.state.mcp_dialog, Some(super::external_mcp::Dialog::Clients(_))) {
                                            if let Some(h) = view.mcp_focus.client_controls.copy.get(id) {
                                                return button.track_focus(h);
                                            }
                                        }
                                        button
                                    })
                                    .disabled(empty)
                                    .accessibility_label(tip)
                                    .on_click(on_copy),
                                ),
                        ),
                ),
        )
        .when(view.mcp_block_copy_failed == Some(id), |body| body.child(
            div().when(guide, |row| view.mcp_focus.guide_reveal.track(row, &view.mcp_focus.guide_scroll, true))
                .id("mcp-block-copy-error")
                .debug_selector(|| "mcp-block-copy-error".into())
                .role(gpui_kit::Role::Alert)
                .text_size(px(12.))
                .text_color(tokens.destructive)
                .child(labels.text("ai.externalMcp.copyFailed"))
        ))
        .into_any_element()
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn copyable_code_display_shows_empty_label_when_value_is_empty() {
    assert_eq!(copyable_code_display("", "Unavailable"), ("Unavailable", true));
    assert_eq!(
        copyable_code_display("export NETCATTY_TOKEN=abc", "Unavailable"),
        ("export NETCATTY_TOKEN=abc", false)
    );
}
