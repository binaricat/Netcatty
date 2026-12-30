//! The terminal owns its run banner. Closing the Scripts panel has no effect on it.
use super::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use netcatty_terminal::TerminalSessionEntity;
use netcatty_transport::script_runner::{ScriptActivity, ScriptRunStatus};
use netcatty_ui::i18n::Messages;
use std::time::Duration;

struct Banner {
    session: WeakEntity<TerminalSessionEntity>,
    shell: WeakEntity<NetcattyShell>,
    // The coordinator selects the first active run in insertion order.
    active: Vec<ScriptRunHandle>,
    finished: Option<ScriptRunHandle>,
}

pub(super) fn attach(
    session: &Entity<TerminalSessionEntity>,
    run: ScriptRunHandle,
    cx: &mut Context<NetcattyShell>,
) {
    let existing = session
        .read(cx)
        .script_banner
        .clone()
        .and_then(|v| v.downcast::<Banner>().ok());
    let banner = existing.unwrap_or_else(|| {
        let shell = cx.weak_entity();
        let view = cx.new(|_| Banner {
            session: session.downgrade(),
            shell,
            active: Vec::new(),
            finished: None,
        });
        session.update(cx, |session, cx| {
            session.script_banner = Some(view.clone().into());
            cx.notify();
        });
        view
    });
    banner.update(cx, |banner, cx| {
        banner.finished = None;
        banner.active.push(run.clone());
        let run_id = run.run_id().to_owned();
        let mut changes = run.subscribe();
        cx.spawn(async move |banner, cx| {
            loop {
                // Subscribe before reading to catch even a run that finishes before the first paint.
                let finished = !matches!(
                    run.status(),
                    ScriptRunStatus::Running | ScriptRunStatus::Paused
                );
                if banner
                    .update(cx, |banner, cx| {
                        if finished {
                            banner.finished(&run_id, cx);
                        }
                        cx.notify();
                    })
                    .is_err()
                    || finished
                    || changes.changed().await.is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    });
}

impl Banner {
    fn selected(&self) -> Option<&ScriptRunHandle> {
        self.active.first().or(self.finished.as_ref())
    }

    fn finished(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(index) = self.active.iter().position(|run| run.run_id() == id) else {
            return;
        };
        let done = self.active.remove(index);
        if !self.active.is_empty() {
            return;
        }
        self.finished = Some(done);
        let id = id.to_owned();
        let timer = cx.background_executor().timer(Duration::from_secs(5));
        cx.spawn(async move |banner, cx| {
            timer.await;
            let _ = banner.update(cx, |banner, cx| {
                banner.dismiss(&id, cx);
            });
        })
        .detach();
    }

    fn dismiss(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.finished.as_ref().is_some_and(|run| run.run_id() == id) {
            self.finished = None;
            cx.notify();
        }
    }

    fn control(&mut self, id: &str, action: Control, cx: &mut Context<Self>) {
        let Some(run) = self.selected().filter(|run| run.run_id() == id).cloned() else {
            return;
        };
        match (action, run.status()) {
            (Control::Pause, ScriptRunStatus::Running) => run.pause(),
            (Control::Resume, ScriptRunStatus::Paused) => run.resume(),
            (Control::Stop, ScriptRunStatus::Running | ScriptRunStatus::Paused) => run.stop(),
            (Control::Dismiss, _) => {
                self.dismiss(id, cx);
                return;
            }
            _ => return,
        }
        let _ = self.shell.update(cx, |shell, cx| {
            if let Some(row) = shell
                .side_panel_state
                .scripts
                .runs
                .iter_mut()
                .find(|row| row.id == id)
            {
                match run.status() {
                    ScriptRunStatus::Paused => row.status = UiScriptRunStatus::Paused,
                    ScriptRunStatus::Running => row.status = UiScriptRunStatus::Running,
                    _ => {}
                }
            }
            cx.notify();
        });
        cx.notify();
    }
}

#[derive(Clone, Copy)]
enum Control {
    Pause,
    Resume,
    Stop,
    Dismiss,
}

#[derive(Default)]
struct StatusLine {
    text: String,
    highlights: Vec<(std::ops::Range<usize>, HighlightStyle)>,
}

impl StatusLine {
    fn separator(&mut self) {
        if !self.text.is_empty() {
            self.text.push(' ');
        }
        self.text.push_str("· ");
    }

    fn styled(&mut self, value: &str, color: Hsla, weight: FontWeight) {
        let start = self.text.len();
        self.text.push_str(value);
        self.highlights.push((
            start..self.text.len(),
            HighlightStyle {
                color: Some(color),
                font_weight: Some(weight),
                ..Default::default()
            },
        ));
    }

    fn from_run(
        activity: &ScriptActivity,
        elapsed: &str,
        status: UiScriptRunStatus,
        messages: Messages,
        colors: &netcatty_terminal::themes::TerminalChromeColors,
    ) -> Self {
        let mut line = Self::default();
        let done = !matches!(status, UiScriptRunStatus::Running | UiScriptRunStatus::Paused);
        if done {
            line.text.push_str(messages.text(status.status_key()));
        }
        if done || activity.operations > 0 {
            line.separator();
            line.text
                .push_str(messages.lookup("scripts.running.opsPrefix").unwrap_or(""));
            line.styled(
                &activity.operations.to_string(),
                colors.accent,
                FontWeight::SEMIBOLD,
            );
            line.text
                .push_str(messages.lookup("scripts.running.opsSuffix").unwrap_or(""));
        }
        line.separator();
        line.styled(elapsed, colors.accent, FontWeight::SEMIBOLD);
        if done {
            return line;
        }
        if let Some(progress) = &activity.progress {
            line.separator();
            line.text.push_str(&progress.label);
            line.text.push(' ');
            line.styled(
                &format!("{}/{}", progress.current, progress.total),
                colors.accent,
                FontWeight::SEMIBOLD,
            );
        }
        let normalized = activity.label.trim().to_ascii_lowercase();
        if !normalized.is_empty() && normalized != "log" && !normalized.starts_with("sleep ") {
            line.separator();
            line.styled(&activity.label, colors.surface_fg, FontWeight::NORMAL);
        }
        let amber = rgb(0xf59e0b).into();
        if status == UiScriptRunStatus::Paused {
            line.separator();
            line.styled(
                messages.text("scripts.running.status.paused"),
                amber,
                FontWeight::MEDIUM,
            );
        }
        if let Some(pattern) = activity.waiting_for.as_deref() {
            let pattern = if pattern == "shell prompt" || pattern.contains(" | ") {
                messages.text("scripts.running.waitingForShellPrompt")
            } else {
                pattern
            };
            line.separator();
            line.text
                .push_str(messages.text("scripts.running.waitingForLabel"));
            line.text.push(' ');
            line.styled(pattern, amber, FontWeight::MEDIUM);
        } else if let Some(sent) = &activity.last_sent {
            line.separator();
            line.text
                .push_str(messages.text("scripts.running.lastSentLabel"));
            line.text.push(' ');
            line.styled(sent, colors.accent, FontWeight::NORMAL);
        }
        line
    }
}

impl Render for Banner {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(session) = self.session.upgrade() else {
            return div().into_any_element();
        };
        let Some(run) = self.selected() else {
            return div().into_any_element();
        };
        let session = session.read(cx);
        let (_, colors) = session.resolved_colors(cx);
        let top = if session.config.show_host_info_bar {
            34.
        } else {
            8.
        };
        let messages = Messages::current(cx);
        let info = run.summary();
        let activity = run.activity();
        let status = UiScriptRunStatus::from_run(info.status, run);
        let (icon, color) = match status {
            UiScriptRunStatus::Failed => (IconName::X, colors.status_disconnected),
            UiScriptRunStatus::Stopped => (IconName::Square, colors.muted_fg),
            UiScriptRunStatus::Completed => (IconName::Check, colors.status_connected),
            UiScriptRunStatus::Running | UiScriptRunStatus::Paused => (IconName::LoaderCircle, colors.accent),
        };
        let elapsed =
            (info.ended_at.unwrap_or_else(|| run.published_at()) - info.started_at).max(0) / 1000;
        let elapsed = if elapsed >= 60 {
            format!("{}:{:02}", elapsed / 60, elapsed % 60)
        } else {
            format!("{elapsed}s")
        };
        let label = if info.script_label.is_empty() {
            messages.text("scripts.running.unnamed").to_owned()
        } else {
            info.script_label
        };
        let line = StatusLine::from_run(
            &activity,
            &elapsed,
            status,
            messages,
            &colors,
        );
        let accessible = format!("{label} {}", line.text);
        let summary = StyledText::new(line.text).with_highlights(line.highlights);
        let mut bar = div()
            .id("script-execution-overlay")
            .role(Role::Group)
            .aria_label(accessible)
            .absolute()
            .top(px(top))
            .left(px(8.))
            .right(px(8.))
            .px(px(12.))
            .py(px(8.))
            .rounded(px(6.))
            .border_1()
            .border_color(colors.border)
            .bg(colors.surface_bg.alpha(0.92))
            .shadow_md()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(11.))
            .line_height(px(16.))
            .text_color(colors.surface_fg)
            .child(if info.ended_at.is_some() {
                Icon::new(icon)
                    .size(px(14.))
                    .text_color(color)
                    .into_any_element()
            } else {
                Icon::new(icon)
                    .size(px(14.))
                    .text_color(color)
                    .with_animation(
                        "script-status-spinner",
                        Animation::new(Duration::from_secs(1)).repeat(),
                        |icon, phase| icon.transform(Transformation::rotate(percentage(phase))),
                    )
                    .into_any_element()
            })
            .child(
                div()
                    .min_w_0()
                    .max_w(relative(if status == UiScriptRunStatus::Failed { 0.30 } else { 0.42 }))
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(label),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(colors.muted_fg)
                    .child(summary),
            );
        if let Some(error) = info.error.filter(|_| status == UiScriptRunStatus::Failed) {
            let full = error.clone();
            let title = error.clone();
            bar = bar.child(
                div()
                    .id("script-execution-error")
                    .role(Role::Label)
                    .aria_value(title)
                    .max_w(relative(0.32))
                    .min_w_0()
                    .truncate()
                    .text_color(colors.status_disconnected)
                    .tooltip(move |w, cx| {
                        netcatty_ui::controls::text_tooltip(full.clone()).build(w, cx)
                    })
                    .child(error),
            );
        }
        let controls: &[(Control, IconName, &str)] = match info.status {
            ScriptRunStatus::Running => &[
                (Control::Pause, IconName::Pause, "scripts.running.pause"),
                (Control::Stop, IconName::Square, "scripts.running.stop"),
            ],
            ScriptRunStatus::Paused => &[
                (Control::Resume, IconName::Play, "scripts.running.resume"),
                (Control::Stop, IconName::Square, "scripts.running.stop"),
            ],
            _ => &[(Control::Dismiss, IconName::X, "scripts.running.dismiss")],
        };
        let mut buttons = div().flex().items_center().gap(px(4.)).flex_shrink_0();
        for &(action, icon, key) in controls {
            let id = info.run_id.clone();
            let label = messages.text(key);
            buttons = buttons.child(
                div()
                    .id(SharedString::from(format!("{id}-{key}")))
                    .role(Role::Button)
                    .aria_label(label)
                    .focusable()
                    .tab_index(0)
                    .size(px(28.))
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |style| style.bg(colors.toolbar_btn_hover))
                    .focus_visible(move |style| style.border_1().border_color(colors.accent))
                    .tooltip(move |w, cx| {
                        netcatty_ui::controls::text_tooltip(label).build(w, cx)
                    })
                    .on_click(cx.listener(move |banner, _, _, cx| {
                        banner.control(&id, action, cx);
                        cx.stop_propagation();
                    }))
                    .child(Icon::new(icon).size(px(14.))),
            );
        }
        bar.child(buttons).into_any_element()
    }
}
