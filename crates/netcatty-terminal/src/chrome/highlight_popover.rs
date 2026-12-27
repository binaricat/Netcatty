use super::*;
use gpui_kit::{
    component::{
        color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState},
        Sizable,
    },
    AppContext as _, MouseButton, Subscription,
};

struct RuleColor {
    picker: Entity<ColorPickerState>,
    committed: Hsla,
    _subscription: Subscription,
}

fn swatch(
    id: Option<String>,
    color: Hsla,
    label: String,
    on_action: impl Fn(TerminalChromeAction, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let key = SharedString::from(format!("host-highlight-color-{id:?}"));
    render_keyword_color_picker(key, color, label, move |hex, w, cx| {
        let action = match &id {
            Some(id) => TerminalChromeAction::ChangeHighlightColor(id.clone(), hex),
            None => TerminalChromeAction::SelectHighlightColor(hex),
        };
        on_action(action, w, cx);
    }, window, cx)
}

/// Shared between the host toolbar and global settings. Key by rule ID so
/// deleting or restoring a sibling cannot redirect an open color picker.
pub fn render_keyword_color_picker(
    key: SharedString,
    color: Hsla,
    label: String,
    on_change: impl Fn(String, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let state = window.use_keyed_state(key, cx, |w, cx| {
        let picker = cx.new(|cx| ColorPickerState::new(w, cx).default_value(color));
        let subscription =
            cx.subscribe_in(&picker, w, move |s: &mut RuleColor, _, event, w, cx| {
                if let ColorPickerEvent::Change(Some(value)) = event {
                    let rgb = value.to_rgb();
                    let channel = |n: f32| (n.clamp(0., 1.) * 255.).round() as u8;
                    let hex = format!(
                        "#{:02x}{:02x}{:02x}",
                        channel(rgb.r),
                        channel(rgb.g),
                        channel(rgb.b)
                    );
                    s.committed = *value;
                    on_change(hex, w, cx);
                }
            });
        RuleColor {
            picker,
            committed: color,
            _subscription: subscription,
        }
    });
    if state.read(cx).committed != color {
        state.update(cx, |s, cx| {
            s.committed = color;
            s.picker.update(cx, |p, cx| p.set_value(color, window, cx));
        });
    }
    ColorPicker::new(&state.read(cx).picker)
        .small()
        .accessibility_label(label)
}

fn field(input: &Entity<InputState>, colors: &TerminalChromeColors, invalid: bool) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .h(px(28.))
        .px(px(8.))
        .rounded(px(6.))
        .border_1()
        .border_color(if invalid {
            colors.status_disconnected
        } else {
            colors.border
        })
        .bg(colors.surface_bg)
        .flex()
        .items_center()
        .text_size(px(12.))
        .text_color(colors.surface_fg)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(Input::new(input).small().appearance(false)),
        )
}

#[allow(clippy::too_many_arguments)]
pub fn render_keyword_highlight_popover<F>(
    enabled: bool,
    rules: &[KeywordHighlightRule],
    label_input: &Entity<InputState>,
    pattern_input: &Entity<InputState>,
    selected_color: &str,
    error_msg: Option<&str>,
    colors: &TerminalChromeColors,
    on_action: F,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement
where
    F: Fn(TerminalChromeAction, &mut Window, &mut App) + Clone + 'static,
{
    let labels = netcatty_ui::i18n::Messages::current(cx);
    let status = |active: bool| {
        labels.text(if active {
            "common.enabled"
        } else {
            "common.disabled"
        })
    };
    let hover_bg = colors.toolbar_btn_hover;
    let danger = colors.status_disconnected;
    let mut list = div()
        .id("host-highlight-list")
        .flex()
        .flex_col()
        .gap(px(6.))
        .p(px(8.))
        .max_h(px(256.))
        .min_h_0()
        .overflow_y_scroll()
        .on_scroll(|_, _, cx| cx.stop_propagation());
    if rules.is_empty() {
        list = list.child(
            div()
                .px(px(8.))
                .py(px(16.))
                .text_size(px(12.))
                .text_center()
                .italic()
                .text_color(colors.muted_fg)
                .child(labels.text("terminal.toolbar.hostHighlight.noRules")),
        );
    }
    for rule in rules {
        let group = SharedString::from(format!("host-highlight-row-{}", rule.id));
        let color = parse_hex_hsla(&rule.color).unwrap_or(colors.accent);
        let on_toggle = on_action.clone();
        let on_delete = on_action.clone();
        let toggle_id = rule.id.clone();
        let delete_id = rule.id.clone();
        let hint = status(rule.enabled);
        let picker = swatch(
            Some(rule.id.clone()),
            color,
            format!(
                "{} {}",
                labels.text("terminal.toolbar.hostHighlight.changeColor"),
                rule.label
            ),
            on_action.clone(),
            window,
            cx,
        );
        list = list.child(
            div()
                .id(group.clone())
                .group(group.clone())
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(8.))
                .px(px(8.))
                .py(px(6.))
                .rounded(px(6.))
                .hover(move |s| s.bg(hover_bg))
                .child(
                    div()
                        .id("toggle")
                        .size(px(12.))
                        .flex_shrink_0()
                        .border_1()
                        .rounded(px(2.))
                        .border_color(if rule.enabled {
                            colors.accent
                        } else {
                            colors.muted_fg.opacity(0.5)
                        })
                        .when(rule.enabled, |d| d.bg(colors.accent))
                        .cursor_pointer()
                        .tooltip(move |w, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(hint).build(w, cx)
                        })
                        .on_click(move |_, w, cx| {
                            cx.stop_propagation();
                            on_toggle(
                                TerminalChromeAction::ToggleHighlightRule(toggle_id.clone()),
                                w,
                                cx,
                            );
                        }),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .font_weight(FontWeight::MEDIUM)
                                .truncate()
                                .text_color(if rule.enabled {
                                    color
                                } else {
                                    colors.surface_fg
                                })
                                .child(rule.label.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(10.))
                                .line_height(px(15.))
                                .font_family("monospace")
                                .text_color(colors.muted_fg)
                                .truncate()
                                .child(rule.patterns.join(", ")),
                        ),
                )
                .child(div().w(px(24.)).flex_shrink_0().child(picker))
                .child(
                    div()
                        .id("delete")
                        .size(px(20.))
                        .flex_shrink_0()
                        .rounded(px(4.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .opacity(0.)
                        .group_hover(group, |s| s.opacity(1.))
                        .text_color(danger)
                        .cursor_pointer()
                        .hover(move |s| s.bg(danger.opacity(0.1)))
                        .on_click(move |_, w, cx| {
                            cx.stop_propagation();
                            on_delete(
                                TerminalChromeAction::DeleteHighlightRule(delete_id.clone()),
                                w,
                                cx,
                            );
                        })
                        .child(Icon::new(IconName::Trash).size(px(10.))),
                ),
        );
    }

    let on_toggle = on_action.clone();
    let on_add = on_action.clone();
    let on_reset = on_action.clone();
    let on_esc = on_action.clone();
    let ready = !crate::engine::trim_highlight_field(&label_input.read(cx).value()).is_empty()
        && !crate::engine::trim_highlight_field(&pattern_input.read(cx).value()).is_empty();
    let new_color = swatch(
        None,
        parse_hex_hsla(selected_color).unwrap_or(colors.accent),
        labels
            .text("terminal.toolbar.hostHighlight.selectColor")
            .to_string(),
        on_action.clone(),
        window,
        cx,
    );
    let header = div()
        .px(px(12.))
        .py(px(8.))
        .border_b_1()
        .border_color(colors.border)
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .text_size(px(12.))
        .text_color(colors.muted_fg)
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .child(
                    labels
                        .text("terminal.toolbar.hostHighlight.title")
                        .to_uppercase(),
                ),
        )
        .child(
            div()
                .id("host-highlight-enabled")
                .debug_selector(|| "host-highlight-enabled".into())
                .flex()
                .items_center()
                .flex_shrink_0()
                .gap(px(8.))
                .cursor_pointer()
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    on_toggle(TerminalChromeAction::ToggleHighlightEnabled, w, cx);
                })
                .child(status(enabled))
                .child(
                    div()
                        .w(px(36.))
                        .h(px(20.))
                        .p(px(2.))
                        .rounded_full()
                        .bg(if enabled {
                            colors.accent
                        } else {
                            colors.muted_fg.opacity(0.3)
                        })
                        .flex()
                        .items_center()
                        .child(
                            div()
                                .ml(px(if enabled { 16. } else { 0. }))
                                .size(px(16.))
                                .rounded_full()
                                .bg(white())
                                .shadow_sm(),
                        ),
                ),
        );
    let form = div()
        .p(px(8.))
        .border_t_1()
        .border_color(colors.border)
        .flex()
        .flex_shrink_0()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(colors.muted_fg)
                .child(labels.text("terminal.toolbar.hostHighlight.addRule")),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(field(label_input, colors, false).debug_selector(|| "host-highlight-name".into()))
                .child(div().size(px(28.)).flex_shrink_0().child(new_color)),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(field(pattern_input, colors, error_msg.is_some()).debug_selector(|| "host-highlight-pattern".into()))
                .child(
                    div()
                        .id("host-highlight-add")
                        .role(gpui_kit::Role::Button)
                        .aria_label(labels.text("terminal.toolbar.hostHighlight.addRule"))
                        .debug_selector(|| "host-highlight-add".into())
                        .size(px(28.))
                        .flex_shrink_0()
                        .rounded(px(6.))
                        .bg(hover_bg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(colors.surface_fg)
                        .when(!ready, |d| d.opacity(0.5))
                        .when(ready, |d| {
                            d.focusable().tab_stop(true).cursor_pointer().on_click(move |_, w, cx| {
                                cx.stop_propagation();
                                on_add(TerminalChromeAction::AddHighlightRule, w, cx);
                            })
                        })
                        .child(Icon::new(IconName::Plus).size(px(12.)))
                        .a11y_disabled(!ready),
                ),
        )
        .when_some(error_msg, |d, msg| {
            d.child(
                div()
                    .text_size(px(10.))
                    .text_color(danger)
                    .child(msg.to_owned()),
            )
        });
    let card = div()
        .absolute()
        .top(px(36.))
        .right(px(10.))
        .w(px(320.))
        .max_h(window.viewport_size().height - px(48.))
        .rounded(px(10.))
        .border_1()
        .border_color(colors.border)
        .bg(colors.side_panel_bg)
        .shadow_lg()
        .flex()
        .flex_col()
        .overflow_hidden()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_key_down(move |ev, w, cx| {
            if ev.keystroke.key.eq_ignore_ascii_case("escape") {
                cx.stop_propagation();
                on_esc(TerminalChromeAction::ToggleHighlightPopover, w, cx);
            }
        })
        .child(header)
        .child(list)
        .child(form)
        .when(!rules.is_empty(), |d| {
            d.child(
                div()
                    .p(px(8.))
                    .border_t_1()
                    .border_color(colors.border)
                    .flex()
                    .flex_shrink_0()
                    .justify_end()
                    .child(
                        div()
                            .id("host-highlight-clear")
                            .debug_selector(|| "host-highlight-clear".into())
                            .h(px(24.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .text_size(px(12.))
                            .text_color(colors.muted_fg)
                            .cursor_pointer()
                            .hover(move |s| s.text_color(danger))
                            .on_click(move |_, w, cx| {
                                cx.stop_propagation();
                                on_reset(TerminalChromeAction::ResetHighlightRules, w, cx);
                            })
                            .child(Icon::new(IconName::RotateCcw).size(px(10.)))
                            .child(labels.text("terminal.toolbar.hostHighlight.clearAll")),
                    ),
            )
        });
    deferred(
        div()
            .absolute()
            .inset_0()
            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                cx.stop_propagation();
                on_action(TerminalChromeAction::ToggleHighlightPopover, w, cx);
            })
            .child(card),
    )
    .with_priority(10)
    .into_any_element()
}
