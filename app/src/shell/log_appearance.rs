use super::*;
use crate::theme::{
    CustomThemeModalAction, CustomThemeModalState, ThemeCustomizeModalAction as Action,
    ThemeCustomizeModalState, ThemeCustomizeTab,
};
use netcatty_terminal::themes::GlobalTerminalAppearance;
use std::rc::Rc;

use crate::chrome::vault::logs::{ConnectionLogItem, ConnectionLogsState};

#[cfg(all(test, feature = "ui-tests"))]
mod replay_tests;

struct OpenLog {
    tab_id: String,
    // Like AppLogViewSurface, fall back to the opening snapshot after deletion.
    // Immutable terminal bytes are Arc-backed, even for long transcripts.
    original: ConnectionLogItem,
    state: ConnectionLogsState,
}

/// Keep the opening order independently of drag-and-drop tab order.
/// Closing the active log restores the last remaining log, like `removeLogView`.
#[derive(Default)]
pub(super) struct LogReplayTabs(Vec<OpenLog>);

// Both the strip and the overflow menu use the opening snapshot. Keep the
// localhost label independent of the gallery's protocol-specific actions.
fn replay_title(log: &ConnectionLogItem, cx: &App) -> String {
    let messages = crate::chrome::i18n::Messages::current(cx);
    let host = if log.protocol == crate::model::HostProtocol::Local || log.hostname == "localhost" {
        messages.text("tabs.logLocal")
    } else {
        &log.hostname
    };
    format!("{} {host}", messages.text("tabs.logPrefix"))
}

impl LogReplayTabs {
    pub(super) fn title(&self, id: &str, cx: &App) -> Option<String> {
        self.0.iter().find(|tab| tab.tab_id == id).map(|tab| replay_title(&tab.original, cx))
    }

    pub(super) fn get(&self, id: &str) -> Option<&ConnectionLogsState> {
        self.0.iter().find(|tab| tab.tab_id == id).map(|tab| &tab.state)
    }
    pub(super) fn get_mut(&mut self, id: &str) -> Option<&mut ConnectionLogsState> {
        self.0.iter_mut().find(|tab| tab.tab_id == id).map(|tab| &mut tab.state)
    }
    pub(super) fn remove(&mut self, id: &str) -> bool {
        if let Some(i) = self.0.iter().position(|tab| tab.tab_id == id) {
            self.0.remove(i);
            true
        } else {
            false
        }
    }
    /// Every open log replay id, in opening order.
    pub(super) fn ids(&self) -> Vec<String> {
        self.0.iter().map(|tab| tab.tab_id.clone()).collect()
    }
    pub(super) fn latest(&self) -> Option<&str> {
        self.0.last().map(|tab| tab.tab_id.as_str())
    }
}

impl NetcattyShell {
    /// Refresh the rows without replacing tab state (active playback, pending
    /// export, appearance dialog) or changing the order in which tabs opened.
    pub(super) fn refresh_connection_history(&mut self) {
        let Some(store) = self.vault_runtime.as_ref() else { return };
        let rows = store.history_rows();
        for tab in &mut self.log_replays.0 {
            let latest = if let Some(row) = rows.iter().find(|row| row.id == tab.original.id) {
                let mut log = row.clone();
                if log.transcript.is_empty() {
                    if let Some(data) = store.load_connection_log_terminal_data(&log.id) {
                        // Preserve the Arc for unchanged open replays; ReplayGrid
                        // can retain its parsed state across metadata edits.
                        let previous = &tab.state.logs[0].transcript;
                        log.transcript = if previous.as_ref() == data.as_ref() {
                            previous.clone()
                        } else {
                            data
                        };
                    }
                }
                log
            } else {
                tab.original.clone()
            };
            let player = &mut tab.state.playback;
            if player.id.as_ref().is_some_and(|id| !latest.clips.iter().any(|clip| &clip.id == id)) {
                player.release();
                player.id = None;
                player.confirm = false;
            }
            tab.state.logs[0] = latest;
        }
        self.vault_subpages.logs.logs = rows;
    }

    pub(super) fn open_log_replay(&mut self, id: &str, w: &mut Window, cx: &mut Context<Self>) {
        use crate::chrome::vault::logs::ConnectionLogsAction;
        let tab_id = format!("log-{id}");
        if self.log_replays.get(&tab_id).is_none() {
            self.clear_missing_log_theme(id, cx);
            let Some(mut log) = self
                .vault_subpages
                .logs
                .logs
                .iter()
                .find(|log| log.id == id)
                .cloned()
            else {
                return;
            };
            if log.transcript.is_empty() {
                if let Some(data) = self.vault_runtime.as_ref()
                    .and_then(|store| store.load_connection_log_terminal_data(&log.id))
                {
                    log.transcript = data;
                }
            }
            self.tabs.push(WorkTabItem {
                id: tab_id.clone(),
                title: replay_title(&log, cx),
                kind: WorkTabKind::Log,
                host_id: None,
                distro: None,
                address: None,
                status: SessionStatus::Disconnected,
            });
            let mut replay = ConnectionLogsState {
                logs: vec![log.clone()],
                ..Default::default()
            };
            replay.apply(ConnectionLogsAction::OpenReplay(id.to_owned()));
            self.log_replays.0.push(OpenLog {
                tab_id: tab_id.clone(),
                original: log,
                state: replay,
            });
        }
        self.select_tab(tab_id, w, cx);
    }

    pub(super) fn apply_log_gallery_action(
        &mut self,
        action: crate::chrome::vault::logs::ConnectionLogsAction,
        cx: &mut Context<Self>,
    ) {
        use crate::chrome::vault::logs::ConnectionLogsAction as Action;
        let result = match &action {
            Action::ToggleStar(id) => self
                .vault_runtime
                .as_mut()
                .ok_or_else(|| "The log store is unavailable.".to_owned())
                .and_then(|v| {
                    let log = self
                        .vault_subpages
                        .logs
                        .logs
                        .iter()
                        .find(|l| &l.id == id)
                        .ok_or("The log has been removed.")?;
                    v.set_log_saved(id, !log.starred).map_err(|e| e.to_string())
                }),
            Action::DeleteLog(id) => self
                .vault_runtime
                .as_mut()
                .ok_or_else(|| "The log store is unavailable.".to_owned())
                .and_then(|v| v.delete_connection_log(id).map_err(|e| e.to_string())),
            _ => Ok(()),
        };
        match result {
            Ok(()) if matches!(action, Action::ToggleStar(_) | Action::DeleteLog(_)) => {
                if matches!(action, Action::DeleteLog(_)) {
                    self.vault_subpages.logs.apply(action);
                }
                self.refresh_connection_history();
            }
            Ok(()) => self.vault_subpages.logs.apply(action),
            Err(e) => {
                crate::chrome::overlays::toast_error(e, None);
            }
        }
        cx.notify();
    }

    pub(super) fn export_terminal_screen(
        &mut self,
        id: String,
        label: String,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.terminal_screen_exports.insert(id.clone()) {
            return;
        }
        let now = chrono::Utc::now().timestamp_millis();
        let filename = netcatty_domain::session_log::default_filename(&label, "", now);
        let date = netcatty_domain::session_log::document_date(now);
        let saving = save_session_document(filename, label, date, text.into(), true, window, cx);
        cx.spawn(async move |shell, cx| {
            let result = saving.await;
            let _ = shell.update(cx, |shell, cx| {
                shell.terminal_screen_exports.remove(&id);
                if let Err(_error) = result {
                    // Electron `toast.error(t("terminal.saveScreen.failed"))` shows the
                    // localized sentence as the toast body, not the raw I/O error.
                    let message = netcatty_ui::i18n::Messages::current(cx)
                        .text("terminal.saveScreen.failed")
                        .to_owned();
                    crate::chrome::overlays::toast_error(message, None);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn export_replay_transcript(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tab = self.active_tab_id.clone();
        let Some(state) = self.log_replays.get_mut(&tab) else {
            return;
        };
        let Some(log) = state.logs.first() else {
            return;
        };
        if state.exporting.is_some()
            || log.transcript.is_empty()
            || matches!(log.protocol, HostProtocol::Vnc | HostProtocol::Rdp)
        {
            return;
        }
        let raw = log.transcript.clone();
        let label = log.host_label.clone();
        let host = log.hostname.as_str();
        let filename = netcatty_domain::session_log::default_filename(&label, host, log.start_time);
        let date = netcatty_domain::session_log::document_date(log.start_time);
        let saving = save_session_document(filename, label, date, raw, false, window, cx);
        let ticket = uuid::Uuid::new_v4();
        state.exporting = Some(ticket);
        cx.notify();
        cx.spawn(async move |shell, cx| {
            let result = saving.await;
            let _ = shell.update(cx, |shell, cx| {
                if let Some(state) = shell
                    .log_replays
                    .get_mut(&tab)
                    .filter(|s| s.exporting == Some(ticket))
                {
                    state.exporting = None;
                }
                if let Err(error) = result {
                    crate::chrome::overlays::toast_error(error, None);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn clear_missing_log_theme(&mut self, id: &str, cx: &mut Context<Self>) {
        let global = GlobalTerminalAppearance::current(cx);
        let Some(log) = self.vault_subpages.logs.logs.iter().find(|l| l.id == id) else {
            return;
        };
        if log
            .theme_id
            .as_deref()
            .is_some_and(|theme| global.find_theme(theme).is_none())
        {
            if let Err(error) = self.save_log_visual(id, None, log.font_size) {
                crate::chrome::overlays::toast_error(error, None);
            }
        }
    }
    pub(super) fn open_log_appearance(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.log_replays.get_mut(&self.active_tab_id) else {
            return;
        };
        let Some(id) = state.open_replay_log_id.clone() else {
            return;
        };
        let Some(log) = state.logs.iter().find(|log| log.id == id) else {
            return;
        };
        if matches!(
            log.protocol,
            crate::model::HostProtocol::Rdp | crate::model::HostProtocol::Vnc
        ) {
            return;
        }
        let global = GlobalTerminalAppearance::current(cx);
        let explicit = log
            .theme_id
            .clone()
            .filter(|id| global.find_theme(id).is_some());
        let missing = log.theme_id.is_some() && explicit.is_none();
        let size = log.font_size;
        let mut modal = ThemeCustomizeModalState::open_with(
            explicit,
            Some(global.global.theme_id.clone()),
            "menlo".to_owned(),
            size.unwrap_or(global.terminal_font_size),
            self.appearance.read(cx).custom_themes().to_vec(),
        );
        modal.inherited_font_size = size.is_none();
        state.appearance = Some(modal);
        if missing {
            if let Err(e) = self.save_log_visual(&id, None, size) {
                crate::chrome::overlays::toast_error(e, None);
            }
        }
        cx.notify();
    }
    fn save_log_visual(
        &mut self,
        id: &str,
        theme: Option<String>,
        size: Option<f32>,
    ) -> Result<(), String> {
        // Detached tabs stay readable but cannot recreate a removed history row.
        if !self.vault_subpages.logs.logs.iter().any(|l| l.id == id) {
            return Ok(());
        }
        let vault = self.vault_runtime.as_mut().ok_or("The log store is unavailable.")?;
        vault.save_log_appearance(id, theme, size).map_err(|e| e.to_string())?;
        self.refresh_connection_history();
        Ok(())
    }

    pub(super) fn render_log_appearance(
        &self,
        tokens: &crate::theme::NetcattyTokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.app_locked {
            return None;
        }
        let state = self.log_replays.get(&self.active_tab_id)?;
        let id = state.open_replay_log_id.clone()?;
        let modal = state.appearance.as_ref()?;
        let weak = cx.entity().downgrade();
        if let Some(child) = &modal.child_editor {
            let callback = Rc::new(
                move |action: CustomThemeModalAction, _: &mut Window, cx: &mut App| {
                    let _ = weak.update(cx, |shell, cx| {
                        let Some(logs) = shell.log_replays.get_mut(&shell.active_tab_id) else {
                            return;
                        };
                        if logs.open_replay_log_id.as_deref() != Some(&id) {
                            return;
                        }
                        if let Some(modal) = logs.appearance.as_mut() {
                            modal.apply_child_action(action);
                        }
                        cx.notify();
                    });
                },
            );
            Some(crate::theme::render_custom_theme_modal(
                tokens, child, callback, window, cx,
            ))
        } else {
            let callback = Rc::new(move |action: Action, window: &mut Window, cx: &mut App| {
                let _ = weak.update(cx, |shell, cx| {
                    if let Err(error) = shell.handle_log_appearance_action(&id, action, window, cx)
                    {
                        crate::chrome::overlays::toast_error(error, None);
                    }
                    cx.notify();
                });
            });
            Some(crate::theme::render_theme_customize_modal(
                tokens, modal, callback, window, cx,
            ))
        }
    }

    fn handle_log_appearance_action(
        &mut self,
        id: &str,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(state) = self.log_replays.get_mut(&self.active_tab_id) else {
            return Ok(());
        };
        if state.open_replay_log_id.as_deref() != Some(id) {
            return Ok(());
        }
        let Some(modal) = state.appearance.as_mut() else {
            return Ok(());
        };
        let log = state
            .logs
            .iter()
            .find(|l| l.id == id)
            .ok_or("The log has been removed.")?;
        match action {
            Action::SetTab(tab) => modal.active_tab = tab,
            Action::SelectTheme(theme) => {
                modal.select_theme(theme.clone());
                if GlobalTerminalAppearance::current(cx)
                    .find_theme(&theme)
                    .is_some()
                {
                    let size = log.font_size;
                    self.save_log_visual(id, Some(theme), size)?;
                }
            }
            Action::SelectFont(font) => modal.selected_font_id = font,
            Action::StepFontSize(delta) => {
                let size = modal.step_font_size(delta);
                let theme = log.theme_id.clone();
                self.save_log_visual(id, theme, Some(size))?;
            }
            Action::NewCustomTheme => {
                let base = modal.current_preview_theme();
                modal.child_editor = Some(CustomThemeModalState::open_new_from_base(
                    &base,
                    chrono::Utc::now().timestamp_millis(),
                ));
            }
            Action::EditCustomTheme(id) => {
                if let Some(theme) = modal.draft_custom_themes.iter().find(|t| t.id == id) {
                    modal.active_tab = ThemeCustomizeTab::Custom;
                    modal.child_editor = Some(CustomThemeModalState::open_edit(theme));
                }
            }
            Action::ImportItermcolorsFile => {
                let id = id.to_owned();
                let response = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("Import .itermcolors".into()),
                });
                cx.spawn_in(window, async move |weak, cx| {
                    let Ok(Ok(Some(paths))) = response.await else {
                        return;
                    };
                    let Some(path) = paths.first() else { return };
                    let _ = weak.update_in(cx, |shell, window, cx| {
                        if let Err(error) = shell.handle_log_appearance_action(
                            &id,
                            Action::ImportItermcolorsPath(path.to_string_lossy().into_owned()),
                            window,
                            cx,
                        ) {
                            crate::chrome::overlays::toast_error(error, None);
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            Action::ImportItermcolorsPath(path) => {
                let path = std::path::Path::new(&path);
                let xml = crate::theme::terminal_appearance::read_itermcolors(path).map_err(|e| e.to_string())?;
                modal
                    .import_itermcolors_xml(
                        &xml,
                        crate::theme::terminal_appearance::itermcolors_import_name(path),
                    )
                    .ok_or_else(|| {
                        netcatty_ui::i18n::Messages::current(cx)
                            .text("terminal.customTheme.importError")
                            .to_owned()
                    })?;
            }
            Action::Save => {
                self.appearance.update(cx, |store, cx| {
                    store.save_custom_theme_batch(
                        &modal.original_custom_themes,
                        &modal.draft_custom_themes,
                        cx,
                    )
                })?;
                let theme = if modal.original_theme_id.is_none()
                    && modal.display_theme_id.as_ref() == Some(&modal.selected_theme_id)
                {
                    log.theme_id.clone()
                } else {
                    Some(modal.selected_theme_id.clone())
                };
                let size =
                    if modal.inherited_font_size && modal.font_size == modal.original_font_size {
                        None
                    } else {
                        Some(modal.font_size)
                    };
                self.save_log_visual(id, theme, size)?;
                if let Some(state) = self.log_replays.get_mut(&self.active_tab_id) {
                    state.appearance = None;
                }
            }
            Action::Cancel => {
                let theme = modal.original_theme_id.clone();
                let size = (!modal.inherited_font_size).then_some(modal.original_font_size);
                self.save_log_visual(id, theme, size)?;
                if let Some(state) = self.log_replays.get_mut(&self.active_tab_id) {
                    state.appearance = None;
                }
            }
        }
        Ok(())
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::super::ui_test_support::{click, window};
    use super::*;
    use gpui_kit::test::TestWindowExt;

    #[::core::prelude::v1::test]
    fn log_detail_exports_real_text_raw_and_colored_html_and_can_cancel() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path();
        let raw="waiting...\r\x1b[K\x1b[31m正式 <report>\x1b[0m\r\n\x1b[?1049hignore full-screen view\x1b[?1049lcomplete\r\n";
        let mut vault = VaultRuntime::open_in_dir(folder.to_owned(), true).unwrap();
        let make = |id: &str, terminal_data: &str| {
            serde_json::from_value(serde_json::json!({"id":id,"hostId":"server","hostLabel":"中文/主机","hostname":"server","username":"remote","protocol":"ssh","startTime":1740000000000_i64,"localUsername":"luna","localHostname":"mac","saved":true,"terminalData":terminal_data})).unwrap()
        };
        vault.record_connection_log(make("export", raw)).unwrap();
        vault.record_connection_log(make("blank", "")).unwrap();
        let (mut app, shell, mut ui) = window(folder);
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_vault_action(VaultAction::SelectNavSection(VaultNavSection::Logs), w, cx)
            });
            w.render_frame(cx);
        });
        click(&mut ui, "log-row-export");
        assert_eq!(
            ui.debug_bounds("log-view-header").unwrap().size.height,
            px(36.)
        );
        for ext in [None, Some("txt"), Some("log"), Some("html")] {
            let target = ext.map(|ext| folder.join(format!("result.{ext}")));
            click(&mut ui, "log-export");
            assert!(app.did_prompt_for_new_path());
            app.simulate_new_path_selection(|_| target.clone());
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
            while ui.update(|_, cx| {
                shell
                    .read(cx)
                    .log_replays
                    .get("log-export")
                    .unwrap()
                    .exporting
                    .is_some()
            }) {
                ui.run_until_parked();
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(std::time::Duration::from_millis(8));
            }
            ui.update(|w, cx| w.render_frame(cx));
            if let Some(path) = target {
                let out = std::fs::read_to_string(path).unwrap();
                match ext.unwrap() {
                    "txt" => assert_eq!(out, "正式 <report>\ncomplete"),
                    "log" => assert_eq!(out, raw),
                    _ => {
                        assert!(
                            out.contains("color: var(--ansi-1, #cd3131)")
                                && out.contains("正式 &lt;report&gt;")
                                && out.contains("Host: 中文/主机")
                        );
                        assert!(!out.contains("ignore full-screen view"));
                    }
                }
            }
        }
        click(&mut ui, "log-close");
        click(&mut ui, "log-row-blank");
        assert!(ui.debug_bounds("log-export").is_none());
        assert!(ui.debug_bounds("log-open-appearance").is_some());
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod gallery_tests {
    use super::super::ui_test_support::{click, window};
    use super::*;
    use gpui_kit::test::TestWindowExt;

    #[::core::prelude::v1::test]
    fn log_gallery_filters_actual_recordings_pages_sorted_rows_and_persists_bookmarks() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path();
        let mut vault = VaultRuntime::open_in_dir(path.to_owned(), true).unwrap();
        let mut records = vec![];
        for index in (0..34).rev() {
            let id = format!("row-{index}");
            let mut data = serde_json::json!({"id":id,"hostId":"entry","hostLabel":"Saved host","hostname":"vm.invalid","username":"remote-user","localUsername":"local-user","localHostname":"laptop","protocol":"ssh","startTime":1740000000000_i64+index,"saved":false,"terminalData":"real text","hostDistro":"ubuntu","hostIconMode":"custom","hostIconId":"database","hostIconColorMode":"manual","hostIconColorCustom":"#112233"});
            if index == 32 {
                data["protocol"] = "vnc".into();
                data["recordingId"] = "legacy-video".into();
                data["recordingBytes"] = 4404019.into();
                data["recordingDurationMs"] = 134000.into();
            }
            records.push(serde_json::from_value(data).unwrap());
        }
        for rec in records {
            vault.record_connection_log(rec).unwrap();
        }
        let (_app, shell, mut ui) = window(path);
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_vault_action(VaultAction::SelectNavSection(VaultNavSection::Logs), w, cx)
            });
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds("logs-filter-bar").is_some());
        assert_eq!(ui.debug_bounds("logs-filter-bar").unwrap().size.height, px(41.));
        let first = ui.debug_bounds("log-row-row-33").unwrap();
        let second = ui.debug_bounds("log-row-row-32").unwrap();
        assert!(
            first.top() < second.top(),
            "newest first regardless of file order"
        );
        let avatar = ui.debug_bounds("log-host-avatar-row-33").unwrap();
        assert_eq!(avatar.size.width, px(36.));
        ui.update(|w, _| {
            let color: Hsla = rgb(0x112233).into();
            assert!(w
                .painted_quads()
                .iter()
                .any(|q| q.background.as_solid() == Some(color)
                    && (q.bounds.size.width.0 / w.scale_factor() - 36.).abs() < 1.));
        });
        assert!(ui.debug_bounds("log-row-row-0").is_none());
        // The last row sits against the bottom window edge. Scroll inside the
        // list, using the actual log row's horizontal position.
        let x = first.center().x;
        for _ in 0..16 {
            let y = ui.debug_bounds("logs-load-more").map_or(px(-1.), |b| b.center().y);
            let height = ui.update(|w, _| w.viewport_size().height);
            if y > px(45.) && y < height - px(4.) {
                break;
            }
            ui.simulate_event(ScrollEvent {
                position: point(x, height * 0.65),
                delta: ScrollDelta::Pixels(point(px(0.), px(-300.))),
                ..Default::default()
            });
            ui.update(|w, cx| w.render_frame(cx));
        }
        let target = ui.debug_bounds("logs-load-more").unwrap();
        assert!(
            target.center().y < ui.update(|w, _| w.viewport_size().height),
            "final row {target:?}, first {first:?}"
        );
        click(&mut ui, "logs-load-more");
        assert_eq!(ui.update(|_, cx| shell.read(cx).vault_subpages.logs.render_limit), 60);
        // The virtual list only mounts rows adjacent to the viewport.
        for _ in 0..12 {
            if ui.debug_bounds("log-row-row-0").is_some() {
                break;
            }
            let height = ui.update(|w, _| w.viewport_size().height);
            ui.simulate_event(ScrollEvent {
                position: point(x, height * 0.65),
                delta: ScrollDelta::Pixels(point(px(0.), px(-300.))),
                ..Default::default()
            });
            ui.update(|w, cx| w.render_frame(cx));
        }
        assert!(ui.debug_bounds("log-row-row-0").is_some());
        // Deleting a visible older record must not jump back to the newest page.
        click(&mut ui, "log-del-row-1");
        assert!(ui.debug_bounds("log-row-row-1").is_none());
        assert!(ui.debug_bounds("log-row-row-0").is_some());
        assert!(ui.debug_bounds("log-row-row-33").is_none());
        click(&mut ui, "logs-filter-recorded");
        assert!(ui.debug_bounds("log-row-row-32").is_some());
        assert!(ui.debug_bounds("log-row-row-33").is_none());
        click(&mut ui, "log-star-row-32");
        let disk = || VaultRuntime::open_in_dir(path.to_owned(), true).unwrap();
        assert!(
            disk()
                .snapshot()
                .connection_logs
                .iter()
                .find(|log| log.id == "row-32")
                .unwrap()
                .saved
        );
        assert_eq!(
            ui.update(|_, cx| shell.read(cx).active_tab_id.clone()),
            VAULT_TAB_ID
        );
        ui.simulate_keystrokes("space");
        ui.update(|w, cx| w.render_frame(cx));
        assert!(!disk().snapshot().connection_logs.iter().find(|log| log.id == "row-32").unwrap().saved);
        ui.simulate_keystrokes("enter");
        ui.update(|w, cx| w.render_frame(cx));
        assert!(disk().snapshot().connection_logs.iter().find(|log| log.id == "row-32").unwrap().saved);
        click(&mut ui, "logs-filter-all");
        assert!(ui.debug_bounds("log-row-row-0").is_none());
        click(&mut ui, "log-del-row-33");
        assert!(!disk()
            .snapshot()
            .connection_logs
            .iter()
            .any(|log| log.id == "row-33"));
        click(&mut ui, "logs-filter-desktop");
        click(&mut ui, "log-del-row-32");
        assert!(ui.debug_bounds("logs-filter-bar").is_none());
        assert!(
            ui.debug_bounds("log-row-row-31").is_some(),
            "terminal-only vault must fall back to all"
        );
    }
}

fn save_session_document(
    filename: String,
    label: String,
    date: String,
    raw: std::sync::Arc<str>,
    screen: bool,
    window: &Window,
    cx: &mut gpui_kit::App,
) -> gpui_kit::Task<Result<(), String>> {
    let dir = dirs::download_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_default();
    let chooser = choose_session_document(window, dir, filename, cx);
    let background = cx.background_executor().clone();
    cx.spawn(async move |_| match chooser.await? {
        Some(path) => {
            background
                .spawn(async move {
                    let output = if screen {
                        netcatty_domain::session_log::export_plain_screen(
                            &path, &raw, &label, &date,
                        )
                    } else {
                        netcatty_domain::session_log::export(&path, &raw, &label, &date)?
                    };
                    let dir = path
                        .parent()
                        .ok_or("The selected path has no parent directory.")?;
                    let mut temp =
                        tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
                    use std::io::Write;
                    temp.write_all(output.as_bytes())
                        .and_then(|_| temp.as_file().sync_all())
                        .map_err(|e| e.to_string())?;
                    temp.persist(&path).map_err(|e| e.to_string())?;
                    Ok(())
                })
                .await
        }
        None => Ok(()),
    })
}

fn choose_session_document(
    _window: &Window,
    directory: std::path::PathBuf,
    filename: String,
    cx: &mut gpui_kit::App,
) -> gpui_kit::Task<Result<Option<std::path::PathBuf>, String>> {
    // Test windows expose an X11 handle, but they expect `prompt_for_new_path`.
    // The portal chooser stays on real Linux windows only.
    #[cfg(all(target_os = "linux", not(test)))]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let parent = match HasWindowHandle::window_handle(_window).map(|handle| handle.as_raw()) {
            Ok(RawWindowHandle::Xlib(parent)) => Some(parent.window),
            Ok(RawWindowHandle::Xcb(parent)) => Some(parent.window.get().into()),
            // GPUI can clone its Wayland surface before asynchronously exporting the parent.
            // The public raw surface pointer only borrows it for this call.
            _ => None,
        };
        if let Some(xid) = parent {
            return cx.spawn(async move |_| {
                super::session_document_portal::choose(xid, directory, filename).await
            });
        }
    }
    let response = cx.prompt_for_new_path(&directory, Some(&filename));
    cx.spawn(async move |_| {
        response.await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())
    })
}
