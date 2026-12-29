use super::*;

pub(super) struct ShellRootChromeArgs {
    pub(super) ordered_ids: Vec<String>,
    pub(super) tokens: crate::theme::NetcattyTokens,
    pub(super) window_opacity: f32,
    pub(super) frosted_glass_active: bool,
    pub(super) ui_font_family: SharedString,
    pub(super) presented_tabs: Vec<WorkTabItem>,
    pub(super) is_translucent: bool,
    pub(super) active_tab_id: String,
    pub(super) playback_fullscreen: bool,
    pub(super) tree_surface: bool,
    pub(super) tree_fraction: f32,
    pub(super) transfer_badge: crate::chrome::sftp::global_center::Badge,
    pub(super) sync_summary: crate::chrome::overlays::SyncPopoverSummary,
    pub(super) body_with_overlays: Stateful<Div>,
    pub(super) live_tab_agents: std::collections::HashMap<
        String,
        (&'static str, netcatty_terminal::session_title::Activity),
    >,
    pub(super) live_tab_shells:
        std::collections::HashMap<String, crate::chrome::shell_icon::ShellIcon>,
    pub(super) editor_top_tabs: Vec<EditorTopTabItem>,
    pub(super) app_lock_enabled: bool,
    pub(super) render_children: bool,
    pub(super) live_tab_workspace_meta: std::collections::HashMap<String, (usize, bool, bool)>,
    pub(super) active_toasts: Vec<crate::chrome::overlays::ToastItem>,
}

impl NetcattyShell {
    pub(super) fn render_shell_root_chrome(
        &mut self,
        args: ShellRootChromeArgs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let ShellRootChromeArgs {
            ordered_ids,
            tokens,
            window_opacity,
            frosted_glass_active,
            ui_font_family,
            presented_tabs,
            is_translucent,
            active_tab_id,
            playback_fullscreen,
            tree_surface,
            tree_fraction,
            transfer_badge,
            sync_summary,
            body_with_overlays,
            live_tab_agents,
            live_tab_shells,
            editor_top_tabs,
            app_lock_enabled,
            render_children,
            live_tab_workspace_meta,
            active_toasts,
        } = args;
        let _ = (
            &ordered_ids,
            frosted_glass_active,
            tree_surface,
            tree_fraction,
            app_lock_enabled,
        );
        let content = div()
            .id("netcatty-shell-content")
            .debug_selector(|| "netcatty-shell-content".into())
            .size_full()
            .rounded_none()
            .when(!is_translucent, |this| this.bg(tokens.background))
            .text_color(tokens.foreground)
            .font(ui_font(ui_font_family))
            .flex()
            .flex_col()
            .overflow_hidden()
            .when(is_translucent, |this| this.opacity(window_opacity))
            // A session tab dragged back over the tab bar leaves the terminal drop zone.
            .on_drag_move::<crate::chrome::top_tabs::TopTabDrag>(cx.listener(
                |shell,
                 event: &gpui_kit::DragMoveEvent<crate::chrome::top_tabs::TopTabDrag>,
                 _,
                 cx| {
                    if f32::from(event.event.position.y) < crate::chrome::top_tabs::titlebar_height(cx) {
                        shell.cancel_tab_drag_over_workspace(cx);
                    }
                },
            ))
            // A tab drag released anywhere the terminal stage did not take it (side panel,
            // title bar chrome) ends the workspace preview; GPUI only delivers this when no
            // inner element handled the drop.
            .on_drop(
                cx.listener(|shell, _: &crate::chrome::top_tabs::TopTabDrag, _, cx| {
                    shell.cancel_tab_drag_over_workspace(cx);
                }),
            )
            .on_mouse_move(
                cx.listener(|shell, event: &gpui_kit::MouseMoveEvent, _, cx| {
                    if cx
                        .try_global::<netcatty_terminal::workspace::PaneDragPointer>()
                        .is_some()
                    {
                        shell.follow_pane_drag_pointer(event.position, cx);
                    }
                }),
            )
            // 1. Top tab bar (36px, doubles as frameless titlebar drag region)
            .when(!playback_fullscreen, |e| {
                e.child(top_tabs::render_top_tabs(
                    &tokens,
                    &presented_tabs,
                    |tab, cx| {
                        let host = tab
                            .host_id
                            .as_deref()
                            .and_then(|id| self.vault_runtime.as_ref()?.find_domain_host(id));
                        let (pane_count, is_workspace, has_activity) = live_tab_workspace_meta
                            .get(&tab.id)
                            .copied()
                            .unwrap_or((1, false, false));
                        let endpoint = (!is_workspace && pane_count == 1 && tab.kind == WorkTabKind::Ssh)
                            .then(|| self.workspace_controller.focused_session_id(&tab.id, cx))
                            .flatten()
                            .and_then(|id| {
                                let sessions = &self.workspace_controller.sessions;
                                let session = sessions.get_session(&id)?;
                                let live = session.read(cx);
                                let launch = sessions.session_launch_spec(&id);
                                let fallback = live.network_target.is_none()
                                    .then(|| launch.and_then(TerminalLaunchSpec::network_target)).flatten();
                                top_tabs::session_tab_endpoint(
                                    &live.protocol, live.ssh_transport.as_ref(),
                                    live.network_target.as_ref().or(fallback.as_ref())?,
                                )
                            });
                        top_tabs::TabAvatar {
                            endpoint,
                            agent: live_tab_agents.get(&tab.id).copied(),
                            protocol: host.map(|h| {
                                crate::runtime::vault_runtime::domain_proto_to_ui(
                                    h.protocol.as_ref(),
                                )
                            }),
                            appearance: host.and_then(host_avatar_override),
                            shell: if tab.kind == WorkTabKind::Local {
                                self.local_sessions
                                    .get(&tab.id)
                                    .and_then(|row| row.local_shell_icon.as_deref())
                                    .or_else(|| host.and_then(|h| h.local_shell_icon.as_deref()))
                                    .and_then(crate::chrome::shell_icon::ShellIcon::named)
                                    .or_else(|| live_tab_shells.get(&tab.id).copied())
                            } else {
                                None
                            },
                            pane_count,
                            is_workspace,
                            has_activity,
                            inline_rename_field: self.inline_rename_field_for_tab(&tab.id),
                        }
                    },
                    &editor_top_tabs,
                    &ordered_ids,
                    active_tab_id.as_str(),
                    tree_surface,
                    self.sidebar_open,
                    tree_fraction,
                    self.root_tabs_anim_gen,
                    transfer_badge,
                    &sync_summary,
                    self.sync_trigger_bounds.clone(),
                    self.transfer_trigger_bounds.clone(),
                    self.quick_controls.trigger_bounds.clone(),
                    &self.tabs_scroll_handle,
                    &self.active_tab_scroll,
                    &self.tab_overflow,
                    self.top_bar_popover,
                    app_lock_enabled,
                    &self.titlebar_drag_pending,
                    |this: &mut Self, action, window, cx| {
                        this.handle_top_tabs_action(action, window, cx)
                    },
                    window,
                    cx,
                ))
            })
            // 2. Optional unobtrusive update available banner
            .when_some(self.render_update_banner(&tokens, cx), |content, banner| {
                content.child(banner)
            })
            // 3. Active surface (Vault, Dual-Pane SFTP + Editor, or Session Workspace + Side Panel + Overlays)
            .child(body_with_overlays)
            .when_some(self.render_pane_drag_ghost(cx), |content, ghost| {
                content.child(ghost)
            });

        // The canvas records the clipped viewport during this frame's prepaint.
        // A missing canvas (e.g. another maximized pane) must hide the native view.
        self.schedule_host_browser_layout(window, cx);

        // Mirror official `html.window-background-blur` renderer path: transparent
        // window backing + content opacity when active (and transparent backing when
        // window opacity < 100%). At 100% opacity, backing stays opaque with no glass effect.
        div()
            .id("netcatty-shell-root")
            .relative()
            .track_focus(&self.focus_handle)
            .key_context("NetcattyShell")
            .when(netcatty_domain::profile_directory::profile_detached(), |root| {
                root.capture_any_mouse_down(cx.listener(|s, _, _, _| s.cancel_startup_landing()))
                    .capture_key_down(cx.listener(|s, _, _, _| s.cancel_startup_landing()))
                    .on_scroll(cx.listener(|s, _, _, _| s.cancel_startup_landing()))
            })
            .on_modifiers_changed(cx.listener(|_, _: &ModifiersChangedEvent, _, cx| cx.notify()))
            .capture_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                let k = &event.keystroke;
                if view.app_locked {
                    let pw_focus = view.app_lock_input.focus_handle(cx);
                    if k.key == "tab" {
                        window.prevent_default();
                        cx.stop_propagation();
                        let ring = view
                            .app_lock_focus
                            .visible_ring(pw_focus, &view.app_lock_state);
                        let cur = ring.iter().position(|h| h.is_focused(window));
                        if let Some(next_idx) =
                            next_app_lock_focus_index(cur, ring.len(), k.modifiers.shift)
                        {
                            ring[next_idx].focus(window, cx);
                        }
                        return;
                    }
                    if !view.app_lock_focus.contains_focus(&pw_focus, window) {
                        if view.app_lock_state.shows_password() {
                            pw_focus.focus(window, cx);
                        } else if view.app_lock_state.system_button_loading() {
                            view.app_lock_focus.use_password_btn.focus(window, cx);
                        } else {
                            view.app_lock_focus.system_unlock_btn.focus(window, cx);
                        }
                    }
                    if k.key == "escape"
                        || ((k.modifiers.platform || k.modifiers.control)
                            && !is_app_lock_text_edit_shortcut(
                                k.key.as_str(),
                                k.modifiers.platform,
                                k.modifiers.control,
                            ))
                    {
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                    return;
                }
                if !view.plugin_prompts.is_empty() {
                    if k.key == "escape" {
                        window.prevent_default();
                        cx.stop_propagation();
                        view.cancel_plugin_prompt(window, cx);
                    }
                    return;
                }
                if !view.app_locked
                    && k.key == "escape"
                    && view
                        .editor_state
                        .unsaved_prompt
                        .pending
                        .as_ref()
                        .is_some_and(|p| {
                            !matches!(
                                p.target,
                                crate::chrome::editor::PendingCloseTarget::DetachedTab(_)
                            )
                        })
                {
                    window.prevent_default();
                    cx.stop_propagation();
                    view.handle_editor_action(
                        EditorAction::ResolveUnsavedPrompt(
                            crate::chrome::editor::UnsavedChoice::Cancel,
                        ),
                        cx,
                    );
                    return;
                }
                if !view.app_locked && k.key == "escape" && view.cancel_vault_name(cx) {
                    window.prevent_default();
                    cx.stop_propagation();
                    return;
                }
                if let Some(slot) = cx
                    .global::<crate::chrome::top_tabs::shortcuts::NumberShortcuts>()
                    .slot(k)
                {
                    // A grabbed remote canvas owns the chord, including its key-up.
                    if window.context_stack().iter().any(|ctx| {
                        ctx.secondary().any(|entry| entry.key.as_ref() == "remote_desktop_capture")
                    }) {
                        return;
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                    view.switch_to_shortcut_slot(slot, window, cx);
                }
            }))
            // Throttled user activity tracking for App Lock idle timeout (`shell-251`)
            .capture_any_mouse_down(cx.listener(|this, _, _, cx| {
                this.record_lock_activity(cx);
                if !this.app_locked && this.vault_snippet_shortkey_recording() {
                    this.vault_subpages.snippets.cancel_shortkey_recording();
                    cx.notify();
                }
            }))
            .capture_key_down(cx.listener(|this, _, _, cx| this.record_lock_activity(cx)))
            .on_scroll(cx.listener(|this, _, _, cx| this.record_lock_activity(cx)))
            .child(Self::layout_resize_events(cx))
            .on_action(cx.listener(Self::on_toggle_quick_switcher))
            .on_action(cx.listener(Self::on_open_settings_action))
            .on_action(cx.listener(Self::on_new_local_shell_action))
            .on_action(cx.listener(Self::on_reopen_closed_tab_action))
            .on_action(cx.listener(Self::on_close_active_tab_action))
            .on_action(cx.listener(|this, _: &SwitchTab1, window, cx| {
                this.switch_to_shortcut_slot(1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchTab2, window, cx| {
                this.switch_to_shortcut_slot(2, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchTab3, window, cx| {
                this.switch_to_shortcut_slot(3, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchTab4, window, cx| {
                this.switch_to_shortcut_slot(4, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchTab5, window, cx| {
                this.switch_to_shortcut_slot(5, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchTab6, window, cx| {
                this.switch_to_shortcut_slot(6, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchTab7, window, cx| {
                this.switch_to_shortcut_slot(7, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchTab8, window, cx| {
                this.switch_to_shortcut_slot(8, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchTab9, window, cx| {
                this.switch_to_shortcut_slot(9, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SplitHorizontalAction, _, cx| {
                this.on_split_action(true, cx);
            }))
            .on_action(cx.listener(|this, _: &SplitVerticalAction, _, cx| {
                this.on_split_action(false, cx);
            }))
            .on_action(cx.listener(
                |view, action: &netcatty_terminal::workspace::RequestAppendSession, window, cx| {
                    view.open_workspace_add_picker(&action.workspace_id, window, cx);
                },
            ))
            .on_action(cx.listener(Self::on_terminal_pane_action))
            .on_key_down(cx.listener(Self::on_search_shortcut))
            .on_action(cx.listener(Self::on_dismiss_overlay_action))
            .size_full()
            .bg(if is_translucent || frosted_glass_active {
                transparent_black()
            } else {
                tokens.background
            })
            .when(render_children, |root| root.child(content)
                .children(self.render_plugin_placement(false,window,cx)))
            .when_some(
                self.workspace_add_dialog
                    .as_ref()
                    .filter(|_| render_children && !self.app_locked),
                |root, dialog| {
                    root.child(
                        deferred(div().absolute().inset_0().child(dialog.picker.clone()))
                            .with_priority(netcatty_ui::overlay::Z_DIALOG),
                    )
                },
            )
            .when(
                render_children && !self.app_locked && self.quick_switcher_open,
                |this| {
                    let hosts = self.all_hosts_flat();
                    let items = self.quick_switcher_items(&hosts, &presented_tabs, cx);
                    self.quick_switcher_selected = netcatty_ui::virtual_list::clamp_list_index(
                        self.quick_switcher_selected as isize,
                        items.len(),
                    );
                    this.child(render_quick_switcher(
                        &tokens,
                        &self.quick_switcher_input,
                        self.workspace_add_dialog.is_some(),
                        self.quick_switcher_selected,
                        self.quick_switcher_keyboard_nav,
                        &self.quick_switcher_scroll,
                        window,
                        &hosts,
                        &items,
                        |view: &mut Self, action, window, cx| {
                            view.handle_overlay_action(action, window, cx)
                        },
                        cx,
                    ))
                },
            )
            .when(!self.app_locked && render_children, |root| {
                root.children(self.render_plugin_prompt(&tokens, window, cx))
                    .children(self.render_session_name(&tokens.security_surface(), cx))
                    .children(self.render_protocol_dialog(&tokens.security_surface(), cx))
                    .children(self.render_library_menu(&tokens, cx))
                    .children(self.render_library_dialog(&tokens.security_surface(), window, cx))
                    .children(self.render_log_appearance(&tokens, window, cx))
                    .children(self.render_recording_save(&tokens.security_surface(), cx))
                    .children(self.render_quick_script_editor(
                        &tokens.security_surface(),
                        window,
                        cx,
                    ))
                    .children(self.script_dialogs.render(
                        crate::ui_bridge::to_ui_tokens(&tokens.security_surface()),
                        window,
                        cx,
                    ))
                    .children(self.render_sync_recovery(&tokens.security_surface(), cx))
            })
            .when(
                !self.app_locked
                    && (self.editor_state.unsaved_prompt.pending.is_some()
                        || ((self.editor_state.file_opener.is_some()
                            || (self.editor_state.modal.is_some() && self.loading_editor_pane().is_none()))
                            && (self.active_tab_id == SFTP_TAB_ID
                                || self.active_tab_id.starts_with(EDITOR_TAB_ID_PREFIX)
                                || self.tabs.iter().any(|tab| {
                                    tab.id == self.active_tab_id
                                        && matches!(tab.kind, WorkTabKind::Ssh | WorkTabKind::Local)
                                })))),
                |root| {
                    root.child(crate::chrome::editor::render_editor_overlays(
                        &tokens,
                        &self.editor_state,
                        window.viewport_size().width,
                        self.loading_editor_pane().is_some(),
                        Self::handle_editor_overlay_action,
                        cx,
                    ))
                },
            )
            .when(
                !self.app_locked && self.active_tab_id != SFTP_TAB_ID,
                |root| {
                    let sidebar_open = self.side_panel_state.open
                        && self.side_panel_state.has_tool(SidePanelTool::Sftp);
                    let modal = self.sftp_state.visible_modal().filter(|modal| {
                        matches!(modal, SftpModalState::Conflict { .. })
                            || (sidebar_open && modal.belongs_to_sidebar())
                    });
                    root.when_some(modal, |root, modal| {
                        root.child(crate::chrome::sftp::modals::render_sftp_modal(
                            &tokens,
                            &self.sftp_state,
                            modal,
                            |shell: &mut Self, action, _, cx| shell.handle_sftp_action(action, cx),
                            cx,
                        ))
                    })
                },
            )
            .when(
                !self.app_locked && self.host_probe_auth.visible_modal().is_none(),
                |root| {
                    root.children(self.render_host_probe(&tokens.security_surface(), window, cx))
                },
            )
            .when(
                !self.app_locked && self.port_auth.visible_modal().is_none(),
                |root| {
                    root.when_some(
                        self.host_probe_auth
                            .state()
                            .and_then(|st| st.visible_modal().map(|m| (st, m))),
                        |root, (st, modal)| {
                            root.child(crate::chrome::sftp::modals::render_sftp_modal(
                                &tokens,
                                st,
                                modal,
                                |s: &mut Self, action, _w, cx| {
                                    // A connection test waits for an explicit key decision.
                                    if !matches!(action, SftpAction::DismissHostKeyVerification(_))
                                    {
                                        s.host_probe_auth.apply(action);
                                        cx.notify();
                                    }
                                },
                                cx,
                            ))
                        },
                    )
                },
            )
            .when(!self.app_locked, |root| {
                root.when_some(
                    self.port_auth
                        .state()
                        .and_then(|st| st.visible_modal().map(|m| (st, m))),
                    |root, (st, modal)| {
                        root.child(crate::chrome::sftp::modals::render_sftp_modal(
                            &tokens,
                            st,
                            modal,
                            |s: &mut Self, action, _w, cx| {
                                s.port_auth.apply(action);
                                cx.notify();
                            },
                            cx,
                        ))
                    },
                )
            })
            .when(!self.app_locked, |root| {
                let prompt = self.paste_confirmation.as_ref().and_then(|(source, id)| {
                    source
                        .update(cx, |v, cx| v.window_paste_dialog(*id, window, cx))
                        .ok()
                        .flatten()
                });
                root.children(prompt)
            })
            .when(!self.app_locked, |root| {
                root.when_some(self.pending_quit_transfers_count, |r, active_count| {
                    r.child(
                        crate::chrome::overlays::render_quit_transfers_confirm_dialog(
                            &tokens,
                            active_count,
                            |view: &mut Self, action, window, cx| {
                                view.handle_overlay_action(action, window, cx)
                            },
                            cx,
                        ),
                    )
                })
            })
            .when(!self.app_locked && render_children, |root| {
                let notes = &self.vault_subpages.notes;
                let Some(target) = &notes.delete_target else {
                    return root;
                };
                use crate::chrome::vault::aside::{
                    VaultDeleteConfirmDialogProps, render_generic_vault_delete_confirm_dialog,
                };
                use crate::chrome::vault::notes::{NoteDeleteTarget, NotesAction};
                let messages = netcatty_ui::i18n::Messages::current(cx);
                let (name, description_key) = match target {
                    NoteDeleteTarget::Group(path) => {
                        (path.as_str(), "vault.deleteConfirm.noteGroupDesc")
                    }
                    NoteDeleteTarget::Note(id) => (
                        notes
                            .notes
                            .iter()
                            .find(|n| &n.id == id)
                            .map(|n| n.title.as_str())
                            .filter(|t| !t.is_empty())
                            .unwrap_or_else(|| messages.text("notes.title.placeholder")),
                        "vault.deleteConfirm.desc",
                    ),
                };
                let props = VaultDeleteConfirmDialogProps {
                    title: messages.format("vault.deleteConfirm.title", &[("name", name)]),
                    description: messages.text(description_key).into(),
                    confirm_label: messages.text("common.delete").into(),
                    disabled: false,
                };
                root.child(render_generic_vault_delete_confirm_dialog(
                    &tokens,
                    &props,
                    notes.delete_focus.as_ref().map(|(controls, _)| controls),
                    |v: &mut Self, w, cx| {
                        v.handle_vault_action(
                            VaultAction::Subpage(VaultSubpageAction::Notes(
                                NotesAction::ConfirmDelete,
                            )),
                            w,
                            cx,
                        )
                    },
                    |v: &mut Self, w, cx| {
                        v.handle_vault_action(
                            VaultAction::Subpage(VaultSubpageAction::Notes(
                                NotesAction::CancelDelete,
                            )),
                            w,
                            cx,
                        )
                    },
                    cx,
                ))
            })
            .when(self.app_locked, |root| {
                root.child(render_app_lock_overlay(
                    &tokens,
                    &self.app_lock_input,
                    &self.app_lock_focus,
                    &self.app_lock_state,
                    |view: &mut Self, action, window, cx| {
                        view.handle_overlay_action(action, window, cx)
                    },
                    cx,
                ))
            })
            .when(!self.pending_external_mcp_approvals.is_empty(), |root| {
                root.child(render_external_mcp_approvals_host(
                    &self.pending_external_mcp_approvals,
                    &tokens,
                    |view: &mut Self, action, window, cx| {
                        view.handle_overlay_action(action, window, cx)
                    },
                    cx,
                ))
            })
            .when(!active_toasts.is_empty(), |root| {
                root.child(render_toast_stack(
                    &tokens,
                    &active_toasts,
                    |view: &mut Self, action, window, cx| {
                        view.handle_overlay_action(action, window, cx)
                    },
                    cx,
                ))
            })
    }
}

pub(crate) fn group_path_for_host<'a>(groups: &'a [HostGroup], host_id: &str) -> Option<&'a str> {
    groups
        .iter()
        .find(|group| group.hosts.iter().any(|h| h.id == host_id))
        .map(|group| group.path.as_str())
}
