mod busy;
mod sidebar_close;
use super::*;
use std::collections::{HashSet, VecDeque};

pub(super) enum CloseBatch {
    Bulk(BulkClose),
    Sidebar(sidebar_close::SidebarClose),
}

pub(super) struct BulkClose {
    order: Vec<String>,
    active: String,
    editors: VecDeque<String>,
    regular: Vec<String>,
    waiting_for: Option<String>,
}

pub(super) fn nearest_survivor<'a>(
    order: &'a [String],
    closed: &str,
    live: impl Fn(&str) -> bool,
) -> Option<&'a str> {
    let i = order.iter().position(|id| id == closed)?;
    (1..order.len()).find_map(|d| {
        i.checked_sub(d)
            .and_then(|j| order.get(j))
            .filter(|id| live(id))
            .or_else(|| order.get(i + d).filter(|id| live(id)))
            .map(String::as_str)
    })
}

impl NetcattyShell {
    pub(super) fn ordered_work_tab_ids(&self) -> Vec<String> {
        self.all_work_tab_ids().into_iter().filter(|id| !self.terminal_popups.is_moved_tab(id)).collect()
    }

    pub(super) fn all_work_tab_ids(&self) -> Vec<String> {
        let work = self
            .tabs
            .iter()
            .filter(|tab| !self.catty_opened_sessions.is_silent(&tab.id))
            .map(|tab| tab.id.clone())
            .chain(self.plugin_tab_ids.iter().cloned())
            .chain(
                self.editor_state
                    .tabs
                    .iter()
                    .map(|tab| format!("{EDITOR_TAB_ID_PREFIX}{}", tab.id)),
            )
            .collect::<Vec<_>>();
        let mut remaining: HashSet<_> = work.iter().map(String::as_str).collect();
        self.tab_order
            .iter()
            .chain(work.iter())
            .filter(|id| remaining.remove(id.as_str()))
            .cloned()
            .collect()
    }

    /// Single closes follow the visible terminal strip. Mixed batch closes
    /// instead use the full strip (including editor tabs) once the batch ends.
    pub(super) fn next_terminal_after_close(&self, closing: &str) -> String {
        let terminals: HashSet<_> = self.tabs.iter()
            .filter(|tab| tab.kind != WorkTabKind::Log)
            .map(|tab| tab.id.as_str())
            .collect();
        let order: Vec<_> = self.ordered_work_tab_ids().into_iter()
            .filter(|id| terminals.contains(id.as_str()))
            .collect();
        let previous = self.previous_active_tab.as_deref();
        previous
            .filter(|id| *id != closing && order.iter().any(|tab| tab == *id))
            .or_else(|| nearest_survivor(&order, closing, |_| true))
            .or_else(|| order.last().map(String::as_str).filter(|id| *id != closing))
            .or_else(|| previous.filter(|id| matches!(*id, VAULT_TAB_ID | SFTP_TAB_ID)))
            .unwrap_or(VAULT_TAB_ID)
            .to_owned()
    }

    pub(super) fn insert_copied_tab(&mut self, source: &str, copy: WorkTabItem) {
        let mut order = self.all_work_tab_ids();
        let pos = order.iter().position(|id| id == source).map_or(order.len(), |i| i + 1);
        order.insert(pos, copy.id.clone());
        self.tab_order = order;
        let pos = self.tabs.iter().position(|tab| tab.id == source).map_or(self.tabs.len(), |i| i + 1);
        self.tabs.insert(pos, copy);
    }

    pub(super) fn activate_surviving_neighbor(&mut self, order: &[String], removed: &str) {
        let live: HashSet<_> = self.ordered_work_tab_ids().into_iter().collect();
        let next = nearest_survivor(order, removed, |id| live.contains(id))
            .unwrap_or(VAULT_TAB_ID)
            .to_owned();
        if let Some(id) = next.strip_prefix(EDITOR_TAB_ID_PREFIX) {
            self.editor_state
                .apply(EditorAction::SelectTab(id.to_owned()));
        }
        self.set_active_tab_id(next);
    }

    pub(super) fn recover_closed_editor_focus(&mut self) {
        if let Some(id) = self.active_tab_id.strip_prefix(EDITOR_TAB_ID_PREFIX) {
            if !self.editor_state.tabs.iter().any(|tab| tab.id == id) {
                let order = self.last_visible_tab_order.clone();
                let active = self.active_tab_id.clone();
                self.activate_surviving_neighbor(&order, &active);
            }
        }
    }

    pub(super) fn begin_tab_close_batch(
        &mut self,
        anchor_id: &str,
        include: impl Fn(usize, usize) -> bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tab_context_menu = None;
        if self.tab_close_batch.is_some() || self.editor_state.has_unsaved_prompt() {
            return;
        }
        let order = self.ordered_work_tab_ids();
        // Another window can close or move tabs between rendering the menu
        // and dispatch. Never close neighbors of a stale numeric position.
        let Some(anchor) = order.iter().position(|id| id == anchor_id) else {
            return;
        };
        let mut editors = VecDeque::new();
        let mut regular = Vec::new();
        for (i, id) in order.iter().enumerate() {
            if include(i, anchor) {
                if let Some(editor) = id.strip_prefix(EDITOR_TAB_ID_PREFIX) {
                    editors.push_back(editor.to_owned());
                } else {
                    regular.push(id.clone());
                }
            }
        }
        let batch = BulkClose {
            order,
            active: self.active_tab_id.clone(),
            editors,
            regular,
            waiting_for: None,
        };
        let to_check = batch.regular.clone();
        self.confirm_busy_tabs(&to_check, window, cx, move |shell, cx| {
            shell.tab_close_batch = Some(CloseBatch::Bulk(batch));
            shell.advance_tab_close_batch(cx);
        });
    }

    pub(super) fn advance_tab_close_batch(&mut self, cx: &mut Context<Self>) {
        let mut batch = match self.tab_close_batch.take() {
            Some(CloseBatch::Bulk(batch)) => batch,
            Some(CloseBatch::Sidebar(target)) => return self.advance_sidebar_close(target, cx),
            None => return,
        };
        if self.editor_state.has_unsaved_prompt()
            || batch.waiting_for.as_ref().is_some_and(|id| {
                self.editor_state
                    .tabs
                    .iter()
                    .any(|t| &t.id == id && t.is_saving())
            })
        {
            self.tab_close_batch = Some(CloseBatch::Bulk(batch));
            return;
        }
        while let Some(editor) = batch.editors.pop_front() {
            self.last_visible_tab_order = self.ordered_work_tab_ids();
            self.editor_state.request_close_tab(&editor);
            self.recover_closed_editor_focus();
            if self.editor_state.has_unsaved_prompt() {
                if self.editor_state.tabs.iter().any(|t| {
                    t.id == editor
                        && t.placement == crate::chrome::editor::EditorTabPlacement::Window
                }) {
                    self.editor_state.active_detached_tab_id = Some(editor.clone());
                    self.show_editor_window(cx);
                }
                batch.waiting_for = Some(editor);
                self.tab_close_batch = Some(CloseBatch::Bulk(batch));
                cx.notify();
                return;
            }
        }
        let protected = self
            .editor_state
            .tabs
            .iter()
            .map(|t| t.sftp_tab_id.clone())
            .chain(self.editor_state.modal.iter().map(|m| m.sftp_tab_id.clone()))
            .collect::<HashSet<_>>();
        for id in &batch.regular {
            let keep = protected.contains(id)
                || self
                    .workspace_controller
                    .get_workspace(id)
                    .is_some_and(|ws| {
                        ws.read(cx)
                            .root
                            .collect_session_ids()
                            .iter()
                            .any(|sid| protected.contains(sid))
                    });
            if !keep {
                self.close_tab(id, cx);
            }
        }
        if !self.ordered_work_tab_ids().contains(&batch.active)
            && batch.order.contains(&batch.active)
        {
            self.activate_surviving_neighbor(&batch.order, &batch.active);
        }
        crate::chrome::editor::release_closed_editor_surfaces(
            &self.editor_state,
            cx.entity_id(),
            cx,
        );
        self.persist_session_tabs(cx);
        cx.notify();
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::*;
    use crate::shell::ui_test_support::{click, window};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::VisualTestContext;

    fn selector(prefix: &str, id: &str) -> &'static str {
        Box::leak(format!("{prefix}{id}").into_boxed_str())
    }

    pub(super) fn local(ui: &mut VisualTestContext, shell: &Entity<NetcattyShell>) -> String {
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                #[cfg(unix)]
                let fixture = Some(netcatty_transport::LocalShellInfo {
                    id: "test-sh".into(),
                    name: "sh".into(),
                    path: "/bin/sh".into(),
                    args: vec![],
                    is_default: false,
                });
                #[cfg(not(unix))]
                let fixture = None;
                s.start_local_tab(fixture, cx);
                s.active_tab_id.clone()
            })
        })
    }

    fn open_file(
        ui: &mut VisualTestContext,
        shell: &Entity<NetcattyShell>,
        path: &std::path::Path,
    ) -> String {
        ui.update(|w, cx| shell.update(cx, |s, cx| s.select_tab(SFTP_TAB_ID.to_owned(), w, cx)));
        super::super::active_chrome::tests::open_local_editor(ui, shell, path);
        click(ui, "editor-btn-promote");
        ui.update(|_, cx| {
            shell
                .read(cx)
                .active_tab_id
                .strip_prefix(EDITOR_TAB_ID_PREFIX)
                .unwrap()
                .to_owned()
        })
    }

    fn mouse(ui: &mut VisualTestContext, id: &'static str, button: MouseButton) {
        let p = ui.debug_bounds(id).expect(id).center();
        ui.simulate_event(MouseMoveEvent {
            position: p,
            ..Default::default()
        });
        ui.simulate_event(MouseDownEvent {
            position: p,
            button,
            click_count: 1,
            ..Default::default()
        });
        ui.simulate_event(MouseUpEvent {
            position: p,
            button,
            click_count: 1,
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
    }

    fn cancel_middle_click(ui: &mut VisualTestContext, from: &'static str, to: &'static str) {
        let start = ui.debug_bounds(from).unwrap().center();
        let end = ui.debug_bounds(to).unwrap().center();
        ui.simulate_mouse_down(start, MouseButton::Middle, Default::default());
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds(from).is_some(), "closed {from} on press");
        ui.simulate_event(MouseMoveEvent {
            position: end,
            pressed_button: Some(MouseButton::Middle),
            ..Default::default()
        });
        ui.simulate_mouse_up(end, MouseButton::Middle, Default::default());
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds(from).is_some() && ui.debug_bounds(to).is_some());
    }

    fn drop_at(
        ui: &mut VisualTestContext,
        source: &'static str,
        target: &'static str,
        after: bool,
    ) {
        let start = ui.debug_bounds(source).expect(source).center();
        let bounds = ui.debug_bounds(target).expect(target);
        let end = point(
            if after {
                bounds.right() - px(3.)
            } else {
                bounds.left() + px(3.)
            },
            bounds.center().y,
        );
        ui.simulate_event(MouseMoveEvent {
            position: start,
            ..Default::default()
        });
        ui.simulate_event(MouseDownEvent {
            position: start,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        });
        for pos in [
            start + point(px(8.), px(0.)),
            end - point(px(1.), px(0.)),
            end,
        ] {
            ui.simulate_event(MouseMoveEvent {
                position: pos,
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            });
            ui.update(|w, cx| w.render_frame(cx));
        }
        let shift = match (start.x < bounds.center().x, after) {
            (true, true) => px(-8.),
            (false, false) => px(8.),
            _ => px(0.),
        };
        assert_eq!(ui.debug_bounds(target).unwrap().left(), bounds.left() + shift);
        assert_eq!(ui.debug_bounds(source).unwrap().center().x, start.x);
        ui.simulate_event(MouseUpEvent {
            position: end,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
    }

    #[::core::prelude::v1::test]
    fn terminal_close_focus_retains_the_root_across_workspace_and_session_closes() {
        for root_tab in [SFTP_TAB_ID, VAULT_TAB_ID] {
            let dir = tempfile::tempdir().unwrap();
            let (app, shell, mut ui) = window(dir.path());
            let first = local(&mut ui, &shell);
            let workspace = local(&mut ui, &shell);
            ui.update(|_, cx| shell.update(cx, |s, cx| s.on_split_action(true, cx)));
            let last = local(&mut ui, &shell);
            ui.update(|_, cx| shell.update(cx, |s, cx| {
                s.show_sftp_tab = true;
                assert_eq!(s.workspace_controller.pane_count(&workspace, cx), 2);
                // Mirror the Electron fixture that reorders the workspace between A and C.
                s.tab_order = vec![first.clone(), workspace.clone(), last.clone()];
                s.set_active_tab_id(root_tab.into());
                s.set_active_tab_id(last.clone());
                s.close_tab(&last, cx);
                assert_eq!(s.active_tab_id, workspace);
                s.close_tab(&workspace, cx);
                assert_eq!(s.active_tab_id, first);
                s.close_tab(&first, cx);
                assert_eq!(s.active_tab_id, root_tab);
            }));
            app.quit();
        }
    }

    #[::core::prelude::v1::test]
    fn terminal_close_focus_uses_visible_order_and_excludes_silent_sessions() {
        for reorder in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let (app, shell, mut ui) = window(dir.path());
            let a = local(&mut ui, &shell);
            let hidden = local(&mut ui, &shell);
            let target = local(&mut ui, &shell);
            let b = local(&mut ui, &shell);
            ui.update(|_, cx| shell.update(cx, |s, cx| {
                if reorder {
                    s.tab_order = vec![b.clone(), target.clone(), a.clone(), hidden.clone()];
                } else {
                    s.catty_opened_sessions.silent_tabs.insert(hidden.clone());
                }
                s.set_active_tab_id(VAULT_TAB_ID.into());
                s.set_active_tab_id(target.clone());
                s.close_tab(&target, cx);
                assert_eq!(s.active_tab_id, if reorder { b } else { a });
                s.workspace_controller.close_all(cx);
            }));
            app.quit();
        }
    }

    #[::core::prelude::v1::test]
    fn terminal_close_focus_prefers_a_surviving_terminal_and_ignores_background_closes() {
        let dir = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(dir.path());
        let a = local(&mut ui, &shell);
        let b = local(&mut ui, &shell);
        let c = local(&mut ui, &shell);
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            s.set_active_tab_id(a.clone());
            s.set_active_tab_id(c.clone());
            s.close_tab(&c, cx);
            assert_eq!(s.active_tab_id, a);
            s.close_tab(&b, cx);
            assert_eq!(s.active_tab_id, a);
            s.close_tab(&a, cx);
            assert_eq!(s.active_tab_id, VAULT_TAB_ID);
        }));
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn mixed_top_tabs_bulk_close_tracks_the_anchor_after_reorder() {
        let root = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(root.path());
        let anchor = local(&mut ui, &shell);
        let left = local(&mut ui, &shell);
        let right = local(&mut ui, &shell);
        ui.update(|w, cx| w.render_frame(cx));
        mouse(&mut ui, selector("work-tab-", &anchor), MouseButton::Right);
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.tab_order = vec![left.clone(), anchor.clone(), right.clone()];
                cx.notify();
            });
            w.render_frame(cx);
        });
        // Close Left was disabled when the menu first appeared.
        click(&mut ui, "tab-ctx-left");
        let end = std::time::Instant::now() + std::time::Duration::from_secs(6);
        loop {
            ui.run_until_parked();
            let ids = ui.read(|cx| shell.read(cx).ordered_work_tab_ids());
            if ids == [anchor.clone(), right.clone()] {
                break;
            }
            assert!(std::time::Instant::now() < end, "unexpected tab order {ids:?}");
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
        ui.update(|w, cx| shell.update(cx, |s, cx| {
            // A queued menu command for a vanished anchor must be harmless.
            s.handle_overlay_action(OverlayAction::TabCloseOthers(left), w, cx);
            assert!(!s.checking_busy_tabs && s.tab_close_batch.is_none());
            assert_eq!(s.ordered_work_tab_ids(), [anchor, right]);
        }));
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn mixed_top_tabs_follow_each_drop_edge_shortcuts_overflow_and_dirty_close() {
        let root = tempfile::tempdir().unwrap();
        let (mut app, shell, mut ui) = window(root.path());
        let a = local(&mut ui, &shell);
        let b = local(&mut ui, &shell);
        let path = root.path().join("visible-order.txt");
        std::fs::write(&path, "saved\n").unwrap();
        let editor = open_file(&mut ui, &shell, &path);
        let eid = format!("{EDITOR_TAB_ID_PREFIX}{editor}");
        let fa = selector("work-tab-", &a);
        let fb = selector("work-tab-", &b);
        let fe = selector("editor-top-tab-", &editor);
        ui.simulate_resize(size(px(1450.), px(900.)));
        ui.update(|w, cx| w.render_frame(cx));
        cancel_middle_click(&mut ui, fe, fa);
        cancel_middle_click(&mut ui, fa, fe);
        drop_at(&mut ui, fe, fa, false);
        assert!(ui.debug_bounds(fe).unwrap().center().x < ui.debug_bounds(fa).unwrap().center().x);
        drop_at(&mut ui, fe, fa, true);
        let x = |ui: &mut VisualTestContext, id| ui.debug_bounds(id).unwrap().center().x;
        assert!(x(&mut ui, fa) < x(&mut ui, fe) && x(&mut ui, fe) < x(&mut ui, fb));
        click(&mut ui, fb);
        ui.update(|w, cx| shell.read(cx).focus_handle.clone().focus(w, cx));
        ui.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-4"
        } else {
            "ctrl-4"
        });
        assert_eq!(ui.update(|_, cx| shell.read(cx).active_tab_id.clone()), eid);
        ui.simulate_resize(size(px(580.), px(780.)));
        ui.update(|w, cx| w.render_frame(cx));
        click(&mut ui, "top-tabs-overflow-menu");
        let oa = selector("overflow-tab-", &a);
        let oe = selector("overflow-tab-", &eid);
        let ob = selector("overflow-tab-", &b);
        assert!(ui.debug_bounds(oa).unwrap().center().y < ui.debug_bounds(oe).unwrap().center().y);
        assert!(ui.debug_bounds(oe).unwrap().center().y < ui.debug_bounds(ob).unwrap().center().y);
        click(&mut ui, oe);
        ui.simulate_resize(size(px(1450.), px(900.)));
        ui.update(|w, cx| w.render_frame(cx));
        click(&mut ui, "editor-code-surface");
        ui.simulate_input("changed");
        mouse(&mut ui, fe, MouseButton::Middle);
        click(&mut ui, "editor-unsaved-cancel");
        assert_eq!(ui.update(|_, cx| shell.read(cx).active_tab_id.clone()), eid);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "saved\n");
        mouse(&mut ui, fe, MouseButton::Right);
        assert!(ui.debug_bounds("tab-ctx-editor-window").is_some());
        assert!(ui.debug_bounds("tab-ctx-all").is_none());
        click(&mut ui, "tab-ctx-close");
        click(&mut ui, "editor-unsaved-save");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if ui.update(|_, cx| shell.read(cx).active_tab_id == a) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "active {:?}, shown {:?}, file {:?}, saved {:?}, wanted {a}",
                ui.update(|_, cx| shell.read(cx).active_tab_id.clone()),
                ui.update(|_, cx| shell.read(cx).ordered_work_tab_ids()),
                ui.update(|_, cx| shell
                    .read(cx)
                    .editor_state
                    .tabs
                    .iter()
                    .map(|e| (e.title.clone(), e.save_error.clone()))
                    .collect::<Vec<_>>()),
                std::fs::read_to_string(&path)
            );
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
        assert!(std::fs::read_to_string(&path).unwrap().contains("changed"));
        assert!(ui.debug_bounds(fe).is_none());
        app.quit();
    }
    #[cfg(unix)]
    #[::core::prelude::v1::test]
    fn mixed_top_tabs_check_running_shell_before_files_and_retain_a_cancelled_editors_owner() {
        let root = tempfile::tempdir().unwrap();
        let (mut app, shell, mut ui) = window(root.path());
        let a = local(&mut ui, &shell);
        let b = local(&mut ui, &shell);
        let path = root.path().join("owned.txt");
        std::fs::write(&path, "on disk").unwrap();
        let session = ui.update(|_, cx| {
            shell
                .read(cx)
                .workspace_controller
                .focused_session_id(&a, cx)
                .unwrap()
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
        loop {
            ui.run_until_parked();
            if ui.update(|_, cx| {
                shell
                    .read(cx)
                    .workspace_controller
                    .sessions
                    .local_shell_pid(&session)
                    .is_some()
            }) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "fixture shell did not start"
            );
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
        ui.update(|_, cx| {
            shell
                .read(cx)
                .workspace_controller
                .sessions
                .get_session(&session)
                .unwrap()
                .read(cx)
                .sink
                .send_bytes(bytes::Bytes::from_static(b"sleep 45 & wait\r"))
        });
        super::super::active_chrome::tests::open_owned_file(&mut ui, &shell, &path, Some(&session));
        click(&mut ui, "editor-btn-promote");
        click(&mut ui, "editor-code-surface");
        ui.simulate_input("keep draft");
        let active = ui.update(|_, cx| shell.read(cx).active_tab_id.clone());
        let tab = selector("work-tab-", &a);
        let wait_for = |ui: &mut VisualTestContext,
                        predicate: &dyn Fn(&mut VisualTestContext) -> bool| {
            let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
            loop {
                ui.run_until_parked();
                ui.update(|w, cx| w.render_frame(cx));
                if predicate(ui) {
                    break;
                }
                assert!(
                    std::time::Instant::now() < until,
                    "bulk-close state did not settle"
                );
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        let labels = ui.update(|_, cx| netcatty_ui::i18n::Messages::current(cx));
        mouse(&mut ui, tab, MouseButton::Right);
        click(&mut ui, "tab-ctx-all");
        wait_for(&mut ui, &|_| app.has_pending_prompt());
        assert!(ui.debug_bounds("editor-unsaved-backdrop").is_none());
        app.simulate_prompt_answer(labels.text("confirm.closeBusyTerminal.cancel"));
        wait_for(&mut ui, &|ui| {
            ui.update(|_, cx| !shell.read(cx).checking_busy_tabs)
        });
        assert!(ui.update(|_, cx| shell.read(cx).ordered_work_tab_ids().contains(&b)));
        assert_eq!(
            ui.update(|_, cx| shell.read(cx).active_tab_id.clone()),
            active
        );
        mouse(&mut ui, tab, MouseButton::Right);
        click(&mut ui, "tab-ctx-all");
        wait_for(&mut ui, &|_| app.has_pending_prompt());
        app.simulate_prompt_answer(labels.text("confirm.closeBusyTerminal.close"));
        wait_for(&mut ui, &|ui| {
            ui.debug_bounds("editor-unsaved-backdrop").is_some()
        });
        click(&mut ui, "editor-unsaved-cancel");
        wait_for(&mut ui, &|ui| {
            ui.update(|_, cx| shell.read(cx).tab_close_batch.is_none())
        });
        let kept = ui.update(|_, cx| shell.read(cx).ordered_work_tab_ids());
        assert!(
            kept.contains(&a) && kept.contains(&active) && !kept.contains(&b),
            "surviving tabs {kept:?}"
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "on disk");
        mouse(&mut ui, tab, MouseButton::Right);
        click(&mut ui, "tab-ctx-all");
        wait_for(&mut ui, &|_| app.has_pending_prompt());
        app.simulate_prompt_answer(labels.text("confirm.closeBusyTerminal.close"));
        wait_for(&mut ui, &|ui| {
            ui.debug_bounds("editor-unsaved-backdrop").is_some()
        });
        click(&mut ui, "editor-unsaved-discard");
        wait_for(&mut ui, &|ui| {
            ui.update(|_, cx| shell.read(cx).ordered_work_tab_ids().is_empty())
        });
        assert_eq!(
            ui.update(|_, cx| shell.read(cx).active_tab_id.clone()),
            VAULT_TAB_ID
        );
        app.quit();
    }
    #[::core::prelude::v1::test]
    fn mixed_top_tabs_keep_recordings_split_panes_and_detached_editors_in_order() {
        let root = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(root.path().to_owned(), true).unwrap();
        vault.record_connection_log(serde_json::from_value(serde_json::json!({"id":"session","hostId":"sample","hostLabel":"recording","hostname":"local","username":"user","protocol":"ssh","startTime":1740000000000_i64,"localUsername":"user","localHostname":"local","saved":true,"terminalData":"recorded line\r\n"})).unwrap()).unwrap();
        drop(vault);
        let (mut app, shell, mut ui) = window(root.path());
        ui.simulate_resize(size(px(1450.), px(900.)));
        let workspace = local(&mut ui, &shell);
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.on_split_action(true, cx);
                assert_eq!(
                    s.workspace_controller
                        .get_workspace(&workspace)
                        .unwrap()
                        .read(cx)
                        .root
                        .collect_session_ids()
                        .len(),
                    2
                );
                s.handle_vault_action(VaultAction::SelectNavSection(VaultNavSection::Logs), w, cx);
                s.open_log_replay("session", w, cx);
                assert_eq!(s.active_tab_id, "log-session");
            })
        });
        let path = root.path().join("transcript.txt");
        std::fs::write(&path, "line one\n").unwrap();
        let first = open_file(&mut ui, &shell, &path);
        let file = selector("editor-top-tab-", &first);
        let work = selector("workspace-tab-", &workspace);
        ui.update(|w, cx| w.render_frame(cx));
        cancel_middle_click(&mut ui, work, file);
        cancel_middle_click(&mut ui, "work-tab-log-session", work);
        drop_at(&mut ui, file, work, false);
        click(&mut ui, file);
        mouse(&mut ui, file, MouseButton::Middle);
        assert_eq!(
            ui.update(|_, cx| shell.read(cx).active_tab_id.clone()),
            workspace
        );
        let second = open_file(&mut ui, &shell, &path);
        let second_id = format!("{EDITOR_TAB_ID_PREFIX}{second}");
        let file = selector("editor-top-tab-", &second);
        let log = "work-tab-log-session";
        drop_at(&mut ui, file, log, false);
        assert_eq!(
            ui.update(|_, cx| shell.read(cx).ordered_work_tab_ids()),
            [
                workspace.clone(),
                second_id.clone(),
                "log-session".to_owned()
            ]
        );
        mouse(&mut ui, file, MouseButton::Right);
        click(&mut ui, "tab-ctx-editor-window");
        ui.run_until_parked();
        let handle = ui.update(|_, cx| {
            let s = shell.read(cx);
            assert_eq!(s.active_tab_id, VAULT_TAB_ID);
            s.editor_window.unwrap()
        });
        let mut detached = VisualTestContext::from_window(handle, &app);
        detached.update(|w, cx| w.render_frame(cx));
        assert!(detached.debug_bounds("editor-code-surface").is_some());
        click(&mut ui, log);
        click(&mut ui, file);
        assert_eq!(
            ui.update(|_, cx| shell.read(cx).active_tab_id.clone()),
            "log-session"
        );
        assert_eq!(
            ui.update(|_, cx| shell.read(cx).editor_state.active_detached_tab_id.clone()),
            Some(second.clone())
        );
        mouse(&mut ui, file, MouseButton::Right);
        click(&mut ui, "tab-ctx-close");
        assert_eq!(
            ui.update(|_, cx| shell.read(cx).active_tab_id.clone()),
            "log-session"
        );
        let removed = ui.update(|_, cx| shell.read(cx).ordered_work_tab_ids());
        assert_eq!(removed, [workspace, "log-session".to_owned()]);
        app.quit();
    }
    #[::core::prelude::v1::test]
    fn mixed_top_tabs_overflow_reveals_the_selected_recording_in_the_actual_strip() {
        let root = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(root.path().to_owned(), true).unwrap();
        for i in 0..22 {
            vault.record_connection_log(serde_json::from_value(serde_json::json!({"id":format!("record-{i}"),"hostId":"a","hostLabel":"Recorded terminal","hostname":"terminal","username":"user","protocol":"ssh","startTime":1740000000000_i64+i,"localUsername":"user","localHostname":"local","saved":true,"terminalData":"recorded line\r\n"})).unwrap()).unwrap();
        }
        drop(vault);
        let (mut app, shell, mut ui) = window(root.path());
        ui.simulate_resize(size(px(960.), px(800.)));
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_vault_action(VaultAction::SelectNavSection(VaultNavSection::Logs), w, cx);
                for i in 0..22 {
                    s.open_log_replay(&format!("record-{i}"), w, cx);
                }
            })
        });
        let visible = |ui: &mut VisualTestContext, id: &'static str| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
            loop {
                // The strip entrance uses the executor clock. Wall time alone
                // leaves the first tab 12px outside the viewport indefinitely.
                ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(16));
                ui.run_until_parked();
                ui.update(|w, cx| w.render_frame(cx));
                let viewport = ui.debug_bounds("top-tab-scroll-viewport").unwrap();
                let tab = ui.debug_bounds(id).unwrap();
                if tab.left() >= viewport.left() - px(1.)
                    && tab.right() <= viewport.right() + px(1.)
                {
                    return;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "{id} is at {tab:?} outside {viewport:?}"
                );
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        visible(&mut ui, "work-tab-log-record-21");
        click(&mut ui, "top-tabs-overflow-menu");
        assert!(ui.debug_bounds("overflow-tab-log-record-0").is_some());
        click(&mut ui, "top-tabs-overflow-menu");
        assert!(ui.debug_bounds("overflow-tab-log-record-0").is_none());
        ui.simulate_resize(size(px(780.), px(380.)));
        ui.update(|w, cx| w.render_frame(cx));
        click(&mut ui, "top-tabs-overflow-menu");
        let button = ui.debug_bounds("top-tabs-overflow-menu").unwrap();
        let panel = ui.debug_bounds("top-tab-overflow-popover").unwrap();
        assert_eq!(panel.right(), button.right());
        assert_eq!(panel.top(), button.bottom() + px(4.));
        assert!(panel.size.height <= px(247.));
        for key in ["up", "home", "end", "down", "end"] {
            ui.simulate_keystrokes(key);
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if matches!(key, "up" | "end") {
                let last = ui.debug_bounds("overflow-open-quick-switcher-btn").unwrap();
                assert!(panel.contains(&last.center()), "{last:?} {panel:?}");
            }
        }
        ui.simulate_keystrokes("escape");
        ui.run_until_parked();
        ui.update(|w, cx| {
            w.render_frame(cx);
            assert!(shell.read(cx).tab_overflow.trigger.is_focused(w));
        });
        assert!(ui.debug_bounds("top-tab-overflow-popover").is_none());
        ui.update(|w, cx| {
            w.focus_prev(cx);
            w.focus_next(cx);
            w.render_frame(cx);
            assert!(shell.read(cx).tab_overflow.trigger.is_focused(w));
        });
        let keystroke = gpui_kit::Keystroke::parse("space").unwrap();
        ui.simulate_event(gpui_kit::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        ui.simulate_event(gpui_kit::KeyUpEvent { keystroke });
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("top-tab-overflow-popover").is_some());
        ui.simulate_keystrokes("end");
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        click(&mut ui, "overflow-open-quick-switcher-btn");
        assert!(ui.read(|cx| shell.read(cx).quick_switcher_open));
        ui.simulate_keystrokes("escape");
        ui.update(|w, cx| {
            w.render_frame(cx);
            assert!(shell.read(cx).tab_overflow.trigger.is_focused(w));
        });
        click(&mut ui, "top-tabs-overflow-menu");
        ui.simulate_keystrokes("end up up enter");
        visible(&mut ui, "work-tab-log-record-20");
        assert_eq!(ui.read(|cx| shell.read(cx).active_tab_id.clone()), "log-record-20");
        click(&mut ui, "top-tabs-overflow-menu");
        ui.simulate_keystrokes("end enter");
        ui.run_until_parked();
        assert!(ui.read(|cx| shell.read(cx).quick_switcher_open));
        ui.simulate_keystrokes("escape");
        ui.simulate_resize(size(px(960.), px(800.)));
        ui.update(|w, cx| w.render_frame(cx));
        click(&mut ui, "top-tabs-overflow-menu");
        click(&mut ui, "overflow-tab-log-record-0");
        visible(&mut ui, "work-tab-log-record-0");
        assert_eq!(
            ui.update(|_, cx| shell.read(cx).active_tab_id.clone()),
            "log-record-0"
        );
        app.quit();
    }
}
