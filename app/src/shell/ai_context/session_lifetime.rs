//! AI-opened terminals outlive individual requests and the loopback service.
use super::*;
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

#[derive(Debug)]
struct Session {
    last: Instant,
    active: usize,
}
type Entry = Arc<Mutex<Session>>;

#[derive(Clone, Debug, Default)]
pub(in crate::shell) struct ActivityTracker(Arc<Mutex<HashMap<String, Entry>>>);

pub(super) struct Activity(Vec<Entry>);
impl Drop for Activity {
    fn drop(&mut self) {
        for entry in &self.0 {
            let mut session = entry.lock();
            session.active -= 1;
            session.last = Instant::now();
        }
    }
}

impl ActivityTracker {
    fn track(&self, id: &str) {
        self.0.lock().insert(
            id.into(),
            Arc::new(Mutex::new(Session {
                last: Instant::now(),
                active: 0,
            })),
        );
    }

    pub(super) fn remove(&self, id: &str) {
        self.0.lock().remove(id);
    }

    pub(in crate::shell) fn touch(&self, id: &str) {
        if let Some(entry) = self.0.lock().get(id) {
            entry.lock().last = Instant::now();
        }
    }

    pub(super) fn begin(&self, args: &Value) -> Activity {
        let entries = self.0.lock();
        let ids = args["sessionId"].as_str().into_iter().chain(
            args["sessionIds"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str),
        );
        Activity(
            ids.filter_map(|id| {
                let entry = entries.get(id)?;
                entry.lock().active += 1;
                Some(entry.clone())
            })
            .collect(),
        )
    }

    fn expired(&self, now: Instant, timeout: Duration, busy: impl Fn(&str) -> bool) -> Vec<String> {
        let mut expired = Vec::new();
        self.0.lock().retain(|id, entry| {
            let mut session = entry.lock();
            if busy(id) {
                session.last = now;
            }
            if session.active == 0 && now.saturating_duration_since(session.last) >= timeout {
                expired.push(id.clone());
                return false;
            }
            true
        });
        expired
    }
}

impl NetcattyShell {
    pub(in crate::shell) fn track_ai_session(&mut self, id: &str, cx: &mut Context<Self>) {
        self.catty_opened_sessions.activity.track(id);
        if self.catty_opened_sessions.sweeping {
            return;
        }
        self.catty_opened_sessions.sweeping = true;
        cx.spawn(async move |shell, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(10))
                    .await;
                if !shell
                    .update(cx, |shell, cx| {
                        shell.sweep_ai_sessions(Instant::now(), cx);
                        let active = !shell.catty_opened_sessions.activity.0.lock().is_empty();
                        shell.catty_opened_sessions.sweeping = active;
                        active
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
    }

    pub(in crate::shell) fn sweep_ai_sessions(&mut self, now: Instant, cx: &mut Context<Self>) {
        let Some(prefs) = self.mcp_prefs() else {
            return;
        };
        let timeout = Duration::from_secs(u64::from(prefs.ai_session_idle_minutes()) * 60);
        let runs = self.script_runner.list_runs();
        let expired = self
            .catty_opened_sessions
            .activity
            .expired(now, timeout, |id| {
                self.workspace_controller.sessions.has_visible_job(id)
                    || runs
                        .iter()
                        .any(|run| run.session_id == id && run.ended_at.is_none())
            });
        for id in expired {
            if let Some(tab) = self.session_tab(&id, cx) {
                self.close_terminal_pane(&tab, &id, cx);
                cx.notify();
            } else {
                self.catty_opened_sessions.forget_session(&id);
            }
        }
    }

    pub(in crate::shell) fn open_attached_popup(
        &mut self,
        tab: &str,
        id: &str,
        main: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(workspace) = self.workspace_controller.get_workspace(tab) else { return };
        if !workspace.read(cx).has_session(id) { return; }
        workspace.update(cx, |ws, cx| ws.wake(cx));
        let Some(view) = workspace.read(cx).panes.get(id).cloned() else { return };
        let title = view.read(cx).session.read(cx).tab_title(cx);
        if self.catty_opened_sessions.is_silent(tab) {
            self.catty_opened_sessions.activity.touch(id);
        }
        if let Err(e) = self.open_terminal_popup_window(
            tab.into(),
            Some(id.into()),
            title,
            terminal_popup::PopupContent::Terminal {
                view,
                source: main.window_handle(),
            },
            true,
            cx,
        ) {
            toast_error(e, None);
        }
    }
}

#[cfg(test)]
#[path = "session_lifetime_tests.rs"]
mod tests;
