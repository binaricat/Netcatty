//! Store the literal row count, including zero, separately from the engine limit.
use super::SettingsWindowView;
use crate::theme::NetcattyTokens;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

pub(super) fn field(
    initial: u32,
    subscriptions: &mut Vec<Subscription>,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> Entity<InputState> {
    let field = cx.new(|cx| {
        let mut input = InputState::new(window, cx).validate(|text, _| {
            text.is_empty()
                || (text.bytes().all(|b| b.is_ascii_digit())
                    && text.parse::<u32>().is_ok_and(|n| n <= 100_000))
        });
        input.set_value(initial.to_string(), window, cx);
        input
    });
    subscriptions.push(cx.subscribe_in(
        &field,
        window,
        |view, field, event, window, cx| match event {
            InputEvent::Change => {
                let value = field.read(cx).value();
                if let Ok(n @ 0..=100_000) = value.parse::<u32>() {
                    if n != view.state.terminal_scrollback {
                        view.state.terminal_scrollback = n;
                        view.persist_settings(cx);
                    }
                }
            }
            InputEvent::Blur | InputEvent::PressEnter { .. } => commit(view, window, cx),
            _ => {}
        },
    ));
    field
}

// Publishing on each keystroke would permanently discard history on the "5"
// while a user types "5000". Resize running panes only on commit.
fn commit(
    view: &mut SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    let text = view.state.terminal_scrollback.to_string();
    if view.scrollback_field.read(cx).value().as_str() != text {
        view.scrollback_field
            .update(cx, |input, cx| input.set_value(text, window, cx));
    }
    if let Some(rt) = &view.settings_runtime {
        netcatty_terminal::input::ScrollPreferences::from(&rt.settings().terminal_settings)
            .publish(cx);
    }
}

#[derive(Clone, Copy)]
pub(super) enum TerminalNumber {
    Scrollback,
    StartupDelay,
}

pub(super) fn number_card(
    view: &SettingsWindowView,
    tokens: &NetcattyTokens,
    kind: TerminalNumber,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let messages = netcatty_ui::i18n::Messages::current(cx);
    let (anchor, selector, desc, label, max, field) = match kind {
        TerminalNumber::Scrollback => (
            "terminal-scrollback-rows",
            "term-scrollback",
            "settings.terminal.scrollback.desc",
            "settings.terminal.scrollback.rows",
            100_000,
            &view.scrollback_field,
        ),
        TerminalNumber::StartupDelay => (
            "terminal-startup-command-delay",
            "term-startup-delay",
            "settings.terminal.startupCommandDelay.desc",
            "settings.terminal.startupCommandDelay.label",
            10_000,
            &view.startup_delay_field,
        ),
    };
    let label = messages.text(label);
    let focus = field.focus_handle(cx);
    let control = div()
        .id(selector)
        .debug_selector(move || selector.into())
        .w_full()
        .when(matches!(kind, TerminalNumber::Scrollback), |el| {
            el.on_mouse_down_out(cx.listener(|v, _, w, cx| {
                if v.scrollback_field.focus_handle(cx).is_focused(w) {
                    commit(v, w, cx);
                }
            }))
        });
    let control = super::terminal_limits::number_input(
        control, selector, field, tokens, label, (0, max, 1),
    );
    let card = div()
        .id(anchor)
        .flex()
        .flex_col()
        .flex_none()
        .rounded(px(10.))
        .border_1()
        .border_color(tokens.border)
        .bg(tokens.card)
        .p(px(16.))
        .child(
            div()
                .text_size(px(14.))
                .line_height(px(20.))
                .whitespace_normal()
                .text_color(tokens.muted_foreground)
                .mb(px(12.))
                .child(messages.text(desc)),
        )
        .child(
            div()
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .line_height(px(20.))
                .mb(px(4.))
                .child(label),
        )
        .child(control);
    super::keyboard::settings_anchor(card, anchor, focus, view, tokens, cx)
}
