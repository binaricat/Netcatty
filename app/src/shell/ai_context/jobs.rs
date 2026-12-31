use super::*;
use crate::runtime::terminal_runtime::visible_jobs::{PollCard, Scope, Start};
use netcatty_transport::ai::{
    permission_grants as grants, tool_executors::ExecutorContext, JobAction, JobExecutorFn,
    JobPermission,
};
use netcatty_transport::types::AiPermissionMode as Mode;
use parking_lot::Mutex;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Weak};

#[derive(Clone, Debug)]
struct Chat {
    scope: String,
    stop: CancellationToken,
}

type Chats = Mutex<HashMap<String, Chat>>;
static PROFILES: LazyLock<Mutex<HashMap<PathBuf, Weak<Chats>>>> = LazyLock::new(Default::default);

#[derive(Clone, Debug)]
pub(super) struct Profile(Arc<Chats>);

impl Profile {
    pub(super) fn open(dir: &Path) -> Self {
        let mut profiles = PROFILES.lock();
        profiles.retain(|_, chats| chats.strong_count() != 0);
        let weak = profiles.entry(dir.to_owned()).or_default();
        let chats = weak.upgrade().unwrap_or_default();
        *weak = Arc::downgrade(&chats);
        Self(chats)
    }

    pub(super) fn current_scope(&self,id:&str)->Option<String>{
        self.0.lock().get(id).filter(|chat|!chat.stop.is_cancelled()).map(|chat|chat.scope.clone())
    }

    fn turn(&self, id: &str) -> Chat {
        let mut chats = self.0.lock();
        let chat = chats.entry(id.to_owned()).or_insert_with(|| Chat {
            scope: uuid::Uuid::new_v4().to_string(),
            stop: CancellationToken::new(),
        });
        if chat.stop.is_cancelled() {
            chat.stop = CancellationToken::new();
            chat.scope = uuid::Uuid::new_v4().to_string();
        }
        chat.clone()
    }
}

pub(crate) fn delete_chats<'a>(dir: &Path, ids: impl IntoIterator<Item = &'a str>) {
    if let Some(chats) = PROFILES.lock().get(dir).and_then(Weak::upgrade) {
        let mut chats = chats.lock();
        for id in ids {
            if let Some(chat) = chats.remove(id) {
                chat.stop.cancel();
            }
        }
    }
}

struct Receipt {
    chat: String,
    local_view: bool,
    offset: u64,
    row: Option<String>,
    digest: [u8; 32],
    card: PollCard,
}

#[derive(Clone, Default)]
pub(crate) struct PollCards(Arc<Mutex<VecDeque<Receipt>>>);

impl PollCards {
    fn record(&self, chat: &str, offset: u64, result: &Value, card: PollCard) {
        let mut receipts = self.0.lock();
        // Plain polls must not evict the existing local-view receipts.
        let local_view = result["output"].as_str().is_some_and(|s| s.contains("[REDACTED]"));
        let mut matching = receipts.iter().enumerate().filter(|(_, r)| r.local_view == local_view);
        if let Some((first, _)) = matching.next() {
            if matching.count() >= 63 {
                receipts.remove(first);
            }
        }
        receipts.push_back(Receipt {
            chat: chat.to_owned(),
            local_view,
            offset,
            row: None,
            digest: Sha256::digest(result.to_string()).into(),
            card,
        });
    }

    // Bind the actual poll to a locally generated result row, never a provider call ID.
    pub(crate) fn bind(&self, row: &str, arguments: &str, result: &str) {
        let Ok(control) = serde_json::from_str::<Control>(arguments) else { return };
        let digest: [u8; 32] = Sha256::digest(result).into();
        if let Some(receipt) = self.0.lock().iter_mut().find(|r| {
            r.row.is_none() && r.offset == control.offset && r.digest == digest
        }) {
            receipt.row = Some(row.to_owned());
        }
    }

    pub(crate) fn is_live(&self, chat: &str, row: &str) -> bool {
        self.0.lock().iter().any(|r| {
            r.chat == chat && r.row.as_deref() == Some(row) && r.card.is_live()
        })
    }

    pub(crate) fn display(&self, chat: &str, row: &str, result: &str) -> Option<(String, CancellationToken)> {
        let receipts = self.0.lock();
        let receipt = receipts.iter().find(|r| r.chat == chat && r.row.as_deref() == Some(row))?;
        let digest: [u8; 32] = Sha256::digest(result).into();
        if digest != receipt.digest {
            return None;
        }
        let mut view: Value = serde_json::from_str(result).ok()?;
        let (text, expiry) = receipt.card.text()?;
        if !receipt.local_view && view["output"].as_str()? != text {
            return None;
        }
        view["output"] = Value::String(text);
        Some((serde_json::to_string_pretty(&view).ok()?, expiry))
    }
}

pub(super) struct JobRequest {
    action: JobAction,
    chat: Chat,
    cards: PollCards,
    generations: Arc<HashMap<String, u64>>,
}

impl ReadToolBridge {
    pub(crate) fn job_executor(
        &self,
        workspace: &str,
        chat_id: &str,
        cancel: CancellationToken,
        cards: PollCards,
        cx: &mut App,
    ) -> Option<(JobExecutorFn, CancellationToken)> {
        if chat_id.is_empty() || workspace.is_empty() {
            return None;
        }
        let generations: HashMap<String, u64> = self.3.as_ref()?.upgrade()?.update(cx, |shell, cx| {
            let controller = &shell.workspace_controller;
            let ids = if external_scope::live(workspace) {
                shell.external_ids(workspace, cx)
            } else {
                controller.get_workspace(workspace)?.read(cx).root.collect_session_ids()
            };
            Some(ids.into_iter()
                    .filter_map(|id| {
                        controller
                            .sessions
                            .session_generation(&id)
                            .map(|epoch| (id, epoch))
                    })
                    .collect())
        })?;
        let generations = Arc::new(generations);
        let chat = self.5.as_ref()?.turn(chat_id);
        let stop = chat.stop.clone();
        let tx = self.0.clone();
        let workspace = workspace.to_owned();
        let chat_id = chat_id.to_owned();
        let executor: JobExecutorFn = Arc::new(move |action, arguments| {
            let (reply, response) = async_channel::bounded(1);
            let tx = tx.clone();
            let request = ReadRequest {
                sftp: None,
                screen: None,
                job: Some(JobRequest {
                    action,
                    chat: chat.clone(),
                    cards: cards.clone(),
                    generations: generations.clone(),
                }),
                outputs: None,
                files: Arc::default(),
                workspace: workspace.clone(),
                chat_id: chat_id.clone(),
                name: String::new(),
                arguments,
                cancel: cancel.clone(),
                reply,
            };
            Box::pin(async move {
                tx.send(request)
                    .await
                    .map_err(|_| "Terminal context unavailable.")?;
                let value = response
                    .recv()
                    .await
                    .map_err(|_| "Terminal context unavailable.")?;
                if value.get("ok") == Some(&Value::Bool(false)) {
                    Err(value.to_string())
                } else {
                    Ok(value.to_string())
                }
            })
        });
        Some((executor, stop))
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Command {
    session_id: String,
    command: String,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Control {
    job_id: String,
    #[serde(default)]
    offset: u64,
}

impl NetcattyShell {
    pub(super) fn dispatch_job(
        &mut self,
        request: &ReadRequest,
        job: &JobRequest,
        cx: &mut Context<Self>,
    ) -> Result<Value, String> {
        if self.app_locked
            || request.cancel.is_cancelled()
            || request.reply.is_closed()
            || job.chat.stop.is_cancelled()
            || (!external_scope::live(&request.workspace) && !self.tabs.iter().any(|t| t.id == request.workspace))
        {
            return Err("The originating chat is unavailable.".into());
        }
        let info = self.read_chat_tool(&request.workspace, "workspace_get_info", &json!({}), cx);
        let context = ExecutorContext {
            workspace_id: Some(request.workspace.clone()),
            workspace_name: info["workspaceName"].as_str().map(str::to_owned),
            sessions: serde_json::from_value(info["sessions"].clone())
                .map_err(|_| "Terminal scope is unavailable.")?,
        };
        let scope = Scope {
            chat: &job.chat.scope,
            context: &context,
        };
        let args = &request.arguments;
        match job.action {
            JobAction::Review | JobAction::Start(_) => {
                let command =
                    Command::deserialize(args).map_err(|_| "Invalid terminal start arguments.")?;
                let id = command.session_id.as_str();
                self.ensure_session_scope(&request.workspace, id, cx)?;
                let generation = *job.generations.get(id).ok_or("Terminal session changed.")?;
                if self.workspace_controller.sessions.session_generation(id) != Some(generation) {
                    return Err("Terminal session changed.".into());
                }
                let (mode, blocklist) = self.command_policy(true)?;
                if mode == Mode::Observer {
                    return Err("Observer mode blocks write operations.".into());
                }
                let granted = || -> Result<bool, String> {
                    let dir = self
                        .settings_profile()
                        .ok_or("Command policy is unavailable.")?;
                    let rules = grants::read_permission_grants_file(
                        &grants::permission_grants_file_path(dir),
                    );
                    Ok(grants::match_permission_grant(
                        &rules,
                        &grants::PermissionGrantMatchContext {
                            capability_id: "terminal.start",
                            session_id: Some(id),
                            chat_session_id: Some(&request.chat_id),
                            host_id: None,
                            hostname: None,
                            args: Some(args),
                        },
                    )
                    .is_some())
                };
                let JobAction::Start(permission) = job.action else {
                    let target = context
                        .sessions
                        .iter()
                        .find(|s| s.session_id == id && s.connected)
                        .ok_or("Terminal unavailable.")?;
                    return Ok(
                        json!({"target": format!("{} ({})", target.label, target.hostname), "granted": granted()?}),
                    );
                };
                let approved = match permission {
                    JobPermission::Manual => true,
                    JobPermission::Automatic => mode == Mode::Auto,
                    JobPermission::Rule => granted()?,
                };
                if !approved {
                    return Err("Terminal permission changed. Request approval again.".into());
                }
                self.workspace_controller.sessions.start_visible_job(
                    Start {
                        scope,
                        session: id,
                        generation,
                        command: &command.command,
                        mode,
                        approved,
                        blocklist: &blocklist,
                        cancel: job.chat.stop.clone(),
                    },
                    cx,
                )
            }
            JobAction::Poll | JobAction::Stop => {
                let control =
                    Control::deserialize(args).map_err(|_| "Invalid terminal job arguments.")?;
                let sessions = &self.workspace_controller.sessions;
                if matches!(job.action, JobAction::Poll) {
                    let (result, card) = sessions.poll_with_card(scope, &control.job_id, control.offset)?;
                    if result["output"].as_str().is_some_and(|s| !s.is_empty()) {
                        job.cards.record(&request.chat_id, control.offset, &result, card);
                    }
                    Ok(result)
                } else {
                    sessions.stop_visible_job(scope, &control.job_id)
                }
            }
            JobAction::Active => Ok(json!(self
                .workspace_controller
                .sessions
                .active_visible_jobs(scope))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(all(unix, feature = "ui-tests"))]
    #[::core::prelude::v1::test]
    fn pending_terminal_focus_escape_and_observer_before_dispatch() {
        use crate::chrome::side_panel::ai_chat::pending_terminal_review;
        use crate::shell::ui_test_support::{click, offline_window, wait};
        use gpui_kit::test::TestWindowExt;
        for (tool, dismiss) in [("terminal_execute", true), ("terminal_start", true), ("netcatty/jobStart", true), ("netcatty/jobStart", false)] {
            let dir = tempfile::tempdir().unwrap();
            let (_app, shell, mut ui) = offline_window(dir.path());
            let generation = ui.update(|w, cx| {
                bind_global_keybindings(cx);
                w.activate_window();
                let generation = shell.update(cx, |s, cx| {
                    s.tabs.push(WorkTabItem {
                        id: "review".into(), title: "Local".into(), kind: WorkTabKind::Local,
                        distro: None, host_id: None, address: None, status: SessionStatus::Connected,
                    });
                    s.workspace_controller.open_workspace_session(
                        "review", "local", "Local", "local",
                        TerminalLaunchSpec::Local(netcatty_transport::LocalPtyConfig {
                            program: Some("/bin/cat".into()), ..Default::default()
                        }), None, TerminalConfig::default(), cx,
                    );
                    s.set_active_tab_id("review".into());
                    s.side_panel_state.open_tool(SidePanelTool::AiCatty);
                    cx.notify();
                    s.workspace_controller.sessions.session_generation("local").unwrap()
                });
                w.render_frame(cx);
                generation
            });
            let (reply, _rx) = async_channel::bounded(1);
            let request = ReadRequest {
                sftp: None,
                screen: None,
                job: None, outputs: None, files: Arc::default(), workspace: "review".into(),
                chat_id: "test".into(), name: String::new(), cancel: CancellationToken::new(), reply,
                arguments: json!({"sessionId":"local", "command":"printf test"}),
            };
            let mut job = JobRequest {
                action: JobAction::Review, chat: Profile::open(dir.path()).turn("test"),
                cards: PollCards::default(), generations: Arc::new(HashMap::from([("local".into(), generation)])),
            };
            let dispatch = |ui: &mut VisualTestContext, job: &JobRequest| {
                ui.update(|_, cx| shell.update(cx, |s, cx| s.dispatch_job(&request, job, cx)))
            };
            let mut args = request.arguments.clone();
            if tool == "netcatty/jobStart" {
                wait(&mut ui, "connected review target", |ui| dispatch(ui, &job).is_ok());
                args["target"] = dispatch(&mut ui, &job).unwrap()["target"].clone();
            }
            assert!(ui.update(|_, cx| matches!(shell.read(cx).command_policy(true), Ok((Mode::Confirm, _)))));
            click(&mut ui, "ai-input-body");
            let composer = ui.update(|w, cx| w.focused(cx).unwrap());
            let response = ui.update(|w, cx| {
                let state = shell.read(cx).side_panel_state.ai.clone();
                let response = pending_terminal_review(&state, w, cx, "focus-review", tool, &args);
                w.refresh();
                w.render_frame(cx);
                response
            });
            let once = "sp-ai-tc-1-0-approve-once";
            wait(&mut ui, tool, |ui| ui.debug_bounds(once).is_some());
            ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(150));
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            assert!(ui.update(|w, _| composer.is_focused(w)), "{tool} stole focus");
            assert!(response.is_empty());
            if dismiss {
                // Focus the approval without activating it, then dismiss by keyboard.
                let button = ui.debug_bounds(once).unwrap();
                let outside = point(button.left() - px(4.), button.center().y);
                ui.simulate_mouse_down(button.center(), MouseButton::Left, Default::default());
                ui.simulate_mouse_up(outside, MouseButton::Left, Default::default());
                assert!(response.is_empty());
                ui.simulate_keystrokes("escape");
                assert!(!response.try_recv().unwrap());
            } else {
                click(&mut ui, "ai-perm");
                click(&mut ui, "ai-permission-observer");
                assert!(matches!(response.try_recv(), Err(async_channel::TryRecvError::Empty)));
                click(&mut ui, once);
                assert!(response.try_recv().unwrap());
                job.action = JobAction::Start(JobPermission::Manual);
                assert_eq!(dispatch(&mut ui, &job).unwrap_err(), "Observer mode blocks write operations.");
            }
        }
    }

    #[::core::prelude::v1::test]
    fn chat_epochs_survive_turns_but_not_deletion() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_owned();
        let store = crate::runtime::vault_runtime::chat_sessions::ChatSessionStore::new(root.clone());
        store.save(json!({"id":"chat", "title":"chat", "agentId":"catty", "scope":{"type":"global"},
            "createdAt":1,"updatedAt":1,"messages":[{"id":"m","role":"user","content":"hello","timestamp":1}]}), None).unwrap();
        let a = Profile::open(&root);
        let b = Profile::open(&root);
        let first = a.turn("chat");
        let next = b.turn("chat");
        let other = b.turn("other");
        let foreign_profile = Profile::open(&root.join("another"));
        let foreign = foreign_profile.turn("chat");
        assert_eq!(first.scope, next.scope);
        assert_ne!(first.scope, foreign.scope);
        next.stop.cancel();
        assert!(first.stop.is_cancelled());
        let resumed = a.turn("chat");
        assert_ne!(first.scope, resumed.scope);
        assert!(!resumed.stop.is_cancelled());
        store.delete("chat").unwrap();
        assert!(resumed.stop.is_cancelled());
        assert_ne!(b.turn("chat").scope, resumed.scope);
        assert!(!other.stop.is_cancelled());
        assert!(!foreign.stop.is_cancelled());
    }

    #[::core::prelude::v1::test]
    fn model_cannot_supply_approval_scope_or_generation() {
        for key in [
            "scope",
            "approved",
            "generation",
            "hostId",
            "chatSessionId",
            "shellType",
        ] {
            let mut args = json!({"sessionId":"t", "command":"echo ok"});
            args[key] = json!(true);
            assert!(Command::deserialize(args).is_err());
        }
        assert!(Control::deserialize(json!({"jobId":"j","sessionId":"t"})).is_err());
        assert!(Control::deserialize(json!({"jobId":"j","offset":-1})).is_err());
    }
}
