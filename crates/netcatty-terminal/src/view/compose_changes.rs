//! Only the displayed local worktree is polled. Reads never overlap or disturb the branch menu.
use super::*;
use std::time::{Duration, Instant};

type Scope = (String, String);

pub(super) struct Poll {
    scope: Scope,
    revision: u64,
    reading: bool,
    _task: gpui_kit::Task<()>,
}

pub(super) struct Completed {
    scope: Scope,
    revision: u64,
    at: Instant,
}

impl TerminalView {
    #[cfg(feature = "ui-tests")]
    pub fn changes_poll_is_current(&self, cx: &gpui_kit::App) -> bool {
        let session = self.session.read(cx);
        self.last_changes.as_ref().is_some_and(|done|
            Some(&done.scope.0) == session.cwd.as_ref()
                && Some(&done.scope.1) == session.compose.context_worktree.as_ref()
                && done.revision == session.compose.context_revision
        ) && self.changes_poll.as_ref().is_some_and(|poll| !poll.reading)
    }

    pub(super) fn schedule_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        let scope = session
            .cwd
            .as_ref()
            .zip(session.compose.context_worktree.as_ref());
        let Some((cwd, root)) = scope.filter(|_| {
            window.is_visible()
                && session.compose.open
                && session.compose.context_chips_enabled
                && session.status == SessionStatus::Connected
                && session.protocol.eq_ignore_ascii_case("local")
        }) else {
            self.changes_poll = None;
            self.last_changes = None;
            return;
        };
        let revision = session.compose.context_revision;
        let attempt = session.connection_attempt;
        if self.changes_poll.as_ref().is_some_and(|p| {
            p.scope.0 == *cwd && p.scope.1 == *root && (p.reading || p.revision == revision)
        }) {
            return;
        }
        let scope = (cwd.clone(), root.clone());
        let shown_again = std::mem::take(&mut self.refresh_changes_on_show);
        let delay = self
            .last_changes
            .as_ref()
            .filter(|last| last.scope == scope)
            .map_or(Duration::ZERO, |last| {
                let delay = if shown_again {
                    Duration::ZERO
                } else if last.revision != revision {
                    Duration::from_millis(150)
                } else {
                    Duration::from_secs(10)
                };
                let elapsed = cx
                    .background_executor()
                    .now()
                    .saturating_duration_since(last.at);
                delay.max(Duration::from_secs(1).saturating_sub(elapsed))
            });
        let timer = cx.background_executor().timer(delay);
        let expected = scope.clone();
        let task = cx.spawn_in(window, async move |this, cx| {
            timer.await;
            let request = this
                .update_in(cx, |view, window, cx| {
                    if !window.is_visible() || !view.focus_handle.is_rendered(window) {
                        view.changes_poll = None;
                        view.refresh_changes_on_show = true;
                        return None;
                    }
                    if let Some(poll) = &mut view.changes_poll {
                        poll.reading = true;
                    }
                    let session = view.session.read(cx);
                    Some(
                        session
                            .sink
                            .request_git_changes(expected.0.clone(), expected.1.clone()),
                    )
                })
                .ok()
                .flatten();
            let Some(request) = request else { return };
            let counts = match request {
                Some(rx) => rx.recv().await.ok().flatten(),
                None => None,
            };
            let _ = this.update_in(cx, |view, window, cx| {
                view.changes_poll = None;
                if !window.is_visible() || !view.focus_handle.is_rendered(window) {
                    view.refresh_changes_on_show = true;
                    return;
                }
                let at = cx.background_executor().now();
                view.session.update(cx, |s, cx| {
                    if s.cwd.as_ref() == Some(&expected.0)
                        && s.connection_attempt == attempt
                        && s.compose.open
                        && s.compose.context_worktree.as_ref() == Some(&expected.1)
                        && s.status == SessionStatus::Connected
                    {
                        s.compose.changes_available = counts.is_some();
                        s.compose.git_changes_loading = false;
                        let (files, added, deleted) = counts.unwrap_or_default();
                        s.compose.git_dirty_count = files;
                        s.compose.git_additions = added;
                        s.compose.git_deletions = deleted;
                        cx.notify();
                    }
                });
                view.last_changes = Some(Completed {
                    scope: expected.clone(),
                    revision,
                    at,
                });
                cx.notify();
            });
        });
        self.changes_poll = Some(Poll {
            scope,
            revision,
            reading: false,
            _task: task,
        });
    }
}
