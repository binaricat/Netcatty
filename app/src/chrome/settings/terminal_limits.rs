//! Native suspension keeps the terminal model alive. Replay and WASM apply
//! only to Electron clients sharing these preferences.
use super::{
    SettingsRuntime, SettingsState, SettingsWindowView as View,
    keyboard::{Row, settings_anchor},
    sections::setting_row,
};
use crate::{theme::NetcattyTokens, ui_bridge::to_ui_tokens};
use gpui_kit::{
    component::input::{InputEvent, InputState},
    prelude::FluentBuilder,
    *,
};
use netcatty_forms::NcInput;
use serde_json::Value;

const REPLAY: &str = "hibernateReplayChunkBytes";
const WASM: &str = "hibernatePreferWasmSerialize";

fn replay(rt: Option<&SettingsRuntime>) -> u32 {
    rt.and_then(|r| r.settings().terminal_settings.extras.get(REPLAY)?.as_u64())
        .filter(|n| (4096..=65536).contains(n))
        .unwrap_or(16384) as u32
}
pub(super) fn wasm(view: &View) -> bool {
    view.settings_runtime
        .as_ref()
        .and_then(|rt| rt.settings().terminal_settings.extras.get(WASM)?.as_bool())
        .unwrap_or(false)
}
fn save_extra(view: &mut View, key: &str, value: Value, cx: &mut Context<View>) {
    if let Some(rt) = view.settings_runtime.as_mut() {
        if let Err(error) = rt.update_settings(|s| {
            s.terminal_settings.extras.insert(key.into(), value);
        }) {
            crate::chrome::overlays::toast_error(error.to_string(), None);
        }
    }
    cx.notify();
}
pub(super) fn set_wasm(view: &mut View, value: bool, cx: &mut Context<View>) {
    save_extra(view, WASM, value.into(), cx);
}
#[derive(Clone, Copy)]
enum Number {
    Delay,
    Keep,
    Replay,
    Cache,
    Megapixels,
    Sequence,
    Stats,
    Process,
    Tmux,
    DockerList,
    DockerStats,
}
impl Number {
    fn manager_index(self) -> usize {
        self as usize - Self::Process as usize
    }
    fn limits(self) -> (u32, u32, u32) {
        match self {
            Self::Stats => (5, 300, 1),
            Self::Process | Self::Tmux | Self::DockerList | Self::DockerStats => {
                let (min, max) = super::TerminalPanelPreferences::bounds(self.manager_index());
                (min, max, 1)
            }
            Self::Delay => (5, 600, 1),
            Self::Keep => (0, 12, 1),
            Self::Cache => (8, 512, 1),
            Self::Megapixels | Self::Sequence => (1, 64, 1),
            Self::Replay => (4096, 65536, 1024),
        }
    }
    fn value(self, state: &SettingsState, rt: Option<&SettingsRuntime>) -> u32 {
        match self {
            Self::Stats => state.terminal_server_stats_refresh_interval,
            Self::Process | Self::Tmux | Self::DockerList | Self::DockerStats => {
                state.terminal_panel.refresh_secs[self.manager_index()]
            }
            Self::Delay => state.hibernate_hidden_tabs_delay_sec,
            Self::Keep => state.hibernate_keep_renderer_count,
            Self::Replay => replay(rt),
            Self::Cache => state.terminal_inline_images.cache_mb as u32,
            Self::Megapixels => state.terminal_inline_images.megapixels as u32,
            Self::Sequence => state.terminal_inline_images.sequence_mb as u32,
        }
    }
    fn row(self, view: &View, tokens: &NetcattyTokens, cx: &mut Context<View>) -> AnyElement {
        let messages = netcatty_ui::i18n::Messages::current(cx);
        let (anchor, id, key, desc) = match self {
            Self::Stats => (
                "terminal-server-stats-refresh-interval",
                "term-server-stats-interval",
                "settings.terminal.serverStats.refreshInterval",
                "settings.terminal.serverStats.refreshInterval.desc",
            ),
            Self::Process => (
                "terminal-system-manager-process-refresh-interval",
                "term-system-process",
                "settings.terminal.systemManager.processRefreshInterval",
                "settings.terminal.systemManager.processRefreshInterval.desc",
            ),
            Self::Tmux => (
                "terminal-system-manager-tmux-refresh-interval",
                "term-system-tmux",
                "settings.terminal.systemManager.tmuxRefreshInterval",
                "settings.terminal.systemManager.tmuxRefreshInterval.desc",
            ),
            Self::DockerList => (
                "terminal-system-manager-docker-list-refresh-interval",
                "term-system-docker-list",
                "settings.terminal.systemManager.dockerListRefreshInterval",
                "settings.terminal.systemManager.dockerListRefreshInterval.desc",
            ),
            Self::DockerStats => (
                "terminal-system-manager-docker-stats-refresh-interval",
                "term-system-docker-stats",
                "settings.terminal.systemManager.dockerStatsRefreshInterval",
                "settings.terminal.systemManager.dockerStatsRefreshInterval.desc",
            ),
            Self::Cache => (
                "terminal-inline-images-storage-limit",
                "term-image-cache_mb",
                "settings.terminal.inlineImages.storageLimit",
                "settings.terminal.inlineImages.storageLimit.desc",
            ),
            Self::Megapixels => (
                "terminal-inline-images-max-megapixels",
                "term-image-megapixels",
                "settings.terminal.inlineImages.maxMegapixels",
                "settings.terminal.inlineImages.maxMegapixels.desc",
            ),
            Self::Sequence => (
                "terminal-inline-images-sequence-limit",
                "term-image-sequence_mb",
                "settings.terminal.inlineImages.sequenceLimit",
                "settings.terminal.inlineImages.sequenceLimit.desc",
            ),
            Self::Delay => (
                "terminal-hibernate-hidden-tabs-delay",
                "term-hibernate-delay",
                "settings.terminal.rendering.hibernateHiddenTabsDelay",
                "settings.terminal.rendering.hibernateHiddenTabsDelay.desc",
            ),
            Self::Keep => (
                "terminal-hibernate-keep-renderer-count",
                "term-hibernate-keep",
                "settings.terminal.rendering.hibernateKeepRendererCount",
                "settings.terminal.rendering.hibernateKeepRendererCount.desc",
            ),
            Self::Replay => (
                "terminal-hibernate-replay-chunk-bytes",
                "term-hibernate-replay",
                "settings.terminal.rendering.hibernateReplayChunkBytes",
                "settings.terminal.rendering.hibernateReplayChunkBytes.desc",
            ),
        };
        let field = &view.terminal_limit_fields[self as usize];
        let label = messages.text(key);
        let (min, max, step) = self.limits();
        let input = number_input(
            div().id(id).debug_selector(move || id.into()),
            id,
            field,
            tokens,
            label,
            (min, max, step),
        )
        .w(px(if matches!(self, Self::Replay) {
            112.
        } else {
            80.
        }));
        let unit = match self {
            Self::Delay
            | Self::Stats
            | Self::Process
            | Self::Tmux
            | Self::DockerList
            | Self::DockerStats => Some("settings.terminal.serverStats.seconds"),
            Self::Cache | Self::Sequence => Some("settings.terminal.inlineImages.unit.mb"),
            Self::Megapixels => Some("settings.terminal.inlineImages.unit.megapixels"),
            _ => None,
        };
        let control = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(input)
            .when_some(unit, |el, key| {
                el.text_size(px(14.))
                    .text_color(tokens.muted_foreground)
                    .child(messages.text(key))
            });
        let title = label.to_owned();
        let row = setting_row(tokens, title, Some(messages.text(desc)), control);
        settings_anchor(
            div().id(anchor).child(row),
            anchor,
            field.focus_handle(cx),
            view,
            tokens,
            cx,
        )
    }
}
pub(super) fn fields(
    state: &SettingsState,
    rt: Option<&SettingsRuntime>,
    subs: &mut Vec<Subscription>,
    window: &mut Window,
    cx: &mut Context<View>,
) -> [Entity<InputState>; 11] {
    [
        Number::Delay,
        Number::Keep,
        Number::Replay,
        Number::Cache,
        Number::Megapixels,
        Number::Sequence,
        Number::Stats,
        Number::Process,
        Number::Tmux,
        Number::DockerList,
        Number::DockerStats,
    ]
    .map(|kind| {
        let (min, max, _) = kind.limits();
        let initial = kind.value(state, rt);
        let field = cx.new(|cx| {
            let mut input = InputState::new(window, cx).validate(move |s, _| {
                s.is_empty()
                    || s.bytes().all(|b| b.is_ascii_digit())
                        && s.parse::<u32>().is_ok_and(|n| n <= max)
            });
            input.set_value(initial.to_string(), window, cx);
            input
        });
        subs.push(
            cx.subscribe_in(&field, window, move |view, input, event, window, cx| {
                let saved = kind.value(&view.state, view.settings_runtime.as_ref());
                let text = input.read(cx).value();
                match event {
                    InputEvent::Change => {
                        let Ok(n) = text.parse::<u32>() else { return };
                        if n == saved || !(min..=max).contains(&n) {
                            return;
                        }
                        match kind {
                            Number::Stats => view.state.terminal_server_stats_refresh_interval = n,
                            Number::Process
                            | Number::Tmux
                            | Number::DockerList
                            | Number::DockerStats => {
                                view.state.terminal_panel.refresh_secs[kind.manager_index()] = n
                            }
                            Number::Delay => view.state.hibernate_hidden_tabs_delay_sec = n,
                            Number::Keep => view.state.hibernate_keep_renderer_count = n,
                            Number::Cache => {
                                view.state.terminal_inline_images.cache_mb = n as usize
                            }
                            Number::Megapixels => {
                                view.state.terminal_inline_images.megapixels = n as usize
                            }
                            Number::Sequence => {
                                view.state.terminal_inline_images.sequence_mb = n as usize
                            }
                            Number::Replay => return save_extra(view, REPLAY, n.into(), cx),
                        }
                        view.save_terminal_input_preferences(cx);
                    }
                    InputEvent::Blur | InputEvent::PressEnter { .. }
                        if text.as_str() != saved.to_string() =>
                    {
                        input.update(cx, |i, cx| i.set_value(saved.to_string(), window, cx));
                    }
                    _ => {}
                }
            }),
        );
        field
    })
}
pub(super) fn stats_row(
    view: &View,
    tokens: &NetcattyTokens,
    cx: &mut Context<View>,
) -> AnyElement {
    Number::Stats.row(view, tokens, cx)
}
pub(super) fn manager_rows(
    view: &View,
    tokens: &NetcattyTokens,
    cx: &mut Context<View>,
) -> Vec<AnyElement> {
    [
        Number::Process,
        Number::Tmux,
        Number::DockerList,
        Number::DockerStats,
    ]
    .into_iter()
    .map(|n| n.row(view, tokens, cx))
    .collect()
}
pub(super) fn image_rows(
    view: &View,
    tokens: &NetcattyTokens,
    cx: &mut Context<View>,
) -> [AnyElement; 3] {
    [Number::Cache, Number::Megapixels, Number::Sequence].map(|k| k.row(view, tokens, cx))
}
pub(super) fn rows(
    view: &View,
    tokens: &NetcattyTokens,
    cx: &mut Context<View>,
) -> [AnyElement; 5] {
    [
        Number::Delay.row(view, tokens, cx),
        Row::HibernateSkipAltScreen.render(view, tokens, cx),
        Number::Keep.row(view, tokens, cx),
        Number::Replay.row(view, tokens, cx),
        Row::HibernateWasm.render(view, tokens, cx),
    ]
}
// Pointer, hold-to-repeat and keyboard paths all use the same bounds and
// align the next change to the step even when the typed number is off-grid.
#[derive(IntoElement)]
struct Arrows {
    id: &'static str,
    tokens: netcatty_ui::prelude::UiTokens,
    input: Entity<InputState>,
    limits: Option<(u32, u32, u32)>,
}

fn change(
    input: &Entity<InputState>,
    (min, max, step): (u32, u32, u32),
    up: bool,
    w: &mut Window,
    cx: &mut App,
) {
    let n = input.read(cx).value().parse::<u32>().unwrap_or(0);
    let remainder = n % step;
    let next = if up {
        n.saturating_add(step - remainder)
    } else {
        n.saturating_sub(if remainder == 0 { step } else { remainder })
    }
    .clamp(min, max);
    input.update(cx, |field, cx| field.replace_all(next.to_string(), w, cx));
}

impl RenderOnce for Arrows {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let input = self.input;
        let limits = self.limits;
        super::number_stepper::buttons(
            self.id,
            &self.tokens,
            input.focus_handle(cx),
            w,
            cx,
            move |up, w, cx| {
                input.focus_handle(cx).focus(w, cx);
                if let Some(limits) = limits {
                    change(&input, limits, up, w, cx);
                } else {
                    change_reconnect(&input, up, w, cx);
                }
            },
        )
    }
}

pub(super) fn number_input(
    wrapper: Stateful<Div>,
    id: &'static str,
    input: &Entity<InputState>,
    tokens: &NetcattyTokens,
    label: &'static str,
    limits: (u32, u32, u32),
) -> Stateful<Div> {
    let tokens = to_ui_tokens(tokens);
    let control = NcInput::new(input, &tokens)
        .size(netcatty_forms::NcInputSize::HostField)
        .aria_label(label)
        .trailing(Arrows {
            id,
            tokens,
            input: input.clone(),
            limits: Some(limits),
        });
    let input = input.clone();
    wrapper.group(id).child(control).capture_key_down(
        move |e: &KeyDownEvent, w: &mut Window, cx: &mut App| {
            if !input.focus_handle(cx).is_focused(w) {
                return;
            }
            let up = match e.keystroke.key.as_str() {
                "up" => true,
                "down" => false,
                _ => return,
            };
            change(&input, limits, up, w, cx);
            w.prevent_default();
            cx.stop_propagation();
        },
    )
}

// SSH retry accepts fractional drafts and commits only on Enter or blur.
pub(super) fn change_reconnect(input: &Entity<InputState>, up: bool, w: &mut Window, cx: &mut App) {
    let value = input.read(cx).value().parse::<f64>().unwrap_or(5.);
    let next = if up {
        value.floor() + 1.
    } else {
        value.ceil() - 1.
    };
    let seconds = netcatty_domain::models::normalize_ssh_reconnect_interval(Some(next));
    input.update(cx, |field, cx| field.set_value(seconds.to_string(), w, cx));
}
pub(super) fn reconnect_input(
    id: &'static str,
    view: &View,
    tokens: &NetcattyTokens,
    label: &'static str,
) -> NcInput {
    let tokens = to_ui_tokens(tokens);
    let input = &view.reconnect_interval_field;
    let field = NcInput::new(input, &tokens)
        .size(netcatty_forms::NcInputSize::HostField)
        .aria_label(label);
    if view.state.terminal_auto_reconnect {
        field.trailing(Arrows {
            id,
            tokens,
            input: input.clone(),
            limits: None,
        })
    } else {
        field.disabled(true)
    }
}
