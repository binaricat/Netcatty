use super::*;
use crate::chrome::workspace_add_picker::{WorkspaceAddEvent, WorkspaceAddPicker, WorkspaceTarget};

#[derive(Clone, Eq, PartialEq)]
enum WorkspacePickerMode {
    Create,
    Append(String),
}

pub(super) struct WorkspaceAddDialog {
    mode: WorkspacePickerMode,
    pub(super) picker: Entity<WorkspaceAddPicker>,
    previous_focus: Option<FocusHandle>,
    _events: Subscription,
}

impl WorkspaceAddDialog {
    pub(super) fn targets(&self, id: &str) -> bool {
        matches!(&self.mode, WorkspacePickerMode::Append(target) if target == id)
    }
}

impl NetcattyShell {
    pub(super) fn open_new_workspace_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.app_locked {
            return false;
        }
        self.set_quick_switcher_open(false, window, cx);
        self.show_workspace_picker(WorkspacePickerMode::Create, window, cx)
    }

    pub(super) fn open_workspace_add_picker(
        &mut self,
        workspace_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.app_locked || !self.can_append_session_target(workspace_id, cx) {
            return false;
        }
        self.show_workspace_picker(
            WorkspacePickerMode::Append(workspace_id.to_owned()),
            window,
            cx,
        )
    }

    fn show_workspace_picker(
        &mut self,
        mode: WorkspacePickerMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(dialog) = &self.workspace_add_dialog {
            return dialog.mode == mode;
        }
        let title = match &mode {
            WorkspacePickerMode::Create => Some(
                crate::chrome::i18n::Messages::current(cx)
                    .text("qs.newWorkspace")
                    .to_owned(),
            ),
            WorkspacePickerMode::Append(id) => self
                .presented_terminal_tabs(cx)
                .into_iter()
                .find(|t| t.id == *id)
                .map(|t| t.title),
        };
        let hosts = self
            .vault_runtime
            .as_ref()
            .map(|v| v.payload().hosts.as_slice())
            .unwrap_or_default();
        let previous_focus = window.focused(cx);
        let is_create = mode == WorkspacePickerMode::Create;
        let shells = crate::runtime::local_shell::switcher_shells(self.settings_runtime.as_ref());
        let picker = cx.new(|cx| WorkspaceAddPicker::new(hosts, shells, title, is_create, window, cx));
        let events = cx.subscribe_in(&picker, window, |s, entity, event, window, cx| {
            let Some(dialog) = &s.workspace_add_dialog else {
                return;
            };
            if &dialog.picker != entity || s.app_locked {
                return;
            }
            let mode = dialog.mode.clone();
            match event {
                WorkspaceAddEvent::Close => s.close_workspace_add_picker(window, cx),
                WorkspaceAddEvent::Add(targets) => {
                    let custom_name = entity.read(cx).workspace_name(cx);
                    let shells = entity.read(cx).selected_shells(targets);
                    let local = targets.contains(&WorkspaceTarget::Local);
                    let hosts: Vec<_> = targets
                        .iter()
                        .filter_map(|target| match target {
                            WorkspaceTarget::Local | WorkspaceTarget::Shell(_) => None,
                            WorkspaceTarget::Host(id) => Some(id.clone()),
                        })
                        .collect();
                    let destination = match mode {
                        WorkspacePickerMode::Create => {
                            s.create_workspace_selection(local, &shells, &hosts, cx)
                        }
                        WorkspacePickerMode::Append(id) => {
                            if !s.can_append_session_target(&id, cx) {
                                s.close_workspace_add_picker(window, cx);
                                return;
                            }
                            s.append_workspace_selection(&id, local, &shells, &hosts, false, cx)
                                .map(|created| (!created.is_empty()).then_some(id))
                        }
                    };
                    match destination {
                        Ok(Some(id)) => {
                            if let Some(name) = custom_name {
                                if let Some(ws) = s.workspace_controller.get_workspace(&id) {
                                    ws.update(cx, |ws, cx| {
                                        ws.generated_title = false;
                                        ws.custom_name = Some(name.clone());
                                        cx.notify();
                                    });
                                }
                                if let Some(tab) = s.tabs.iter_mut().find(|t| t.id == id) {
                                    tab.title = name;
                                }
                                s.persist_session_tabs(cx);
                            }
                            s.workspace_add_dialog = None;
                            s.select_tab(id, window, cx);
                        }
                        Ok(None) => s.close_workspace_add_picker(window, cx),
                        Err(message) => {
                            toast_error(message, None);
                        }
                    }
                }
            }
        });
        self.workspace_add_dialog = Some(WorkspaceAddDialog {
            mode,
            picker,
            previous_focus,
            _events: events,
        });
        cx.notify();
        true
    }

    pub(super) fn close_workspace_add_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(dialog) = self.workspace_add_dialog.take() {
            if let Some(handle) = dialog.previous_focus {
                handle.focus(window, cx);
            }
            cx.notify();
        }
    }
}

#[cfg(all(test, feature = "ui-tests", unix))]
mod tests {
    use super::*;
    use crate::shell::ui_test_support::{click, window};
    use gpui_kit::test::TestWindowExt;

    #[::core::prelude::v1::test]
    fn workspace_picker_updates_filtered_hosts_after_cloud_merge() {
        use crate::runtime::vault_runtime::VaultRuntime;
        let dir = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        let host = |id: &str, label: &str| serde_json::from_value(serde_json::json!({
            "id": id, "label": label, "hostname": "example.invalid", "protocol": "ssh"
        })).unwrap();
        vault.upsert_host(host("gone", "Lab A")).unwrap();
        vault.upsert_host(host("kept", "Lab B")).unwrap();
        vault.upsert_host(host("other", "Prod")).unwrap();
        let (_app, shell, mut ui) = window(dir.path());
        ui.update(|w, cx| shell.update(cx, |s, cx| {
            assert!(s.open_new_workspace_picker(w, cx));
        }));
        ui.run_until_parked();
        ui.simulate_input("Lab");
        ui.run_until_parked();
        click(&mut ui, "workspace-add-host-gone");
        click(&mut ui, "workspace-add-host-kept");
        vault.delete_host("gone").unwrap();
        vault.upsert_host(host("new", "Lab C")).unwrap();
        ui.update(|_, cx| {
            cx.set_global(crate::chrome::settings::sync_overview::VaultSyncApplied(dir.path().into()));
        });
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("workspace-add-host-gone").is_none());
        assert!(ui.debug_bounds("workspace-add-host-other").is_none());
        assert!(ui.debug_bounds("workspace-add-host-new").is_some());
        assert!(ui.debug_bounds("workspace-add-host-kept").is_some());
    }

    #[::core::prelude::v1::test]
    fn workspace_picker_keeps_one_header_and_commits_an_inline_title() {
        let dir = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(dir.path());
        app.background_executor.allow_parking();
        ui.update(|w, cx| shell.update(cx, |s, cx| {
            assert!(s.open_new_workspace_picker(w, cx));
        }));
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        let panel = ui.debug_bounds("workspace-add-picker").unwrap();
        let list = ui.debug_bounds("workspace-add-list").unwrap();
        assert_eq!(list.top() - panel.top(), px(58.));
        assert!(ui.debug_bounds("workspace-name").is_none());
        click(&mut ui, "workspace-title");
        assert!(ui.debug_bounds("workspace-name").is_some());
        ui.simulate_input("  Operations  ");
        ui.update(|w, cx| w.press("enter", cx));
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("workspace-name").is_none());
        assert_eq!(ui.debug_bounds("workspace-add-list").unwrap(), list);
        ui.simulate_keystrokes("enter ctrl-enter");
        ui.run_until_parked();
        ui.read(|cx| {
            let s = shell.read(cx);
            assert!(s.workspace_add_dialog.is_none());
            let ws = s.workspace_controller.get_workspace(&s.active_tab_id).unwrap();
            assert_eq!(ws.read(cx).custom_name.as_deref(), Some("Operations"));
        });
    }

    #[::core::prelude::v1::test]
    fn closing_an_inactive_picker_target_discards_its_pending_selection() {
        let dir = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(dir.path());
        let (target, active, picker) = ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.start_local_tab(None, cx);
                let target = s.active_tab_id.clone();
                s.workspace_tab_ids.insert(target.clone());
                s.start_local_tab(None, cx);
                let active = s.active_tab_id.clone();
                assert!(s.open_workspace_add_picker(&target, w, cx));
                assert_eq!(s.active_tab_id, active);
                (
                    target,
                    active,
                    s.workspace_add_dialog.as_ref().unwrap().picker.clone(),
                )
            })
        });
        ui.update(|w, cx| w.render_frame(cx));
        click(&mut ui, "workspace-add-local");
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.close_tab(&target, cx);
                assert!(s.workspace_add_dialog.is_none());
                assert!(!s.workspace_tab_ids.contains(&target));
            });
            // An event already queued by a closing picker must not add to a different tab.
            picker.update(cx, |_, cx| {
                cx.emit(WorkspaceAddEvent::Add(vec![WorkspaceTarget::Local]))
            });
        });
        ui.run_until_parked();
        ui.update(|w, cx| {
            w.render_frame(cx);
            let s = shell.read(cx);
            assert_eq!(s.active_tab_id, active);
            assert_eq!(s.tabs.len(), 1);
            assert_eq!(s.workspace_controller.pane_count(&active, cx), 1);
            assert!(s.workspace_controller.get_workspace(&target).is_none());
        });
        assert!(ui.debug_bounds("workspace-add-picker").is_none());
        app.quit();
    }
}
