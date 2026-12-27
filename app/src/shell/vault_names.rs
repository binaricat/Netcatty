use super::*;
use crate::chrome::vault::VaultListItem;
use crate::theme::NetcattyTokens;
use gpui_kit::component::input::{InputEvent, InputState};

impl NetcattyShell {
    pub(super) fn sidebar_group_overlays(
        &self,
        tokens: &NetcattyTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        use crate::chrome::vault::VaultUiOverlayState;
        use gpui_kit::assets::IconName;
        use netcatty_ui::prelude::{NcContextMenu, NcContextMenuEntry};
        let input_owner = self.input_owner;
        let state = VaultUiOverlayState::snapshot(input_owner, cx);
        let ui = crate::ui_bridge::to_ui_tokens(tokens);
        let mut layers = Vec::new();
        if let Some((path, pos)) = state.group_menu {
            let text = crate::chrome::i18n::Messages::current(cx);
            let new_host = path.clone();
            let subgroup = path.clone();
            let rename = path.clone();
            let managed = self.vault_runtime.as_ref()
                .and_then(|vault| vault.snapshot().payload.extras.get("managedSources"))
                .and_then(|sources| sources.as_array())
                .is_some_and(|sources| sources.iter().any(|source| {
                    source["groupName"].as_str() == Some(path.as_str())
                }));
            let delete = path.clone();
            let mut entries = vec![
                NcContextMenuEntry::item(
                    "sidebar-group-new-host",
                    text.text("terminal.layer.hostTree.newHostInGroup"),
                )
                .with_icon(IconName::Plus)
                .on_click(cx.listener(move |s, _, w, cx| {
                    VaultUiOverlayState::update(input_owner, cx, |o| o.group_menu = None);
                    s.handle_vault_action(VaultAction::NewHostInGroup(new_host.clone()), w, cx);
                })),
                NcContextMenuEntry::item("sidebar-group-new", text.text("vault.hosts.newGroup"))
                    .with_icon(IconName::Folder)
                    .on_click(cx.listener(move |s, _, w, cx| s.new_tree_group(&subgroup, w, cx))),
                NcContextMenuEntry::item("sidebar-group-rename", text.text("vault.groups.rename"))
                    .with_icon(IconName::FolderOpen)
                    .on_click(cx.listener(move |s, _, w, cx| {
                        s.begin_vault_name(VaultListItem::Group(rename.clone()), w, cx)
                    })),
                NcContextMenuEntry::item("sidebar-group-delete", text.text("vault.groups.delete"))
                    .with_icon(IconName::FolderOpen)
                    .destructive()
                    .on_click(cx.listener(move |shell, _, window, cx| {
                        VaultUiOverlayState::update(input_owner, cx, |o| o.group_menu = None);
                        shell.handle_vault_action(VaultAction::RequestRemoveGroups(vec![delete.clone()],false),window,cx);
                    })),
            ];
            if managed {
                entries.push(
                    NcContextMenuEntry::item(
                        "sidebar-group-unmanage",
                        text.text("vault.managedSource.unmanage"),
                    )
                    .with_icon(IconName::FileSymlink)
                    .on_click(cx.listener(move |s, _, w, cx| {
                        VaultUiOverlayState::update(input_owner, cx, |o| o.group_menu = None);
                        s.select_tab(VAULT_TAB_ID.into(), w, cx);
                        s.handle_vault_action(VaultAction::UnmanageGroup(path.clone()), w, cx);
                    })),
                );
            }
            layers.push(
                NcContextMenu::new("sidebar-group-menu", entries, &ui)
                    .standard_rows(16.).min_w(128.)
                    .position(pos.x.into(), pos.y.into())
                    .on_close(move |_, cx| {
                        VaultUiOverlayState::update(input_owner, cx, |o| o.group_menu = None)
                    })
                    .into_any_element(),
            );
        }
        if let Some(del) = state.delete_group {
            layers.push(crate::chrome::vault::render_delete_group_dialog(input_owner,
                del,
                true,
                ui.security_surface(),
                |s: &mut Self, a, w, cx| s.handle_vault_action(a, w, cx),
                cx,
            ));
        }
        layers
    }

    pub(super) fn refresh_named_rows(&mut self) {
        let Some(vault) = &self.vault_runtime else {
            return;
        };
        vault.flush_managed_changes();
        let mut groups = vault.to_ui_host_groups();
        self.ungrouped_hosts = groups
            .iter()
            .position(|group| group.path.is_empty())
            .map(|i| groups.remove(i).hosts)
            .unwrap_or_default();
        self.groups = groups;
    }

    pub(super) fn new_tree_group(
        &mut self,
        parent: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let base = crate::chrome::i18n::Messages::current(cx).text("vault.groups.unnamed");
        let Some(vault) = self.vault_runtime.as_mut() else {
            return;
        };
        let path = match vault.create_unnamed_group(parent, base) {
            Ok(path) => path,
            Err(e) => {
                toast_error(e.to_string(), None);
                return;
            }
        };
        self.refresh_named_rows();
        let expand = |expanded: &mut HashSet<String>| {
            expanded.extend(netcatty_domain::host_tree::ancestor_group_paths(parent))
        };
        if self.active_tab_id == VAULT_TAB_ID {
            self.update_vault_tree(expand);
        } else {
            self.update_saved_tree_expansion(expand);
        }
        self.begin_vault_name(VaultListItem::Group(path.clone()), window, cx);
        if self.active_tab_id != VAULT_TAB_ID {
            let editor = self.vault_host_viewport.inline_name.as_ref().map(|(_, field)| field.entity_id());
            self.sidebar_host_viewport.reveal_new_group.set(editor);
        }
        self.vault_pending_named_group = Some(path);
    }

    pub(super) fn begin_vault_name(
        &mut self,
        item: VaultListItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.vault_host_viewport.sidebar_hover.dismiss();
        self.host_context_menu = None;
        crate::chrome::vault::VaultUiOverlayState::update(self.input_owner, cx, |s| s.group_menu = None);
        let name = match &item {
            VaultListItem::Host(id) => self.find_host_with_group(id).map(|(h, _)| h.label.clone()),
            VaultListItem::Group(path) => path.rsplit('/').next().map(str::to_owned),
        };
        let Some(name) = name else {
            return;
        };
        self.vault_pending_named_group = None;
        let field = cx.new(|cx| {
            let mut field = InputState::new(window, cx);
            field.set_value(name, window, cx);
            field
        });
        self.vault_name_subscription = Some(cx.subscribe_in(
            &field,
            window,
            |shell, field, event, window, cx| match event {
                InputEvent::Blur => {
                    // Like InlineRenameInput's queued blur, let cancellation or a
                    // new editor win before committing the previous value.
                    let owner = cx.weak_entity();
                    let field = field.clone();
                    window.defer(cx, move |_, cx| {
                        let _ = owner.update(cx, |shell, cx| shell.save_vault_name(&field, cx));
                    });
                }
                InputEvent::PressEnter { .. } if !field.read(cx).is_composing() => {
                    shell.save_vault_name(field, cx);
                }
                _ => {}
            },
        ));
        self.vault_host_viewport.inline_name = Some((item, field.clone()));
        field.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        cx.notify();
    }

    pub(super) fn cancel_vault_name(&mut self, cx: &mut Context<Self>) -> bool {
        if self.vault_host_viewport.inline_name.take().is_none() {
            return false;
        }
        if let Some(path) = self.vault_pending_named_group.take() {
            if let Some(vault) = self.vault_runtime.as_mut() {
                if let Err(e) = vault.cancel_unnamed_group(&path) {
                    toast_error(e.to_string(), None);
                }
                self.refresh_named_rows();
            }
        }
        self.sidebar_host_viewport.reveal_new_group.set(None);
        self.vault_name_subscription = None;
        cx.notify();
        true
    }

    fn save_vault_name(&mut self, field: &Entity<InputState>, cx: &mut Context<Self>) {
        let Some((item, active)) = self.vault_host_viewport.inline_name.clone() else {
            return;
        };
        if &active != field {
            return;
        }
        let value = field.read(cx).value();
        let value = value.trim_matches(netcatty_domain::collation::js_whitespace);
        let result = match item {
            VaultListItem::Host(id) => {
                if value.is_empty() {
                    Err(crate::chrome::i18n::Messages::current(cx)
                        .text("vault.hosts.errors.nameRequired")
                        .to_owned())
                } else if let Some(store) = self.vault_runtime.as_mut() {
                    store
                        .rename_host(&id, value)
                        .map_err(|e| e.to_string())
                        .map(|()| {
                            self.refresh_named_rows();
                            self.refresh_renamed_host_labels(&id, cx);
                        })
                } else {
                    Err("Vault unavailable".into())
                }
            }
            VaultListItem::Group(path) => {
                if value.is_empty() && self.vault_pending_named_group.as_ref() == Some(&path)
                {
                    self.cancel_vault_name(cx);
                    return;
                }
                let groups = self
                    .groups
                    .iter()
                    .map(|g| g.path.clone())
                    .collect::<Vec<_>>();
                match crate::chrome::vault::validate_rename_group_input(&path, value, &groups) {
                    Err(key) => Err(crate::chrome::i18n::Messages::current(cx)
                        .text(key)
                        .to_owned()),
                    Ok(next) if next == path => Ok(()),
                    // finish_group_form updates the selected path only after persistence succeeds.
                    Ok(next) => self.commit_group_form(&path, &next, None, cx),
                }
            }
        };
        match result {
            Ok(()) => {
                self.vault_pending_named_group = None;
                self.cancel_vault_name(cx);
            }
            Err(message) => {
                toast_error(message, None);
            }
        }
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::super::ui_test_support::{click, menu, window};
    use super::*;
    use gpui_kit::test::TestWindowExt;
    use netcatty_domain::models::Host;
    use std::time::Duration;
    fn advance_drawer(ui: &mut VisualTestContext, millis: u64) {
        ui.cx.background_executor.advance_clock(Duration::from_millis(millis));
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    }

    pub(super) fn open_default_sidebar(ui: &mut VisualTestContext) {
        assert!(ui.debug_bounds("terminal-host-tree-sidebar").is_none());
        click(ui, "top-tabs-host-tree-toggle");
        ui.cx.background_executor.advance_clock(Duration::from_millis(250));
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("terminal-host-tree-sidebar").is_some());
    }
    #[::core::prelude::v1::test]
    fn sidebar_root_menu_only_opens_on_blank_space_and_creates_an_ungrouped_host() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, shell, mut ui) = window(dir.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let vault = s.vault_runtime.as_mut().unwrap();
                let mut payload = vault.payload().clone();
                payload.custom_groups = vec!["Lab".into()];
                payload.hosts = vec![Host {
                    id: "sample".into(),
                    label: "Sample".into(),
                    hostname: "example.invalid".into(),
                    group: Some("Lab".into()),
                    ..Default::default()
                }];
                vault.replace_payload(payload).unwrap();
                s.refresh_named_rows();
                s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
            })
        });
        let session = ui.update(|w, cx| {
            w.render_frame(cx);
            shell.read(cx).active_tab_id.clone()
        });
        open_default_sidebar(&mut ui);
        menu(&mut ui, "sidebar-drop-root");
        assert!(ui.debug_bounds("sidebar-root-new-host").is_some());
        ui.simulate_keystrokes("escape");
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("sidebar-root-new-host").is_none());

        click(&mut ui, "sidebar-group-Lab");
        menu(&mut ui, "sidebar-group-Lab");
        assert!(ui.debug_bounds("sidebar-group-new-host").is_some());
        assert!(ui.debug_bounds("sidebar-root-new-host").is_none());
        ui.simulate_keystrokes("escape");
        menu(&mut ui, "sidebar-host-sample");
        assert!(ui.debug_bounds("host-ctx-connect").is_some());
        assert!(ui.debug_bounds("sidebar-root-new-host").is_none());
        ui.simulate_keystrokes("escape");

        click(&mut ui, "host-tree-search");
        advance_drawer(&mut ui, 210);
        ui.simulate_input("no matching rows");
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("sidebar-group-Lab").is_none());
        menu(&mut ui, "terminal-host-tree-content");
        assert!(ui.debug_bounds("sidebar-group-new-host").is_none());
        assert!(ui.debug_bounds("host-ctx-connect").is_none());
        click(&mut ui, "sidebar-root-new-host");
        assert!(ui.debug_bounds("sidebar-root-new-host").is_none());
        assert!(ui.debug_bounds("work-host-editor").is_some());
        ui.update(|_, cx| {
            let s = shell.read(cx);
            assert!(s.aside_group.is_empty());
            assert_eq!(s.active_tab_id, session);
        });
        ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab(&session, cx)));
        ui.run_until_parked();
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn sidebar_mouse_drag_hover_customization_and_reopen() {
        use super::super::ui_test_support::drag;
        let dir = tempfile::tempdir().unwrap();
        let (mut app, shell, mut ui) = window(dir.path());
        ui.update(|w, _| w.activate_window());
        ui.run_until_parked();
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let v = s.vault_runtime.as_mut().unwrap();
                let mut p = v.payload().clone();
                p.custom_groups = vec!["West".into(), "East".into()];
                p.hosts = ["a", "b", "c"]
                    .map(|id| Host {
                        id: id.into(),
                        label: id.into(),
                        hostname: "test.invalid".into(),
                        username: "fixture".into(),
                        port: Some(3022),
                        group: Some("West".into()),
                        notes: Some("# Test heading\n\n**documented**".into()),
                        tags: vec!["lab".into()],
                        ..Default::default()
                    })
                    .to_vec();
                v.replace_payload(p).unwrap();
                s.refresh_named_rows();
                s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
            })
        });
        let sid = ui.update(|_, cx| shell.read(cx).active_tab_id.clone());
        ui.update(|w, cx| w.render_frame(cx));
        open_default_sidebar(&mut ui);
        click(&mut ui, "sidebar-group-West");
        let advance = |ui: &mut VisualTestContext, n: u64| {
            ui.cx
                .background_executor
                .advance_clock(Duration::from_millis(n));
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
        };
        let hover = |ui: &mut VisualTestContext, p: Point<Pixels>| {
            ui.simulate_event(MouseMoveEvent {
                position: p,
                ..Default::default()
            });
            ui.run_until_parked();
        };
        let pos = ui.debug_bounds("sidebar-host-a").unwrap().center();
        hover(&mut ui, pos);
        advance(&mut ui, 640);
        assert!(ui.debug_bounds("sidebar-host-details").is_none());
        advance(&mut ui, 20);
        let card = ui
            .debug_bounds("sidebar-host-details")
            .expect("details after the hover delay");
        for field in [
            "sidebar-details-host",
            "sidebar-details-user",
            "sidebar-details-port",
            "sidebar-details-protocol",
            "sidebar-details-group",
            "sidebar-details-tags",
            "sidebar-detail-notes",
        ] {
            assert!(ui.debug_bounds(field).is_some(), "{field}");
        }
        hover(&mut ui, card.center());
        advance(&mut ui, 100);
        assert!(ui.debug_bounds("sidebar-host-details").is_some());
        hover(&mut ui, point(px(900.), px(800.)));
        advance(&mut ui, 100);
        assert!(ui.debug_bounds("sidebar-host-details").is_none());
        drag(&mut ui, "sidebar-host-c", "sidebar-host-a", Some(false));
        assert!(
            ui.debug_bounds("sidebar-host-c").unwrap().top()
                < ui.debug_bounds("sidebar-host-a").unwrap().top()
        );
        drag(&mut ui, "sidebar-host-b", "sidebar-group-East", None);
        click(&mut ui, "sidebar-group-East");
        let group = |ui: &mut VisualTestContext, id: &str| {
            ui.update(|_, cx| {
                shell
                    .read(cx)
                    .vault_runtime
                    .as_ref()
                    .unwrap()
                    .reopen()
                    .unwrap()
                    .find_domain_host(id)
                    .unwrap()
                    .group
                    .clone()
            })
        };
        assert_eq!(group(&mut ui, "b").as_deref(), Some("East"));
        drag(&mut ui, "sidebar-group-East", "sidebar-group-West", None);
        assert_eq!(group(&mut ui, "b").as_deref(), Some("West/East"));
        drag(&mut ui, "sidebar-host-c", "sidebar-drop-root", None);
        assert!(group(&mut ui, "c").is_none());
        click(&mut ui, "host-tree-tags");
        advance_drawer(&mut ui, 210);
        click(&mut ui, "sidebar-tag-lab");
        drag(&mut ui, "sidebar-host-a", "sidebar-group-West/East", None);
        assert_eq!(group(&mut ui, "a").as_deref(), Some("West"));
        click(&mut ui, "sidebar-tags-clear");
        click(&mut ui, "host-tree-tags");
        advance_drawer(&mut ui, 210);
        // Like Electron, these actions stay under More until explicitly promoted.
        assert!(ui.debug_bounds("sidebar-expand-all").is_none());
        click(&mut ui, "host-tree-more");
        for action in ["sidebar-new-group", "sidebar-expand-all", "sidebar-collapse-all"] {
            assert!(ui.debug_bounds(action).is_some(), "{action}");
        }
        click(&mut ui, "host-tree-more");
        menu(&mut ui, "sidebar-toolbar-actions");
        click(&mut ui, "toolbar-custom-expandAll");
        click(&mut ui, "toolbar-expandAll-show");
        assert!(ui.debug_bounds("sidebar-expand-all").is_some());
        menu(&mut ui, "sidebar-toolbar-actions");
        click(&mut ui, "toolbar-custom-search");
        click(&mut ui, "toolbar-search-collapse");
        assert!(ui.debug_bounds("host-tree-search").is_none());
        click(&mut ui, "host-tree-more");
        assert!(ui.debug_bounds("host-tree-search").is_some());
        click(&mut ui, "host-tree-more");
        assert!(ui.debug_bounds("host-tree-search").is_none(), "host-tree-more should close on second click");
        click(&mut ui, "host-tree-more");
        assert!(ui.debug_bounds("host-tree-search").is_some());
        click(&mut ui, "host-tree-search");
        menu(&mut ui, "sidebar-toolbar-actions");
        click(&mut ui, "toolbar-custom-tags");
        click(&mut ui, "toolbar-tags-hide");
        assert!(ui.debug_bounds("host-tree-tags").is_none());
        menu(&mut ui, "sidebar-toolbar-actions");
        click(&mut ui, "toolbar-custom-newHost");
        click(&mut ui, "toolbar-newHost-later");
        let saved = SettingsRuntime::open_in_dir(dir.path().to_owned())
            .unwrap()
            .local_ui::<serde_json::Value>(host_tree::toolbar::KEY)
            .unwrap();
        assert_eq!(saved["placement"]["expandAll"], "show");
        assert_eq!(saved["placement"]["search"], "collapse");
        assert_eq!(saved["placement"]["tags"], "hide");
        assert_eq!(saved["order"][0], "search");
        ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab(&sid, cx)));
        ui.run_until_parked();
        app.quit();
        let (mut reopened, shell, mut ui) = window(dir.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.on_new_local_shell_action(&NewLocalShellAction, w, cx)
            })
        });
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("host-tree-search").is_none());
        assert!(ui.debug_bounds("host-tree-tags").is_none());
        assert!(ui.debug_bounds("sidebar-expand-all").is_some());
        menu(&mut ui, "sidebar-toolbar-actions");
        click(&mut ui, "toolbar-custom-reset");
        assert!(ui.debug_bounds("sidebar-expand-all").is_none());
        assert!(ui.debug_bounds("host-tree-search").is_some());
        assert!(ui.debug_bounds("host-tree-tags").is_some());
        ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab(&s.active_tab_id.clone(), cx)));
        ui.run_until_parked();
        reopened.quit();
    }

    #[::core::prelude::v1::test]
    fn terminal_tree_nests_filters_and_edits_without_leaving_session() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, shell, mut ui) = window(dir.path());
        ui.update(|w, _| w.activate_window());
        ui.run_until_parked();
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let vault = s.vault_runtime.as_mut().unwrap();
                let mut payload = vault.payload().clone();
                payload.custom_groups = vec!["Parent/West".into(), "Empty".into()];
                payload.hosts = vec![Host {
                    id: "server".into(),
                    hostname: "127.0.0.1".into(),
                    rdp_config: Some(netcatty_domain::models::RdpConfig {
                        enabled: Some(true),
                        port: Some(1),
                        ..Default::default()
                    }),
                    label: "中文服务器".into(),
                    notes: Some("cold reserve".into()),
                    group: Some("Parent/West".into()),
                    tags: vec!["eu".into()],
                    ..Default::default()
                }];
                vault.replace_payload(payload).unwrap();
                s.refresh_named_rows();
                s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
            })
        });
        let session = ui.update(|_, cx| shell.read(cx).active_tab_id.clone());
        ui.update(|w, cx| w.render_frame(cx));
        open_default_sidebar(&mut ui);
        let gutter = ui
            .debug_bounds("terminal-host-tree-resize-gutter")
            .unwrap()
            .center();
        let release = gutter + point(px(64.), px(0.));
        ui.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: gutter,
            click_count: 1,
            ..Default::default()
        });
        ui.simulate_event(MouseMoveEvent {
            pressed_button: Some(MouseButton::Left),
            position: release,
            ..Default::default()
        });
        ui.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position: release,
            click_count: 1,
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
        assert_eq!(
            SettingsRuntime::open_in_dir(dir.path().to_owned())
                .unwrap()
                .local_ui::<f32>(host_tree::HOST_TREE_WIDTH_KEY),
            Some(284.)
        );
        assert!(ui.debug_bounds("sidebar-group-Parent/West").is_none());
        click(&mut ui, "sidebar-group-Parent");
        click(&mut ui, "sidebar-group-Parent/West");
        click(&mut ui, "sidebar-host-server");
        assert_eq!(
            ui.update(|_, cx| shell.read(cx).active_tab_id.clone()),
            session
        );
        click(&mut ui, "host-server-companion-rdp");
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                let tab = s.active_tab_id.clone();
                assert_eq!(
                    s.tabs.iter().find(|t| t.id == tab).unwrap().kind,
                    WorkTabKind::Rdp
                );
                s.close_tab(&tab, cx);
                s.set_active_tab_id(session.clone());
                cx.notify();
            })
        });
        menu(&mut ui, "sidebar-host-server");
        assert!(ui.debug_bounds("host-ctx-browser").is_none());
        assert!(ui.debug_bounds("host-ctx-pin").is_none());
        click(&mut ui, "host-ctx-rename");
        ui.simulate_input("西部机器");
        ui.simulate_keystrokes("enter");
        assert_eq!(
            ui.update(|_, cx| shell
                .read(cx)
                .vault_runtime
                .as_ref()
                .unwrap()
                .reopen()
                .unwrap()
                .find_domain_host("server")
                .unwrap()
                .label
                .clone()),
            "西部机器"
        );
        menu(&mut ui, "sidebar-group-Parent/West");
        click(&mut ui, "sidebar-group-rename");
        ui.simulate_input("East");
        ui.simulate_keystrokes("enter");
        assert!(ui.debug_bounds("sidebar-group-Parent/East").is_some());
        menu(&mut ui, "sidebar-group-Parent");
        click(&mut ui, "sidebar-group-new");
        ui.simulate_input("Temp");
        ui.simulate_keystrokes("enter");
        menu(&mut ui, "sidebar-group-Parent/Temp");
        click(&mut ui, "sidebar-group-delete");
        click(&mut ui, "vault-delete-group-confirm");
        assert!(ui.debug_bounds("sidebar-group-Parent/Temp").is_none());
        click(&mut ui, "sidebar-group-Parent");
        assert!(ui.debug_bounds("sidebar-host-server").is_none());
        click(&mut ui, "host-tree-search");
        advance_drawer(&mut ui, 80);
        let height = ui.debug_bounds("host-tree-search-drawer").unwrap().size.height;
        assert!(height > px(0.) && height < px(36.), "drawer height {height:?}");
        advance_drawer(&mut ui, 130);
        assert_eq!(ui.debug_bounds("host-tree-search-drawer").unwrap().size.height, px(36.));
        ui.simulate_input("cold reserve");
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("sidebar-host-server").is_some());
        assert!(ui.debug_bounds("sidebar-group-Empty").is_none());
        click(&mut ui, "host-tree-clear-search");
        assert!(ui.debug_bounds("sidebar-host-server").is_none());
        ui.simulate_input("cold reserve");
        ui.update(|w,cx| w.render_frame(cx));
        assert!(ui.debug_bounds("sidebar-host-server").is_some());
        click(&mut ui, "host-tree-search");
        assert!(ui.debug_bounds("sidebar-host-server").is_some());
        click(&mut ui, "host-tree-search");
        ui.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-a backspace"
        } else {
            "ctrl-a backspace"
        });
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("sidebar-host-server").is_none());
        assert_eq!(
            ui.update(|_, cx| shell.read(cx).active_tab_id.clone()),
            session
        );
        click(&mut ui, "host-tree-more");
        click(&mut ui, "sidebar-expand-all");
        assert!(ui.debug_bounds("sidebar-host-server").is_some());
        click(&mut ui, "host-tree-more");
        click(&mut ui, "sidebar-collapse-all");
        assert!(ui.debug_bounds("sidebar-host-server").is_none());
        click(&mut ui, "host-tree-tags");
        advance_drawer(&mut ui, 210);
        assert!(ui.debug_bounds("host-tree-search-drawer").is_none());
        click(&mut ui, "sidebar-tag-eu");
        let before = ui.update(|_, cx| shell.read(cx).vault_tree_expanded_paths.clone());
        click(&mut ui, "host-tree-more");
        click(&mut ui, "sidebar-expand-all");
        assert_eq!(before, ui.update(|_, cx| shell.read(cx).vault_tree_expanded_paths.clone()));
        if ui.debug_bounds("sidebar-expand-all").is_some() {
            click(&mut ui, "host-tree-more");
        }
        assert!(ui.debug_bounds("sidebar-host-server").is_some());
        click(&mut ui, "sidebar-tags-clear");
        assert!(ui.debug_bounds("sidebar-host-server").is_none());
        click(&mut ui, "host-tree-more");
        click(&mut ui, "sidebar-expand-all");
        menu(&mut ui, "sidebar-host-server");
        click(&mut ui, "host-ctx-dup");
        ui.update(|_, cx| {
            let s = shell.read(cx);
            assert_eq!(s.active_tab_id, VAULT_TAB_ID);
            assert_ne!(s.host_copy_draft.as_ref().unwrap().id, "server");
            assert!(!s.work_editor_active);
        });
        ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab(&session, cx)));
        ui.run_until_parked();
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn inline_host_and_group_names_commit_cancel_and_keep_descendants() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, shell, mut ui) = super::super::ui_test_support::offline_window(dir.path());
        ui.update(|window, _| window.activate_window());
        ui.run_until_parked();
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let v = s.vault_runtime.as_mut().unwrap();
                let mut p = v.payload().clone();
                p.custom_groups = vec!["Lab".into(), "Lab/West".into()];
                p.hosts = vec![Host {
                    id: "h".into(),
                    hostname: "server.invalid".into(),
                    label: "Server".into(),
                    group: Some("Lab/West".into()),
                    ..Default::default()
                }];
                v.replace_payload(p).unwrap();
                s.groups = v.to_ui_host_groups();
                s.ungrouped_hosts.clear();
                s.select_tab(VAULT_TAB_ID.into(), w, cx);
                s.handle_vault_action(VaultAction::SetViewMode(VaultViewMode::Tree), w, cx);
                s.handle_vault_action(VaultAction::ExpandAllTreeGroups, w, cx);
            })
        });
        let saved = |ui: &mut VisualTestContext| {
            ui.update(|_, cx| {
                shell
                    .read(cx)
                    .vault_runtime
                    .as_ref()
                    .unwrap()
                    .reopen()
                    .unwrap()
                    .find_domain_host("h")
                    .unwrap()
                    .clone()
            })
        };
        menu(&mut ui, "vault-tree-host-h");
        click(&mut ui, "host-ctx-rename");
        assert!(ui.debug_bounds("vault-inline-name").is_some());
        ui.simulate_input("Discard me");
        ui.simulate_keystrokes("escape");
        assert_eq!(saved(&mut ui).label, "Server");
        menu(&mut ui, "vault-tree-host-h");
        click(&mut ui, "host-ctx-rename");
        ui.simulate_input("\u{feff}  ");
        ui.simulate_keystrokes("enter");
        assert!(ui.debug_bounds("vault-inline-name").is_some());
        assert_eq!(saved(&mut ui).label, "Server");
        ui.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" });
        ui.simulate_input("\u{feff}  New label \u{feff}");
        ui.simulate_keystrokes("enter");
        assert_eq!(saved(&mut ui).label, "New label");
        assert!(ui.update(|_, cx| shell.read(cx).active_tab_id == VAULT_TAB_ID));
        menu(&mut ui, "vault-tree-host-h");
        click(&mut ui, "host-ctx-rename");
        ui.simulate_input("Saved on blur");
        ui.update(|w, cx| {
            let search = shell.read(cx).vault_search_input.clone();
            search.update(cx, |input, cx| input.focus(w, cx));
        });
        ui.update(|w, cx| w.render_frame(cx));
        ui.run_until_parked();
        assert_eq!(saved(&mut ui).label, "Saved on blur");
        menu(&mut ui, "vault-tree-group-Lab");
        click(&mut ui, "group-menu-rename");
        ui.simulate_input("Data");
        ui.simulate_keystrokes("enter");
        assert_eq!(saved(&mut ui).group.as_deref(), Some("Data/West"));
        assert!(ui.update(|_, cx| shell.read(cx).vault_selected_group_path.is_none()));
        let groups = |ui: &mut VisualTestContext| {
            ui.update(|_, cx| {
                shell
                    .read(cx)
                    .vault_runtime
                    .as_ref()
                    .unwrap()
                    .reopen()
                    .unwrap()
                    .payload()
                    .custom_groups
                    .clone()
            })
        };
        let before = groups(&mut ui);
        menu(&mut ui, "vault-tree-group-Data");
        click(&mut ui, "group-menu-new");
        assert!(ui.debug_bounds("vault-inline-name").is_some());
        assert_eq!(groups(&mut ui).len(), before.len() + 1);
        menu(&mut ui, "vault-inline-name");
        assert!(ui.debug_bounds("group-menu-rename").is_none());
        ui.simulate_keystrokes("escape");
        assert_eq!(groups(&mut ui), before);
        menu(&mut ui, "vault-tree-group-Data");
        click(&mut ui, "group-menu-new");
        ui.simulate_input("East");
        ui.simulate_keystrokes("enter");
        assert!(groups(&mut ui).contains(&"Data/East".to_owned()));
        app.quit();
    }
}

#[cfg(all(test, feature = "ui-tests"))]
#[path = "work_surface_host_tests.rs"]
mod work_surface_host_tests;

#[cfg(all(test, feature = "ui-tests"))]
#[path = "vault_inline_tests.rs"]
mod inline_tests;
