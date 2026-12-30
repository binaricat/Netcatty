//! Vault connection history and read-only work tabs.

pub(crate) mod desktop;
mod manager;
mod replay_grid;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_ui::prelude::*;
use replay_grid::{ReplayGrid, Transcript};

use crate::chrome::protocol_visuals::{
    render_protocol_icon, BLUE_400, BLUE_500, TEAL_400, TEAL_500,
};
use crate::model::HostProtocol;
use crate::theme::{NetcattyTokens, ResolvedThemeMode};
use crate::ui_bridge::to_ui_tokens;

const PAGE_SIZE: usize = 30;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionLogFilter {
    All,
    Terminal,
    RemoteDesktop,
    Recorded,
}

#[derive(Debug, Clone)]
pub struct ConnectionLogItem {
    pub id: String,
    pub host_label: String,
    pub session_id: Option<String>,
    pub hostname: String,
    pub username: String,
    pub protocol: HostProtocol,
    pub start_time: i64,
    pub end_time: Option<i64>,
    pub local_username: String,
    pub local_hostname: String,
    pub avatar: Option<(
        Option<String>,
        Option<crate::chrome::distro_avatar::HostAvatarOverride>,
    )>,
    pub clips: Vec<netcatty_domain::models::RemoteDesktopRecordingClip>,
    pub desktop: Option<netcatty_domain::models::RemoteDesktopSessionMetadata>,
    pub events: Vec<netcatty_domain::models::RemoteDesktopSessionEvent>,
    pub starred: bool,
    pub transcript: Transcript,
    pub theme_id: Option<String>,
    pub font_size: Option<f32>,
}

impl ConnectionLogItem {
    pub(crate) fn is_local(&self) -> bool {
        self.protocol == HostProtocol::Local
            || (self.protocol != HostProtocol::Plugin && self.hostname == "localhost")
    }

    fn is_remote_desktop(&self) -> bool {
        self.protocol.is_remote_desktop()
    }

    fn protocol_lower(&self) -> &'static str {
        self.protocol.as_str()
    }
}

#[derive(Debug, Clone)]
pub struct ConnectionLogsState {
    pub logs: Vec<ConnectionLogItem>,
    pub render_limit: usize,
    pub open_replay_log_id: Option<String>,
    pub appearance: Option<crate::theme::ThemeCustomizeModalState>,
    pub filter: ConnectionLogFilter,
    pub exporting: Option<uuid::Uuid>,
    pub(crate) playback: desktop::Playback,
}

/// Official `formatRecordingDuration` (`ConnectionLogsManager.tsx`, `ConnectionLogsManager.test.tsx:21-24`).
#[allow(dead_code)]
pub fn format_recording_duration(ms: u64) -> String {
    let total_seconds = ms / 1000 + u64::from(ms % 1000 >= 500);
    let hours = total_seconds / 3600;
    let minutes = (total_seconds % 3600) / 60;
    let seconds = total_seconds % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

/// Official `formatRecordingBytes` (`ConnectionLogsManager.tsx`, `ConnectionLogsManager.test.tsx:26-28`).
#[allow(dead_code)]
pub fn format_recording_bytes(bytes: u64) -> String {
    if bytes == 0 {
        return String::new();
    }
    let units = ["B", "KB", "MB", "GB"];
    let mut unit = 0;
    let mut divisor = 1u64;
    while bytes >= divisor * 1024 && unit + 1 < units.len() {
        divisor *= 1024;
        unit += 1;
    }
    // JS toFixed rounds positive ties up, while Rust formatting uses ties to even.
    // Scale the byte count before division to keep exact half steps.
    let scale = if unit == 0 { 1u128 } else if bytes >= divisor * 10 { 10 } else { 100 };
    let scaled = (u128::from(bytes) * scale + u128::from(divisor / 2)) / u128::from(divisor);
    let rounded = scaled as f64 / scale as f64;
    format!("{rounded} {}", units[unit])
}

impl Default for ConnectionLogsState {
    fn default() -> Self {
        Self {
            logs: Vec::new(),
            render_limit: PAGE_SIZE,
            open_replay_log_id: None,
            appearance: None,
            filter: ConnectionLogFilter::All,
            exporting: None,
            playback: Default::default(),
        }
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum ConnectionLogsAction {
    SetFilter(ConnectionLogFilter),
    LoadMore,
    ToggleStar(String),
    DeleteLog(String),
    OpenReplay(String),
    CloseReplay,
    OpenAppearance,
    ExportTerminal,
    Desktop(desktop::Action),
}

impl ConnectionLogsState {
    pub fn apply(&mut self, action: ConnectionLogsAction) {
        match action {
            ConnectionLogsAction::SetFilter(f) => {
                self.filter = f;
                self.render_limit = PAGE_SIZE;
            }
            ConnectionLogsAction::LoadMore => {
                self.render_limit = self.render_limit.saturating_add(PAGE_SIZE)
            }
            ConnectionLogsAction::ToggleStar(id) => {
                if let Some(l) = self.logs.iter_mut().find(|l| l.id == id) {
                    l.starred = !l.starred;
                }
            }
            ConnectionLogsAction::DeleteLog(id) => {
                self.logs.retain(|l| l.id != id);
                if self.open_replay_log_id.as_deref() == Some(id.as_str()) {
                    self.open_replay_log_id = None;
                }
            }
            ConnectionLogsAction::OpenReplay(id) => {
                self.appearance = None;
                self.open_replay_log_id = Some(id);
            }
            ConnectionLogsAction::CloseReplay => {
                self.appearance = None;
                self.open_replay_log_id = None;
            }
            ConnectionLogsAction::Desktop(_) | ConnectionLogsAction::OpenAppearance | ConnectionLogsAction::ExportTerminal => {}
        }
    }
}

pub fn render_connection_logs_view<V: 'static>(
    tokens: &NetcattyTokens,
    state: &ConnectionLogsState,
    on_action: impl Fn(&mut V, ConnectionLogsAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let ui = to_ui_tokens(tokens);
    if let Some(replay_log) = state
        .open_replay_log_id
        .as_deref()
        .and_then(|id| state.logs.iter().find(|l| l.id == id))
    {
        return render_log_replay_view(tokens, &ui, state, replay_log, on_action, cx)
            .into_any_element();
    }

    manager::render(tokens, &ui, state, on_action, cx).into_any_element()
}

fn render_log_replay_view<V: 'static>(
    tokens: &NetcattyTokens,
    ui: &UiTokens,
    state: &ConnectionLogsState,
    log: &ConnectionLogItem,
    on_action: impl Fn(&mut V, ConnectionLogsAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let labels = netcatty_ui::i18n::Messages::current(cx);
    let (user, host) = (log.username.as_str(), log.hostname.as_str());
    let local = log.is_local();
    let title = if local {
        labels.text("logs.localTerminal")
    } else if log.host_label.is_empty() {
        host
    } else {
        &log.host_label
    };
    let desktop = log.is_remote_desktop();
    let timeline=desktop.then(||desktop::timeline(log)).unwrap_or_default();
    let date = netcatty_domain::session_log::display_date(log.start_time, labels.locale());
    let icon_color: Hsla = if desktop && log.protocol == HostProtocol::Vnc {
        rgb(if tokens.resolved_mode == ResolvedThemeMode::Dark {
            TEAL_400
        } else {
            0x0d9488
        })
    } else if desktop {
        rgb(if tokens.resolved_mode == ResolvedThemeMode::Dark {
            BLUE_400
        } else {
            0x2563eb
        })
    } else if local {
        rgb(0x10b981)
    } else {
        rgb(BLUE_500)
    }
    .into();
    let icon = if desktop {
        render_protocol_icon(log.protocol, 14., icon_color)
    } else {
        Icon::new(IconName::FileText)
            .size(px(14.))
            .text_color(icon_color)
            .into_any_element()
    };
    let action = |id: &'static str,
                  glyph: IconName,
                  text: Option<&'static str>,
                  which: ConnectionLogsAction,
                  disabled: bool| {
        let dispatch = on_action.clone();
        let is_timeline = matches!(
            &which,
            ConnectionLogsAction::Desktop(desktop::Action::ToggleTimeline)
        );
        div().debug_selector(move || id.into()).child(
            NcButton::new(id, ui)
                .variant(if is_timeline && state.playback.timeline {
                    NcButtonVariant::Secondary
                } else {
                    NcButtonVariant::Ghost
                })
                .size(if text.is_some() {
                    NcButtonSize::Xs
                } else {
                    NcButtonSize::IconXs
                })
                .icon(glyph)
                .when_some(text, |b, t| {
                    if is_timeline {
                        b.label(format!("{t}  {}", timeline.len()))
                    } else {
                        b.label(t)
                    }
                })
                .disabled(disabled)
                .on_click(cx.listener(move |view, _, w, cx| dispatch(view, which.clone(), w, cx))),
        )
    };
    let header = div()
        .id("log-view-header")
        .debug_selector(|| "log-view-header".into())
        .h(px(36.))
        .w_full()
        .flex_shrink_0()
        .px(px(12.))
        .py(px(4.))
        .border_b_1()
        .border_color(ui.border.alpha(0.5))
        .bg(ui.secondary.alpha(0.3))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .size(px(24.))
                        .flex_shrink_0()
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(icon_color.alpha(if desktop { 0.15 } else { 0.10 }))
                        .child(icon),
                )
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ui.foreground)
                        .child(title.to_owned()),
                )
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_size(px(12.))
                        .text_color(ui.muted_foreground)
                        .child(format!(
                            "{date} • {}@{}",
                            log.local_username, log.local_hostname
                        )),
                ),
        )
        .child(
            div()
                .h(px(28.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(6.))
                .when(desktop && !log.clips.is_empty(), |e|{
                    e.when(!timeline.is_empty(), |e|e.child(action("log-recording-timeline",IconName::Clock,Some(labels.text("logView.remoteDesktop.timeline")),ConnectionLogsAction::Desktop(desktop::Action::ToggleTimeline),false)))
                    .child(action("log-recording-download",IconName::Download,Some(labels.text("logView.recording.download")),ConnectionLogsAction::Desktop(desktop::Action::Download),state.exporting.is_some() || state.playback.status==desktop::MediaStatus::Missing))
                    .child(action("log-recording-delete",IconName::Trash,Some(labels.text("logView.recording.delete")),ConnectionLogsAction::Desktop(desktop::Action::AskDelete),false))
                })
                .when(!desktop && !log.transcript.is_empty(), |e| {
                    e.child(action(
                        "log-export",
                        IconName::Download,
                        Some(labels.text("logView.export")),
                        ConnectionLogsAction::ExportTerminal,
                        state.exporting.is_some(),
                    ))
                })
                .when(!desktop, |e| {
                    e.child(action(
                        "log-open-appearance",
                        IconName::Palette,
                        Some(labels.text("logView.appearance")),
                        ConnectionLogsAction::OpenAppearance,
                        false,
                    ))
                })
                .child(
                    div()
                        .h(px(24.))
                        .px(px(8.))
                        .rounded(px(4.))
                        .flex()
                        .items_center()
                        .bg(ui.secondary)
                        .text_color(ui.muted_foreground)
                        .text_size(px(12.))
                        .child(labels.text("logView.readOnly")),
                )
                .child(action(
                    "log-close",
                    IconName::X,
                    None,
                    ConnectionLogsAction::CloseReplay,
                    false,
                )),
        );
    let body = if desktop {
        desktop::render(ui,state,log,timeline,on_action.clone(),cx)
    } else {
        let global = netcatty_terminal::themes::GlobalTerminalAppearance::current(cx);
        let palette = if let Some(draft) = &state.appearance {
            crate::theme::domain_to_renderer_theme(&draft.current_preview_theme()).palette()
        } else {
            global.visual_for_log(log.theme_id.as_deref()).palette
        };
        let size = state
            .appearance
            .as_ref()
            .map(|s| s.font_size)
            .or(log.font_size)
            .unwrap_or(global.terminal_font_size);
        let transcript = if log.transcript.is_empty() {
            let mut message=format!("\x1b[2m--- No terminal data captured for this session ---\x1b[0m\r\n\r\n\x1b[36mHost:\x1b[0m {host}\r\n\x1b[36mUser:\x1b[0m {user}\r\n\x1b[36mProtocol:\x1b[0m {}\r\n\x1b[36mTime:\x1b[0m {date}\r\n",log.protocol_lower());
            if let Some(end) = log.end_time {
                let seconds = ((end - log.start_time) as f64 / 1000.).round() as i64;
                message.push_str(&format!(
                    "\x1b[36mDuration:\x1b[0m {}m {}s\r\n",
                    seconds.div_euclid(60),
                    seconds.rem_euclid(60)
                ));
            }
            Transcript::from(message.as_str())
        } else {
            log.transcript.clone()
        };
        ReplayGrid {
            id: log.id.clone(),
            transcript,
            size,
            palette,
        }
        .into_any_element()
    };
    div()
        .id("vault-log-replay")
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .bg(ui.background)
        .when(!state.playback.fullscreen, |e| e.child(header))
        .child(body)
        .when(state.playback.confirm,|e|{
            let dispatch=|a:desktop::Action|{
                let weak=cx.entity().downgrade();let cb=on_action.clone();
                move |w:&mut Window,cx:&mut App|{let _=weak.update(cx,|v,cx|cb(v,ConnectionLogsAction::Desktop(a.clone()),w,cx));}
            };
            let accept=dispatch(desktop::Action::Delete);let cancel=dispatch(desktop::Action::CancelDelete);let dismiss=dispatch(desktop::Action::CancelDelete);
            e.child(NcConfirmDialog::new("log-delete-recording-dialog",labels.text("logView.recording.deleteConfirmTitle"),labels.text("logView.recording.deleteConfirmDesc"),ui)
                .confirm_label(labels.text("logView.recording.delete")).cancel_label(labels.text("common.cancel")).destructive(true)
                .on_confirm(move|_,w,cx|accept(w,cx)).on_cancel(move|_,w,cx|cancel(w,cx)).on_dismiss(move|w,cx|dismiss(w,cx)))
        })
}

#[cfg(test)]
mod tests {

    use super::{format_recording_bytes, format_recording_duration, ConnectionLogsState};

    #[test]
    fn logs_default_has_zero_demo_fixtures() {
        let state = ConnectionLogsState::default();
        assert!(state.logs.is_empty());
    }

    #[test]
    fn logs_recording_duration_and_bytes_match_official() {
        assert_eq!(format_recording_duration(0), "00:00");
        assert_eq!(format_recording_duration(134_000), "02:14");
        assert_eq!(format_recording_duration(59_500), "01:00");
        assert_eq!(format_recording_duration(3_661_000), "1:01:01");

        assert_eq!(format_recording_bytes(0), "");
        assert_eq!(format_recording_bytes(512), "512 B");
        assert_eq!(format_recording_bytes(1151), "1.12 KB");
        assert_eq!(format_recording_bytes(1152), "1.13 KB");
        assert_eq!(format_recording_bytes(10_496), "10.3 KB");
        assert_eq!(format_recording_bytes(1_179_648), "1.13 MB");
        assert_eq!(format_recording_bytes(11_005_853_696), "10.3 GB");
        assert_eq!(format_recording_bytes(1234), "1.21 KB");
        assert_eq!(format_recording_bytes(4_404_019), "4.2 MB");
    }
}
