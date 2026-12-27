//! App-layer routing for `terminal.session-control` and `workspace.tabs`.
//!
//! The application owns every live session and tab. A plugin only receives the
//! bounded public fields of the Electron contract, and input reaches exactly one
//! session without broadcast fan-out.
use super::*;
use crate::runtime::plugin_host_views as views;
use bytes::Bytes;

const MAX_SESSIONS: usize = 200;
const MAX_TABS: usize = 200;
const MAX_ROWS: usize = 300;
const MAX_LINE_CHARS: usize = 4096;
const MAX_SCREEN_BYTES: usize = 262_144;
const MAX_INPUT_BYTES: usize = 8192;

struct PluginTab {
    exposed: String,
    internal: String,
    kind: &'static str,
    title: String,
}

fn bounded_text(value: &str, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        value.to_owned()
    } else {
        value.chars().take(max_chars).collect()
    }
}

fn live_status(status: netcatty_terminal::SessionStatus) -> &'static str {
    match status {
        netcatty_terminal::SessionStatus::Connected => "connected",
        netcatty_terminal::SessionStatus::Connecting
        | netcatty_terminal::SessionStatus::Reconnecting => "connecting",
        netcatty_terminal::SessionStatus::Disconnected | netcatty_terminal::SessionStatus::Error => {
            "disconnected"
        }
    }
}

fn tab_status(status: SessionStatus) -> &'static str {
    match status {
        SessionStatus::Connected => "connected",
        SessionStatus::Connecting => "connecting",
        SessionStatus::Disconnected => "disconnected",
    }
}

impl NetcattyShell {
    /// A tab that is a session without a live terminal: a remote desktop tab, or
    /// one that has not started yet. Log, editor and plugin view tabs are never
    /// sessions, so Electron rejects them by id.
    fn plugin_tab_only_session(&self, id: &str) -> bool {
        if id.starts_with(EDITOR_TAB_ID_PREFIX) || id.starts_with("plugin-view:") {
            return false;
        }
        let Some(tab) = self.tabs.iter().find(|tab| tab.id == id) else {
            return false;
        };
        !matches!(tab.kind, WorkTabKind::Log)
            && self.workspace_controller.get_workspace(id).is_none()
            && self.workspace_controller.sessions.get_session(id).is_none()
            && self
                .workspace_controller
                .sessions
                .get_session(&format!("sess-{id}"))
                .is_none()
    }

    pub(super) fn plugin_terminal_request(
        &mut self,
        request: PluginRequest,
        cx: &mut Context<Self>,
    ) {
        let expected = match request.method {
            "terminals.listSessions" => "terminal.metadata",
            "terminals.readScreen" => "terminal.output",
            "terminals.sendInput" => "terminal.input",
            "terminals.openLocal" => "ui.interact",
            "workspace.listTabs" => "workspace.read",
            "workspace.focusTab" => "workspace.navigate",
            _ => {
                request.deny();
                return;
            }
        };
        if request.permission != expected
            || request.ask
            || self.app_locked
            || request.cancellation.is_cancelled()
        {
            request.deny();
            return;
        }
        let result = match request.method {
            "terminals.listSessions" => Ok(self.plugin_session_summaries(cx)),
            "terminals.readScreen" => self.plugin_read_screen(&request, cx),
            "terminals.sendInput" => self.plugin_send_input(&request, cx),
            "terminals.openLocal" => self.plugin_open_local(cx),
            "workspace.listTabs" => Ok(self.plugin_tab_list(cx)),
            "workspace.focusTab" => self.plugin_focus_tab(&request, cx),
            _ => {
                request.deny();
                return;
            }
        };
        match result {
            Ok(value) => request.respond(Ok(Some(value))),
            Err(error) => request.respond(Err(error)),
        }
    }

    fn plugin_session_summaries(&self, cx: &App) -> Json {
        let mut sessions = Vec::new();
        for (id, entity) in self.workspace_controller.sessions.session_entities() {
            if sessions.len() == MAX_SESSIONS {
                break;
            }
            let session = entity.read(cx);
            let (host, user) = self
                .workspace_controller
                .sessions
                .session_launch_spec(&id)
                .map(TerminalLaunchSpec::host_and_user)
                .unwrap_or((None, None));
            // Every session lives in one tab workspace. Only an explicit
            // workspace is reported as `workspaceId`, like Electron.
            let owner = self
                .workspace_controller
                .workspace_for_session(&id, cx)
                .map(str::to_owned);
            let workspace = owner
                .clone()
                .filter(|ws| self.workspace_controller.is_explicit_workspace(ws));
            let hostname = bounded_text(host.unwrap_or_default(), 1024);
            let label = if session.label.is_empty() {
                if hostname.is_empty() {
                    id.clone()
                } else {
                    hostname.clone()
                }
            } else {
                session.label.clone()
            };
            let active = self.active_tab_id == id
                || owner.as_deref() == Some(self.active_tab_id.as_str());
            let mut summary = json!({
                "sessionId": bounded_text(&id, 128),
                "label": bounded_text(&label, 512),
                "hostname": hostname,
                "protocol": bounded_text(&session.protocol, 64),
                "status": live_status(session.status),
                "active": active,
            });
            if let Some(user) = user {
                summary["username"] = json!(bounded_text(user, 512));
            }
            if let Some(workspace) = workspace {
                summary["workspaceId"] = json!(bounded_text(&workspace, 128));
            }
            sessions.push(summary);
        }
        // Remote desktop and not yet started tabs are sessions without a terminal.
        for tab in &self.tabs {
            if sessions.len() == MAX_SESSIONS {
                break;
            }
            if !self.plugin_tab_only_session(&tab.id) {
                continue;
            }
            let protocol = match tab.kind {
                WorkTabKind::Rdp => "rdp",
                WorkTabKind::Vnc => "vnc",
                WorkTabKind::Local => "local",
                _ => "ssh",
            };
            let hostname = bounded_text(tab.address.as_deref().unwrap_or_default(), 1024);
            let label = if tab.title.is_empty() {
                if hostname.is_empty() {
                    tab.id.clone()
                } else {
                    hostname.clone()
                }
            } else {
                tab.title.clone()
            };
            sessions.push(json!({
                "sessionId": bounded_text(&tab.id, 128),
                "label": bounded_text(&label, 512),
                "hostname": hostname,
                "protocol": protocol,
                "status": tab_status(tab.status),
                "active": self.active_tab_id == tab.id,
            }));
        }
        json!({ "sessions": sessions })
    }

    fn plugin_read_screen(&self, request: &PluginRequest, cx: &App) -> Result<Json, &'static str> {
        let params = &request.args[0];
        let Some(session_id) = params["sessionId"].as_str() else {
            return Err("Terminal session not found");
        };
        let max_rows = params
            .get("maxRows")
            .and_then(Json::as_u64)
            .unwrap_or(80)
            .clamp(1, MAX_ROWS as u64) as usize;
        let Some(entity) = self.workspace_controller.sessions.get_session(session_id) else {
            // Electron answers with its empty default snapshot for a session
            // that has no terminal provider, and rejects every other id.
            if self.plugin_tab_only_session(session_id) {
                return Ok(json!({
                    "sessionId": bounded_text(session_id, 128),
                    "rows": 24,
                    "cols": 80,
                    "lines": [],
                }));
            }
            return Err("Terminal session not found");
        };
        let (lines, rows, cols, _) = entity.read(cx).engine.viewport_snapshot();
        let mut bounded = Vec::new();
        let mut bytes = 0usize;
        for line in lines.iter().rev().take(max_rows).collect::<Vec<_>>().into_iter().rev() {
            let text = bounded_text(line, MAX_LINE_CHARS);
            let len = text.len();
            if bytes + len > MAX_SCREEN_BYTES {
                break;
            }
            bytes += len;
            bounded.push(text);
        }
        Ok(json!({
            "sessionId": bounded_text(session_id, 128),
            "rows": rows,
            "cols": cols,
            "lines": bounded,
        }))
    }

    fn plugin_send_input(
        &mut self,
        request: &PluginRequest,
        cx: &mut Context<Self>,
    ) -> Result<Json, &'static str> {
        let params = &request.args[0];
        let Some(session_id) = params["sessionId"].as_str() else {
            return Err("Terminal session not found");
        };
        let Some(data) = params["data"].as_str() else {
            return Err("Terminal input is invalid");
        };
        if data.len() > MAX_INPUT_BYTES || data.contains('\0') {
            return Err("Terminal input exceeds byte limit");
        }
        let entity = self.workspace_controller.sessions.get_session(session_id);
        if entity.is_none() && !self.plugin_tab_only_session(session_id) {
            return Err("Terminal session not found");
        }
        if let Some(controller) = views::controller(
            self.settings_runtime.as_ref().map(|s| s.root_dir()),
            cx,
        ) {
            controller.plugin_host_service().record_plugin_security_audit(
                &request.plugin_id,
                "terminal.sendInput",
                json!({ "sessionId": bounded_text(session_id, 128), "bytes": data.len() }),
            );
        }
        // A known session without a live terminal reports success and the
        // write goes nowhere, like Electron's fire-and-forget bridge write.
        let Some(entity) = entity else {
            return Ok(json!({ "sent": true }));
        };
        // One session only. Never fan out through a workspace or global broadcast.
        // The write runs outside this shell update because the session's own
        // probes read the shell back.
        let bytes = Bytes::copy_from_slice(data.as_bytes());
        cx.defer(move |cx| {
            entity.update(cx, |session, cx| session.send_input_local_only(bytes, cx))
        });
        Ok(json!({ "sent": true }))
    }

    fn plugin_open_local(&mut self, cx: &mut Context<Self>) -> Result<Json, &'static str> {
        self.start_local_tab(None, cx);
        let session_id = format!("sess-{}", self.active_tab_id);
        if self
            .workspace_controller
            .sessions
            .get_session(&session_id)
            .is_some()
        {
            Ok(json!({ "opened": true, "sessionId": bounded_text(&session_id, 128) }))
        } else {
            Ok(json!({ "opened": true }))
        }
    }

    fn plugin_tab_entries(&self, cx: &App) -> Vec<PluginTab> {
        let workspace_ids = self.workspace_controller.workspace_ids();
        let log_ids = self.log_replays.ids();
        let mut ids: Vec<String> = Vec::new();
        for id in self
            .tab_order
            .iter()
            .chain(self.tabs.iter().map(|tab| &tab.id))
            .chain(workspace_ids.iter())
            .chain(log_ids.iter())
        {
            if !ids.contains(id) {
                ids.push(id.clone());
            }
        }
        let mut workspaces = Vec::new();
        let mut sessions = Vec::new();
        let mut logs = Vec::new();
        for id in ids {
            if id == VAULT_TAB_ID
                || id == SFTP_TAB_ID
                || id.starts_with(EDITOR_TAB_ID_PREFIX)
                || id.starts_with("plugin-view:")
            {
                continue;
            }
            let tab = self.tabs.iter().find(|tab| tab.id == id);
            let title = tab
                .map(|tab| tab.title.trim().to_owned())
                .filter(|title| !title.is_empty());
            if self.workspace_controller.get_workspace(&id).is_some() {
                if self.workspace_controller.is_explicit_workspace(&id) {
                    workspaces.push(PluginTab {
                        exposed: id.clone(),
                        internal: id.clone(),
                        kind: "workspace",
                        title: title.unwrap_or_else(|| "Workspace".to_owned()),
                    });
                } else {
                    let Some((session_id, label)) = self
                        .workspace_controller
                        .workspace_sessions_summary(&id, cx)
                        .into_iter()
                        .next()
                    else {
                        continue;
                    };
                    sessions.push(PluginTab {
                        exposed: session_id,
                        internal: id.clone(),
                        kind: "session",
                        title: title
                            .or_else(|| (!label.is_empty()).then_some(label))
                            .unwrap_or_else(|| "Terminal".to_owned()),
                    });
                }
            } else if self.log_replays.get(&id).is_some()
                || tab.is_some_and(|tab| tab.kind == WorkTabKind::Log)
            {
                logs.push(PluginTab {
                    exposed: id.clone(),
                    internal: id.clone(),
                    kind: "log",
                    title: title.unwrap_or_else(|| "Log".to_owned()),
                });
            } else if tab.is_some() {
                sessions.push(PluginTab {
                    exposed: id.clone(),
                    internal: id.clone(),
                    kind: "session",
                    title: title.unwrap_or_else(|| "Terminal".to_owned()),
                });
            }
        }
        workspaces.into_iter().chain(sessions).chain(logs).collect()
    }

    fn plugin_tab_list(&self, cx: &App) -> Json {
        let mut tabs = vec![json!({
            "id": VAULT_TAB_ID,
            "kind": "vault",
            "title": "Vault",
            "active": self.active_tab_id == VAULT_TAB_ID,
        })];
        if self.show_sftp_tab {
            tabs.push(json!({
                "id": SFTP_TAB_ID,
                "kind": "sftp",
                "title": "SFTP",
                "active": self.active_tab_id == SFTP_TAB_ID,
            }));
        }
        let entries = self.plugin_tab_entries(cx);
        // Electron reports the active tab id as it is, including the vault and
        // the SFTP tab.
        let active = if self.active_tab_id == VAULT_TAB_ID {
            VAULT_TAB_ID.to_owned()
        } else if self.active_tab_id == SFTP_TAB_ID {
            if self.show_sftp_tab {
                SFTP_TAB_ID.to_owned()
            } else {
                String::new()
            }
        } else {
            entries
                .iter()
                .find(|entry| entry.internal == self.active_tab_id)
                .map(|entry| entry.exposed.clone())
                .unwrap_or_else(|| self.active_tab_id.clone())
        };
        for entry in entries.into_iter().take(MAX_TABS - tabs.len()) {
            tabs.push(json!({
                "id": bounded_text(&entry.exposed, 128),
                "kind": entry.kind,
                "title": bounded_text(&entry.title, 512),
                "active": entry.internal == self.active_tab_id,
            }));
        }
        json!({ "activeTabId": bounded_text(&active, 128), "tabs": tabs })
    }

    fn plugin_focus_tab(
        &mut self,
        request: &PluginRequest,
        cx: &mut Context<Self>,
    ) -> Result<Json, &'static str> {
        let Some(tab_id) = request.args[0]["tabId"].as_str() else {
            return Ok(json!({ "focused": false }));
        };
        let entries = self.plugin_tab_entries(cx);
        let resolved = if tab_id == VAULT_TAB_ID {
            Some(VAULT_TAB_ID.to_owned())
        } else if tab_id == SFTP_TAB_ID {
            // The SFTP tab only exists while it is shown.
            self.show_sftp_tab.then(|| SFTP_TAB_ID.to_owned())
        } else {
            entries
                .iter()
                .find(|entry| entry.exposed == tab_id)
                .map(|entry| entry.internal.clone())
                .or_else(|| {
                    // A member session of an explicit workspace focuses its workspace.
                    self.workspace_controller
                        .workspace_for_session(tab_id, cx)
                        .filter(|ws| self.workspace_controller.is_explicit_workspace(ws))
                        .map(str::to_owned)
                })
        };
        let Some(internal) = resolved else {
            return Ok(json!({ "focused": false }));
        };
        self.set_active_tab_id(internal);
        cx.notify();
        Ok(json!({ "focused": true }))
    }
}

// The guest supplies neither permission copy nor terminal text. Keep each
// permission specific to this operation.
pub(super) fn approval(locale: &str, method: &str) -> Option<(&'static str, &'static str)> {
    let index = match method {
        "terminals.listSessions" => 0,
        "terminals.readScreen" => 1,
        "terminals.sendInput" => 2,
        "terminals.openLocal" => 3,
        "workspace.listTabs" => 4,
        "workspace.focusTab" => 5,
        _ => return None,
    };
    let (titles, bodies) = match locale {
        "zh-CN" => (
            [
                "允许列出已打开的终端会话？",
                "允许读取一个终端的屏幕内容？",
                "允许向一个终端发送输入？",
                "允许打开一个新的本地终端？",
                "允许列出已打开的标签页？",
                "允许切换到另一个标签页？",
            ],
            [
                "插件将收到会话名称、地址、协议和连接状态。",
                "插件将收到该终端当前屏幕上的文字，其中可能包含敏感信息。",
                "输入会直接发送到该终端并执行，可能执行命令或更改远端状态。",
                "这会在主窗口中新建一个本地终端标签页。",
                "插件将收到当前打开的标签页及其标题。",
                "主窗口会切换到该标签页，并显示其中的内容。",
            ],
        ),
        "zh-TW" => (
            [
                "允許列出已開啟的終端機工作階段？",
                "允許讀取一個終端機的螢幕內容？",
                "允許向一個終端機傳送輸入？",
                "允許開啟一個新的本機終端機？",
                "允許列出已開啟的索引標籤？",
                "允許切換到另一個索引標籤？",
            ],
            [
                "外掛將收到工作階段名稱、位址、協定和連線狀態。",
                "外掛將收到該終端機目前螢幕上的文字，其中可能包含敏感資訊。",
                "輸入會直接傳送到該終端機並執行，可能執行命令或變更遠端狀態。",
                "這會在主視窗中新增一個本機終端機索引標籤。",
                "外掛將收到目前開啟的索引標籤及其標題。",
                "主視窗會切換到該索引標籤，並顯示其中的內容。",
            ],
        ),
        "es" => (
            [
                "¿Permitir listar las sesiones de terminal abiertas?",
                "¿Permitir leer la pantalla de una terminal?",
                "¿Permitir enviar entrada a una terminal?",
                "¿Permitir abrir una nueva terminal local?",
                "¿Permitir listar las pestañas abiertas?",
                "¿Permitir cambiar a otra pestaña?",
            ],
            [
                "El complemento recibirá el nombre, la dirección, el protocolo y el estado de conexión.",
                "El complemento recibirá el texto visible de esa terminal, que puede incluir datos confidenciales.",
                "La entrada se envía y se ejecuta en esa terminal, y puede ejecutar comandos o cambiar el estado remoto.",
                "Esto abre una nueva pestaña de terminal local en la ventana principal.",
                "El complemento recibirá las pestañas abiertas y sus títulos.",
                "La ventana principal cambiará a esa pestaña y mostrará su contenido.",
            ],
        ),
        "ru" => (
            [
                "Разрешить получить список открытых сеансов терминала?",
                "Разрешить прочитать экран одного терминала?",
                "Разрешить отправить ввод в один терминал?",
                "Разрешить открыть новый локальный терминал?",
                "Разрешить получить список открытых вкладок?",
                "Разрешить переключиться на другую вкладку?",
            ],
            [
                "Плагин получит имя, адрес, протокол и состояние подключения сеанса.",
                "Плагин получит видимый текст этого терминала, который может содержать конфиденциальные данные.",
                "Ввод отправляется в этот терминал и выполняется, может запускать команды или менять состояние на удалённой стороне.",
                "Это откроет новую вкладку локального терминала в главном окне.",
                "Плагин получит открытые вкладки и их заголовки.",
                "Главное окно переключится на эту вкладку и покажет её содержимое.",
            ],
        ),
        _ => (
            [
                "Allow listing open terminal sessions?",
                "Allow reading one terminal screen?",
                "Allow sending input to one terminal?",
                "Allow opening a new local terminal?",
                "Allow listing open tabs?",
                "Allow switching to another tab?",
            ],
            [
                "The plugin will receive session names, addresses, protocols and connection states.",
                "The plugin will receive the visible text of that terminal, which may include sensitive information.",
                "The input is sent to that terminal and runs there. It can run commands or change remote state.",
                "This opens a new local terminal tab in the main window.",
                "The plugin will receive the open tabs and their titles.",
                "The main window switches to that tab and shows its content.",
            ],
        ),
    };
    Some((titles[index], bodies[index]))
}

pub(super) mod selection_host;

#[cfg(test)]
mod tests;
