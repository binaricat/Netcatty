mod recording;
use super::*;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use std::rc::Rc;

type DesktopDispatch = Rc<dyn Fn(ConnectionLogsAction, &mut Window, &mut App)>;

struct TimelineEventItem {
    id: String,
    kind: String,
    summary: String,
    outcome: Option<&'static str>,
    detail: Option<String>,
    time_label: String,
    action: Option<Action>,
}

struct DesktopTimelineState {
    list: ListState,
    count: usize,
}

#[derive(IntoElement)]
struct DesktopTimelineList {
    log_id: String,
    ui: UiTokens,
    events: Rc<Vec<TimelineEventItem>>,
    dispatch: DesktopDispatch,
    bounded_max_h: Option<f32>,
}

impl RenderOnce for DesktopTimelineList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let count = self.events.len();
        let ui = self.ui;
        let events = self.events;
        let dispatch = self.dispatch;
        let drawer = self.bounded_max_h.is_none();
        let muted = if drawer { rgb(0x737373).into() } else { ui.muted_foreground };

        let render_event = move |ix: usize| {
            let ev = &events[ix];
            let on = dispatch.clone();
            let selector = format!("log-event-{}", ev.id);
            div()
                .w_full()
                .when(ix > 0, |el| el.border_t_1().border_color(if drawer {
                    rgba(0x262626cc).into()
                } else {
                    ui.border.alpha(0.5)
                }))
                .child(
                    div()
                        .id(SharedString::from(selector.clone()))
                        .debug_selector(move || selector.clone())
                        .px(px(if drawer { 14. } else { 20. }))
                        .py(px(if drawer { 10. } else { 12. }))
                        .text_color(if drawer { rgb(0xe5e5e5).into() } else { ui.foreground })
                        .line_height(px(16.))
                        .text_size(px(12.))
                        .when_some(ev.action.clone(), |e, a| {
                            e.cursor_pointer()
                                .hover(|s| s.bg(rgba(0x26262699)))
                                .on_click(move |_, w, cx| {
                                    on(ConnectionLogsAction::Desktop(a.clone()), w, cx)
                                })
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(if drawer { 6. } else { 12. }))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(div().flex_shrink_0()
                                            .when(!drawer, |el| el.self_start().mt(px(2.)))
                                            .child(event_icon(&ev.kind, &ui)))
                                        .min_w_0()
                                        .child(
                                            div()
                                                .min_w_0()
                                                .when(drawer, |s| s.overflow_hidden().whitespace_nowrap().text_ellipsis())
                                                .when(!drawer, |s| s.whitespace_normal())
                                                .child(ev.summary.clone()),
                                        )
                                        .when_some(ev.outcome, |e, outcome| {
                                            e.child(
                                                div()
                                                    .flex_shrink_0()
                                                    .rounded(px(4.))
                                                    .border_1()
                                                    .border_color(rgba(0xf59e0b66))
                                                    .bg(rgba(0xf59e0b26))
                                                    .px(px(4.))
                                                    .text_size(px(9.))
                                                    .text_color(rgb(0xf59e0b))
                                                    .child(outcome.to_uppercase()),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .font_family("JetBrains Mono")
                                        .text_size(px(if drawer { 10. } else { 11. }))
                                        .text_color(muted)
                                        .when(ev.action.is_some(), |e| {
                                            e.flex()
                                                .items_center()
                                                .gap(px(4.))
                                                .rounded(px(4.))
                                                .px(px(6.))
                                                .py(px(2.))
                                                .bg(ui.primary.alpha(0.2))
                                                .text_color(ui.primary)
                                                .child(Icon::new(IconName::Play).size(px(9.)))
                                        })
                                        .child(ev.time_label.clone()),
                                ),
                        )
                        .when_some(ev.detail.clone(), |e, d| {
                            e.child(
                                div()
                                    .mt(px(if drawer { 4. } else { 2. }))
                                    .when(!drawer, |s| s.ml(px(24.)))
                                    .text_size(px(11.))
                                    .whitespace_normal()
                                    .text_color(if drawer { rgb(0xa3a3a3).into() } else { ui.muted_foreground })
                                    .child(d),
                            )
                        }),
                )
                .into_any_element()
        };

        // Inferred list height is measured without a width constraint, so it
        // undercounts wrapped summaries. Let short histories use the page's
        // scroll area. Once even single-line rows fill the viewport, virtualize.
        const MIN_ROW_HEIGHT: f32 = 16. + 2. * 12.;
        if self.bounded_max_h.is_some_and(|limit| count as f32 * MIN_ROW_HEIGHT < limit) {
            return div().w_full().flex_shrink_0().children((0..count).map(render_event));
        }

        let state = window.use_keyed_state(
            SharedString::from(format!("log-desktop-timeline-{}", self.log_id)),
            cx,
            |_, _| DesktopTimelineState {
                list: ListState::new(0, ListAlignment::Top, px(240.0)),
                count: 0,
            },
        );
        let list_state = state.update(cx, |s, _| {
            if s.list.item_count() != count || s.count != count {
                s.list.reset(count);
                s.count = count;
            }
            s.list.clone()
        });

        let list_el = gpui_kit::list(list_state.clone(), move |ix, _, _| render_event(ix))
            .size_full();

        div()
            .relative()
            .w_full()
            .min_h_0()
            .when_some(self.bounded_max_h, |el, max_h| el.h(px(max_h)))
            .when(self.bounded_max_h.is_none(), |el| el.flex_1())
            .overflow_hidden()
            .child(list_el)
            .child(
                Scrollbar::vertical(&list_state)
                    .id("log-desktop-events-scrollbar")
                    .mode(ScrollbarMode::Always)
                    .styles(move |styles| {
                        styles
                            .track(|s| s.bg(Hsla::transparent_black()))
                            .thumb(move |s| {
                                s.bg(muted.alpha(0.32))
                                    .width(px(4.0))
                                    .inset(px(3.0))
                                    .radius(px(2.0))
                            })
                    }),
            )
    }
}
use crate::runtime::rdp_vnc_runtime::playback::Decoded;
use netcatty_domain::models::RemoteDesktopRecordingClip as Clip;
use std::sync::Arc;

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) enum MediaStatus {
    #[default]
    Idle,
    Loading,
    Ready,
    Missing,
    Error(String),
}
#[derive(Clone)]
pub(crate) struct Playback {
    pub id: Option<String>,
    pub poster: Option<(String, Option<std::path::PathBuf>)>,
    pub position: u64,
    pub playing: bool,
    pub fullscreen: bool,
    pub controls_focus: Option<FocusHandle>,
    pub muted: bool,
    pub timeline: bool,
    pub confirm: bool,
    pub frame: Option<Arc<RenderImage>>,
    pub status: MediaStatus,
    pub receiver: Option<async_channel::Receiver<Decoded>>,
    pub ticket: uuid::Uuid,
}
impl std::fmt::Debug for Playback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Playback")
            .field("id", &self.id)
            .field("position", &self.position)
            .field("status", &self.status)
            .finish()
    }
}
impl Default for Playback {
    fn default() -> Self {
        Self {
            id: None,
            poster: None,
            position: 0,
            playing: false,
            fullscreen: false,
            controls_focus: None,
            muted: false,
            timeline: true,
            confirm: false,
            frame: None,
            status: MediaStatus::Idle,
            receiver: None,
            ticket: uuid::Uuid::new_v4(),
        }
    }
}
impl Playback {
    pub fn release(&mut self) {
        self.restart();
        self.frame = None;
        self.fullscreen = false;
    }
    pub fn restart(&mut self) {
        if let Some(rx) = self.receiver.take() {
            rx.close();
        }
        self.ticket = uuid::Uuid::new_v4();
        self.status = MediaStatus::Idle;
        self.playing = false;
    }
    pub fn clip<'a>(&self, log: &'a ConnectionLogItem) -> Option<&'a Clip> {
        self.id
            .as_ref()
            .and_then(|id| log.clips.iter().find(|c| c.id == *id))
            .or_else(|| log.clips.last())
    }
}
#[derive(Clone, Debug)]
pub enum Action {
    ToggleTimeline,
    Fullscreen,
    Mute,
    Seek(String, u64),
    SeekEvent(String, u64),
    Play,
    Download,
    AskDelete,
    CancelDelete,
    Delete,
}

fn seek(clips: &[Clip], time: i64) -> Option<Action> {
    for tolerance in [0, 1000] {
        for clip in clips {
            let duration = if clip.duration_ms > 0 {
                clip.duration_ms
            } else {
                clip.ended_at.saturating_sub(clip.started_at).max(0) as u64
            };
            let end = clip.ended_at.max(
                clip.started_at
                    .saturating_add(i64::try_from(duration).unwrap_or(i64::MAX)),
            );
            if time >= clip.started_at.saturating_sub(tolerance)
                && time <= end.saturating_add(tolerance)
            {
                return Some(Action::SeekEvent(
                    clip.id.clone(),
                    duration.min(time.saturating_sub(clip.started_at).max(0) as u64),
                ));
            }
        }
    }
    None
}

pub(super) struct TimelineEntry {
    id: String,
    timestamp: i64,
    summary: String,
    detail: Option<String>,
    kind: String,
    outcome: Option<&'static str>,
}
fn timeline_item(ev: TimelineEntry, clips: &[Clip]) -> TimelineEventItem {
    let action = seek(clips, ev.timestamp);
    let time_label = match &action {
        Some(Action::SeekEvent(_, offset)) => format_recording_duration(*offset),
        _ => chrono::DateTime::from_timestamp_millis(ev.timestamp)
            .map(|v| v.with_timezone(&chrono::Local).format("%H:%M:%S").to_string())
            .unwrap_or_else(|| "--:--:--".into()),
    };
    TimelineEventItem {
        action,
        time_label,
        id: ev.id,
        kind: ev.kind,
        summary: ev.summary,
        outcome: ev.outcome.filter(|outcome| *outcome != "ok"),
        detail: ev.detail,
    }
}

pub(super) fn timeline(log: &ConnectionLogItem) -> Vec<TimelineEntry> {
    let mut list: Vec<_> = log
        .events
        .iter()
        .map(|ev| TimelineEntry {
            id: ev.id.clone(),
            timestamp: ev.timestamp,
            summary: ev.summary.clone(),
            detail: ev.detail.clone(),
            kind: ev.kind.clone(),
            outcome: None,
        })
        .collect();
    if let Some(id) = log.session_id.as_ref() {
        list.extend(
            crate::chrome::remote_desktop_pane::list_remote_desktop_audit_entries(Some(id))
                .into_iter()
                .map(|audit| TimelineEntry {
                    id: format!("ai-{}", audit.id),
                    timestamp: audit.timestamp_ms.min(i64::MAX as u64) as i64,
                    summary: audit.summary,
                    detail: audit.error.filter(|error| !error.is_empty()).or_else(|| {
                        (!audit.high_risk_chords.is_empty())
                            .then(|| audit.high_risk_chords.join(", "))
                    }),
                    kind: "ai_action".into(),
                    outcome: Some(audit.outcome.as_json_str()),
                }),
        );
    }
    list.sort_by_key(|entry| entry.timestamp);
    list
}
fn event_icon(kind: &str, ui: &UiTokens) -> AnyElement {
    let (icon, color): (IconName, Hsla) = match kind {
        "ai_action" => (IconName::Bot, rgb(0x22d3ee).into()),
        "connected" | "reconnected" => (IconName::Plug, rgb(0x10b981).into()),
        "disconnected" => (IconName::Unplug, ui.muted_foreground),
        "resized" => (IconName::Maximize2, rgb(0x0ea5e9).into()),
        "clipboard_upload" => (IconName::Upload, rgb(0x3b82f6).into()),
        "clipboard_download" => (IconName::Download, rgb(0x10b981).into()),
        "shared_folder_mounted" | "shared_folder_unmounted" => {
            (IconName::FolderOpen, rgb(0xf59e0b).into())
        }
        "screenshot" => (IconName::Camera, rgb(0x8b5cf6).into()),
        "recording_started" | "recording_stopped" => (IconName::Video, rgb(0xf43f5e).into()),
        "status" => (IconName::Clock, ui.muted_foreground),
        _ => (IconName::CircleAlert, ui.destructive),
    };
    Icon::new(icon)
        .size(px(12.))
        .text_color(color)
        .into_any_element()
}
pub(super) fn render<V: 'static>(
    ui: &UiTokens,
    state: &ConnectionLogsState,
    log: &ConnectionLogItem,
    events: Vec<TimelineEntry>,
    on: impl Fn(&mut V, ConnectionLogsAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let labels = netcatty_ui::i18n::Messages::current(cx);
    let playback = &state.playback;
    let clip = playback.clip(log);
    let meta = log.desktop.as_ref();
    let resolution = clip
        .and_then(|c| c.width.zip(c.height))
        .filter(|&(w, h)| w > 0 && h > 0)
        .or_else(|| meta.and_then(|m| m.resolution.as_ref().map(|r| (r.width, r.height))))
        .map(|(w, h)| format!("{w}×{h}"));
    let date = |time| netcatty_domain::session_log::display_date(time, labels.locale());
    let has_events = !events.is_empty();
    let event_count = events.len();
    let timeline_items: Rc<Vec<TimelineEventItem>> = Rc::new(
        events
            .into_iter()
            .map(|ev| timeline_item(ev, &log.clips))
            .collect(),
    );
    let weak_desktop = cx.entity().downgrade();
    let on_desktop = on.clone();
    let desktop_dispatch: DesktopDispatch = Rc::new(move |action, w, cx| {
        if let Some(view) = weak_desktop.upgrade() {
            let cb = on_desktop.clone();
            view.update(cx, |v, cx| cb(v, action, w, cx));
        }
    });
    let build_timeline = |bounded_max_h: Option<f32>| {
        let drawer = bounded_max_h.is_none();
        div()
            .id("log-desktop-events")
            .debug_selector(|| "log-desktop-events".into())
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .when(drawer, |s| s.bg(rgba(0x171717f2)).border_l_1().border_color(rgb(0x262626)))
            .when(!drawer, |s| s.rounded(px(16.)).border_1().border_color(ui.border.alpha(0.7)).bg(ui.card))
            .child(
                div()
                    .px(px(if drawer { 14. } else { 20. }))
                    .py(px(if drawer { 10. } else { 12. }))
                    .border_b_1()
                    .when(drawer, |s| s.text_color(rgb(0xe5e5e5)).border_color(rgb(0x262626)))
                    .when(!drawer, |s| s.text_color(ui.foreground).border_color(ui.border.alpha(0.6)).bg(ui.secondary.alpha(0.25)))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(if drawer { 6. } else { 8. }))
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(Icon::new(IconName::Clock).size(px(if drawer { 13. } else { 14. })).text_color(ui.primary))
                    .child(labels.text("logView.remoteDesktop.timeline"))
                    .child(div().flex_1())
                    .child(div().font_family("JetBrains Mono").text_size(px(11.))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(if drawer { rgb(0x737373).into() } else { ui.muted_foreground })
                        .child(event_count.to_string())),
            )
            .child(DesktopTimelineList {
                log_id: log.id.clone(),
                ui: *ui,
                events: timeline_items.clone(),
                dispatch: desktop_dispatch.clone(),
                bounded_max_h,
            })
    };
    let Some(clip) = clip else {
        let mut rows = vec![
            ("logView.remoteDesktop.host", log.hostname.clone()),
            (
                "logView.remoteDesktop.protocol",
                log.protocol_lower().to_uppercase(),
            ),
        ];
        if let Some(r) = resolution {
            rows.push(("logView.remoteDesktop.resolution", r));
        }
        if let Some(s) = meta.and_then(|m| m.security_label.clone()) {
            rows.push(("logView.remoteDesktop.security", s));
        }
        rows.push(("logView.remoteDesktop.started", date(log.start_time)));
        rows.push((
            "logView.remoteDesktop.ended",
            log.end_time
                .map(date)
                .unwrap_or_else(|| labels.text("logs.ongoing").to_string()),
        ));
        if let Some(end) = log.end_time.filter(|end| *end >= log.start_time) {
            let seconds = end.saturating_sub(log.start_time).saturating_add(500) / 1000;
            let duration = if seconds >= 3600 {
                format!(
                    "{}h {}m {}s",
                    seconds / 3600,
                    seconds / 60 % 60,
                    seconds % 60
                )
            } else if seconds >= 60 {
                format!("{}m {}s", seconds / 60, seconds % 60)
            } else {
                format!("{seconds}s")
            };
            rows.push(("logView.remoteDesktop.duration", duration));
        }
        if let Some(reason) = meta.and_then(|m| m.disconnect_reason.clone()) {
            rows.push(("logView.remoteDesktop.disconnectReason", reason));
        }
        return div()
            .id("log-desktop-summary")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(24.))
            .child(
                div()
                    .mx_auto()
                    .max_w(px(768.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .rounded(px(16.))
                    .border_1()
                    .border_color(ui.border)
                    .p(px(20.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(render_protocol_icon(log.protocol, 22., ui.primary))
                            .child(log.host_label.clone())
                            .child(log.protocol_lower().to_uppercase())
                            .when(meta.is_some_and(|m| m.tunneled == Some(true)), |e| {
                                e.child("SSH")
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(ui.muted_foreground)
                            .child(labels.text("logView.remoteDesktop.noRecordingSubtitle")),
                    )
                    .when_some(
                        playback.poster.as_ref().and_then(|(_, p)| p.clone()),
                        |e, p| {
                            e.child(
                                netcatty_ui::preview::file_preview(p)
                                    .debug_selector(|| "log-session-thumbnail".into())
                                    .w(px(320.))
                                    .h(px(180.))
                                    .object_fit(ObjectFit::Contain),
                            )
                        },
                    )
                    .child(
                        div()
                            .rounded(px(12.))
                            .bg(ui.secondary.alpha(0.35))
                            .p(px(16.))
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .children(rows.into_iter().map(|(k, v)| {
                                div()
                                    .flex()
                                    .justify_between()
                                    .gap(px(12.))
                                    .text_size(px(12.))
                                    .child(labels.text(k))
                                    .child(v)
                            })),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .child(labels.text("logView.remoteDesktop.recordingTip")),
                    )
                    .when(has_events, |e| e.child(build_timeline(Some(360.)))),
            )
            .into_any_element();
    };
    let button = |id: String, text: String, a: Action| {
        let cb = on.clone();
        div()
            .id(SharedString::from(id.clone()))
            .debug_selector(move || id.clone())
            .flex_shrink_0()
            .rounded(px(4.))
            .px(px(7.))
            .py(px(4.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(0x404040)))
            .on_click(cx.listener(move |v, _, w, cx| {
                cb(v, ConnectionLogsAction::Desktop(a.clone()), w, cx)
            }))
            .child(text)
    };
    let id = clip.id.clone();
    let duration = clip.duration_ms;
    let bounds = std::rc::Rc::new(std::cell::Cell::new(Bounds::default()));
    let measured = bounds.clone();
    let cb = on.clone();
    let key_on = on.clone();
    let key_clip = clip.id.clone();
    let position = playback.position;
    let full = playback.fullscreen;
    let player = div()
        .id("desktop-video-player")
        .when_some(playback.controls_focus.clone(), |e, focus| {
            e.track_focus(&focus)
                .tab_index(0)
                .on_mouse_down(MouseButton::Left, move |_, w, cx| w.focus(&focus, cx))
        })
        .on_key_down(cx.listener(move |v, ev: &KeyDownEvent, w, cx| {
            if ev.keystroke.modifiers.platform
                || ev.keystroke.modifiers.control
                || ev.keystroke.modifiers.alt
            {
                return;
            }
            let action = match ev.keystroke.key.as_str() {
                "space" | " " => Action::Play,
                "left" => Action::Seek(key_clip.clone(), position.saturating_sub(5000)),
                "right" => Action::Seek(
                    key_clip.clone(),
                    position.saturating_add(5000).min(duration),
                ),
                "m" => Action::Mute,
                "f" => Action::Fullscreen,
                "escape" if full => Action::Fullscreen,
                _ => return,
            };
            cx.stop_propagation();
            key_on(v, ConnectionLogsAction::Desktop(action), w, cx);
        }))
        .flex_1()
        .min_w_0()
        .min_h_0()
        .flex()
        .flex_col()
        .bg(rgb(0x0a0a0a))
        .text_color(rgb(0xe5e5e5))
        .text_size(px(12.))
        .child(
            div()
                .debug_selector(|| "log-recording-viewport".into())
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .when_some(playback.frame.clone(), |e, f| {
                    e.child(crate::chrome::desktop_frame::DesktopFrame::new(
                        "desktop-recording-frame",
                        f,
                        |image| {
                            image
                                .debug_selector(|| "log-recording-frame".into())
                                .size_full()
                                .object_fit(ObjectFit::Contain)
                        },
                    ))
                })
                .when(playback.frame.is_none(), |e| {
                    let (title, desc) = match &playback.status {
                        MediaStatus::Missing => (
                            "logView.recording.missingTitle",
                            Some(labels.text("logView.recording.missingDesc").to_owned()),
                        ),
                        MediaStatus::Error(err) => {
                            ("logView.recording.playbackErrorTitle", Some(err.clone()))
                        }
                        _ => ("logView.recording.loading", None),
                    };
                    e.when_some(
                        playback
                            .poster
                            .as_ref()
                            .and_then(|(_, p)| p.clone())
                            .filter(|_| {
                                matches!(playback.status, MediaStatus::Loading | MediaStatus::Idle)
                            }),
                        |e, path| {
                            e.child(
                                netcatty_ui::preview::file_preview(path)
                                    .max_w(px(320.))
                                    .max_h(px(240.))
                                    .object_fit(ObjectFit::Contain),
                            )
                        },
                    )
                    .child(labels.text(title))
                    .when_some(desc, |e, d| e.child(d))
                }),
        )
        .when(playback.frame.is_some(), |e| {
            e.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(12.))
                    .h(px(34.))
                    .child(button(
                        "log-recording-fullscreen".into(),
                        labels
                            .text(if full {
                                "remoteDesktop.toolbar.exitFullscreen"
                            } else {
                                "remoteDesktop.toolbar.fullscreen"
                            })
                            .to_string(),
                        Action::Fullscreen,
                    ))
                    .child(button(
                        "log-recording-play".into(),
                        if playback.playing { "Ⅱ" } else { "▶" }.into(),
                        Action::Play,
                    ))
                    .when(clip.has_audio, |e| {
                        e.child(button(
                            "log-recording-audio".into(),
                            if playback.muted { "🔇" } else { "🔊" }.into(),
                            Action::Mute,
                        ))
                    })
                    .child(format!(
                        "{} / {}",
                        format_recording_duration(playback.position),
                        format_recording_duration(duration)
                    ))
                    .child(
                        div()
                            .id("log-recording-seek")
                            .debug_selector(|| "log-recording-seek".into())
                            .relative()
                            .flex_1()
                            .h(px(12.))
                            .rounded(px(6.))
                            .bg(rgb(0x404040))
                            .cursor_pointer()
                            .on_click(cx.listener(move |v, event: &ClickEvent, w, cx| {
                                let b = bounds.get();
                                let x = f32::from(event.position().x - b.origin.x)
                                    / f32::from(b.size.width).max(1.);
                                cb(
                                    v,
                                    ConnectionLogsAction::Desktop(Action::Seek(
                                        id.clone(),
                                        (x.clamp(0., 1.) * duration as f32) as u64,
                                    )),
                                    w,
                                    cx,
                                )
                            }))
                            .child(
                                canvas(move |b, _, _| measured.set(b), |_, _, _, _| {})
                                    .absolute()
                                    .size_full(),
                            )
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(
                                        (playback.position as f32 / duration.max(1) as f32)
                                            .clamp(0., 1.),
                                    ))
                                    .bg(rgb(0xa3a3a3))
                                    .rounded(px(6.)),
                            ),
                    ),
            )
        })
        .when(!full && log.clips.len() > 1, |e| {
            let count = labels.format(
                "logs.recording.clipsCount",
                &[("count", &log.clips.len().to_string())],
            );
            e.child(recording::strip(ui, &log.clips, clip, count, desktop_dispatch.clone()))
        })
        .when(!full, |e| {
            e.child(recording::metadata(
                log,
                clip,
                resolution,
                labels.text("logView.recording.withAudio"),
            ))
        });
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .child(player)
        .when(!full && playback.timeline && has_events, |e| {
            e.child(
                build_timeline(None)
                    .w(px(320.))
                    .max_w(relative(0.45)),
            )
        })
        .into_any_element()
}

#[cfg(test)]
mod timeline_tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn timeline_chip_uses_exact_clip_offset_and_only_flags_failed_actions() {
        let clips = [("a", 1_000, 5_000), ("b", 5_100, 25_100)].map(|(id, start, end)| Clip {
            id: id.into(),
            started_at: start,
            ended_at: end,
            duration_ms: (end - start) as u64,
            bytes: 1,
            mime_type: "video/webm".into(),
            has_audio: false,
            has_thumbnail: None,
            width: None,
            height: None,
        });
        let item = |timestamp, outcome| timeline_item(TimelineEntry {
            id: "test".into(),
            timestamp,
            summary: "click".into(),
            detail: None,
            kind: "ai_action".into(),
            outcome: Some(outcome),
        }, &clips);
        let near_boundary = item(5_150, "ok");
        assert!(matches!(near_boundary.action, Some(Action::SeekEvent(id, 50)) if id == "b"));
        assert_eq!(near_boundary.time_label, "00:00");
        assert_eq!(near_boundary.outcome, None);
        let later = item(19_620, "blocked");
        assert_eq!(later.time_label, "00:15");
        assert!(matches!(later.action, Some(Action::SeekEvent(id, 14_520)) if id == "b"));
        assert_eq!(later.outcome, Some("blocked"));
        let outside = item(26_101, "ok");
        assert!(outside.action.is_none());
        assert_eq!(outside.time_label, chrono::DateTime::from_timestamp_millis(26_101)
            .unwrap().with_timezone(&chrono::Local).format("%H:%M:%S").to_string());
    }
}

#[cfg(all(test, target_os = "macos", feature = "ui-tests"))]
mod timeline_window_tests;
