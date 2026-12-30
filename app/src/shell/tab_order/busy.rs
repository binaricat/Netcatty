use super::*;
use std::process::Stdio;
use tokio::io::AsyncReadExt as _;

/// As in ptyProcessTree.cjs, query direct children and keep only the first command of each shell.
async fn active_commands(pids: Vec<u32>) -> Vec<String> {
    let mut cmd = if cfg!(windows) {
        let mut cmd = tokio::process::Command::new("powershell.exe");
        cmd.args(["-NoLogo","-NoProfile","-NonInteractive","-Command",
            r#"Get-CimInstance Win32_Process | ForEach-Object { "$($_.ProcessId) $($_.ParentProcessId) $($_.Name)" }"#]);
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);
        cmd
    } else {
        let mut cmd = tokio::process::Command::new("ps");
        cmd.args(["-A", "-o", "pid=", "-o", "ppid=", "-o", "args="]);
        cmd
    };
    let result = tokio::time::timeout(std::time::Duration::from_secs(3), async {
        let mut child = cmd
            .kill_on_drop(true)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut output = Vec::new();
        let limit = 4 * 1024 * 1024;
        child
            .stdout
            .take()?
            .take(limit + 1)
            .read_to_end(&mut output)
            .await
            .ok()?;
        if output.len() > limit as usize || !child.wait().await.ok()?.success() {
            return None;
        }
        let pids_to_check: HashSet<_> = pids.iter().copied().collect();
        let mut found = std::collections::HashMap::new();
        for line in String::from_utf8_lossy(&output).lines() {
            let Some((_, fields)) = line.trim_start().split_once(char::is_whitespace) else {
                continue;
            };
            let Some((parent, command)) = fields.trim_start().split_once(char::is_whitespace)
            else {
                continue;
            };
            let Ok(parent) = parent.parse::<u32>() else {
                continue;
            };
            let command = command.trim();
            if pids_to_check.contains(&parent) && !command.is_empty() {
                found.entry(parent).or_insert_with(|| command.to_owned());
            }
        }
        Some(
            pids.into_iter()
                .filter_map(|pid| found.remove(&pid))
                .collect(),
        )
    })
    .await;
    result.ok().flatten().unwrap_or_default()
}

impl NetcattyShell {
    pub(in crate::shell) fn request_work_tab_close(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.confirm_busy_tabs(std::slice::from_ref(&id), window, cx, {
            let id = id.clone();
            move |shell, cx| {
                shell.close_with_sidebar_editors(id, None, cx);
                cx.notify();
            }
        });
    }

    pub(in crate::shell) fn request_focused_session_close(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_locked {
            return;
        }
        let id = self.active_tab_id.clone();
        let Some(workspace) = self.workspace_controller.get_workspace(&id) else {
            if self.tabs.iter().any(|t| t.id == id && matches!(t.kind, WorkTabKind::Vnc | WorkTabKind::Rdp)) {
                self.request_work_tab_close(id, window, cx);
            }
            return;
        };
        let view = workspace.read(cx);
        let ids = view.root.collect_session_ids();
        let Some(sid) = ids.iter().find(|s| **s == view.focused_session_id).or(ids.first()).cloned() else {
            return;
        };
        if ids.len() == 1 {
            self.request_work_tab_close(id, window, cx);
            return;
        }
        self.request_pane_close(id, sid, window, cx);
    }

    pub(in crate::shell) fn request_pane_close(
        &mut self, id: String, sid: String, window: &mut Window, cx: &mut Context<Self>,
    ) {
        self.confirm_busy_tabs(&[sid.clone()], window, cx, move |shell, cx| {
            if shell.workspace_controller.get_workspace(&id).is_some_and(|ws| ws.read(cx).has_session(&sid)) {
                shell.close_terminal_pane(&id, &sid, cx);
            }
        });
    }

    pub(super) fn confirm_busy_tabs(
        &mut self,
        ids: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
        proceed: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    ) {
        if self.checking_busy_tabs || self.tab_close_batch.is_some() {
            return;
        }
        let mut pids = Vec::new();
        for id in ids {
            let sessions = self
                .workspace_controller
                .get_workspace(id)
                .map(|ws| ws.read(cx).root.collect_session_ids())
                .unwrap_or_else(|| vec![id.clone()]);
            for session in sessions {
                if let Some(pid) = self.workspace_controller.sessions.local_shell_pid(&session) {
                    if !pids.contains(&pid) {
                        pids.push(pid);
                    }
                }
            }
        }
        if pids.is_empty() {
            proceed(self, cx);
            return;
        }
        self.checking_busy_tabs = true;
        let probe = TokioRuntime::handle(cx).spawn(active_commands(pids));
        cx.spawn_in(window, async move |weak, cx| {
            let commands = probe.await.unwrap_or_default();
            if let Some(first) = commands.first() {
                let answer = weak.update_in(cx, |_, w, cx| {
                    let t = netcatty_ui::i18n::Messages::current(cx);
                    let body = if commands.len() > 1 {
                        t.format(
                            "confirm.closeBusyTerminal.messageWithMore",
                            &[
                                ("command", first),
                                ("count", &(commands.len() - 1).to_string()),
                            ],
                        )
                    } else {
                        t.format("confirm.closeBusyTerminal.message", &[("command", first)])
                    };
                    w.prompt(
                        PromptLevel::Warning,
                        t.text("confirm.closeBusyTerminal.title"),
                        Some(&body),
                        &[
                            PromptButton::cancel(t.text("confirm.closeBusyTerminal.cancel")),
                            PromptButton::ok(t.text("confirm.closeBusyTerminal.close")),
                        ],
                        cx,
                    )
                });
                let accepted = if let Ok(answer) = answer {
                    matches!(answer.await, Ok(1))
                } else {
                    false
                };
                if !accepted {
                    let _ = weak.update(cx, |s, cx| {
                        s.checking_busy_tabs = false;
                        cx.notify();
                    });
                    return;
                }
            }
            let _ = weak.update(cx, |s, cx| {
                s.checking_busy_tabs = false;
                proceed(s, cx);
            });
        })
        .detach();
    }
}
