use super::*;
use gpui_kit::component::{
    color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState},
    input::{Input, InputEvent, InputState},
    Sizable,
};

type Dispatch = Rc<dyn Fn(CustomThemeModalAction, &mut Window, &mut App)>;

struct NameField {
    input: Entity<InputState>,
    _sub: Subscription,
}
pub(super) fn name(
    theme: &DomainTerminalTheme,
    action: Dispatch,
    ui: &netcatty_ui::tokens::UiTokens,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let messages = netcatty_ui::i18n::Messages::current(cx);
    let placeholder = messages.text("terminal.customTheme.namePlaceholder");
    let model = window.use_keyed_state(
        SharedString::from(format!("custom-theme-name-{}", theme.id)),
        cx,
        |w, cx| {
            let input = cx.new(|cx| {
                let mut input = InputState::new(w, cx).placeholder(placeholder);
                input.set_value(theme.name.clone(), w, cx);
                input
            });
            let sub = cx.subscribe_in(&input, w, move |_: &mut NameField, input, event, w, cx| {
                if matches!(event, InputEvent::Change) {
                    action(
                        CustomThemeModalAction::UpdateName(input.read(cx).value().into()),
                        w,
                        cx,
                    )
                }
            });
            NameField { input, _sub: sub }
        },
    );
    div()
        .debug_selector(|| "custom-theme-name".into())
        .w_full()
        .h(px(30.))
        .flex_shrink_0()
        .child(
            Input::new(&model.read(cx).input)
                .aria_label(messages.text("terminal.customTheme.name"))
                .appearance(false)
                .w_full()
                .h(px(30.))
                .px(px(8.))
                .py(px(6.))
                .rounded(px(4.))
                .border_1()
                .border_color(ui.border)
                .bg(ui.background)
                .text_color(ui.foreground)
                .text_size(px(12.)),
        )
        .into_any_element()
}
struct ColorField {
    input: Entity<InputState>,
    picker: Entity<ColorPickerState>,
    committed: String,
    _subscriptions: Vec<Subscription>,
}
pub(super) fn color(
    theme: &DomainTerminalTheme,
    field: ThemeColorField,
    disabled: bool,
    action: Dispatch,
    ui: &netcatty_ui::tokens::UiTokens,
    w: &mut Window,
    cx: &mut App,
) -> (AnyElement, AnyElement) {
    editable_color(
        format!("custom-theme-color-{}-{field:?}", theme.id),
        format!("custom-swatch-{field:?}"),
        format!("custom-hex-{field:?}"),
        field.localized_label(netcatty_ui::i18n::Messages::current(cx)),
        field.read_from(theme),
        disabled,
        NcInputSize::Xs,
        normalize_hex_color_input,
        Rc::new(move |hex, w, cx| action(CustomThemeModalAction::PickColor(field, hex), w, cx)),
        ui,
        w,
        cx,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn editable_color(
    key: String,
    swatch_id: String,
    hex_id: String,
    label: &'static str,
    value: String,
    disabled: bool,
    size: NcInputSize,
    normalize: fn(&str) -> Option<String>,
    action: Rc<dyn Fn(String, &mut Window, &mut App)>,
    ui: &netcatty_ui::tokens::UiTokens,
    w: &mut Window,
    cx: &mut App,
) -> (AnyElement, AnyElement) {
    let color = parse_hex_hsla(&value).unwrap_or(ui.foreground);
    let model = w.use_keyed_state(SharedString::from(key), cx, |w, cx| {
        let input = cx.new(|cx| {
            static HEX: std::sync::LazyLock<regex::Regex> =
                std::sync::LazyLock::new(|| regex::Regex::new("^#[0-9a-fA-F]{0,6}$").unwrap());
            let mut input = InputState::new(w, cx).pattern(HEX.clone());
            input.set_value(value.clone(), w, cx);
            input
        });
        let picker = cx.new(|cx| ColorPickerState::new(w, cx).default_value(color));
        let on_text = action.clone();
        let text = cx.subscribe_in(&input, w, move |s: &mut ColorField, input, event, w, cx| {
            let text = input.read(cx).value().to_string();
            match event {
                InputEvent::Change => {
                    if let Some(hex) = normalize(&text) {
                        if s.committed != hex {
                            s.committed = hex.clone();
                            if let Some(color) = parse_hex_hsla(&hex) {
                                s.picker.update(cx, |p, cx| p.set_value(color, w, cx));
                            }
                            on_text(hex, w, cx);
                        }
                    }
                }
                InputEvent::Blur if text != s.committed => {
                    input.update(cx, |i, cx| i.set_value(s.committed.clone(), w, cx));
                }
                _ => {}
            }
        });
        let chosen = cx.subscribe_in(&picker, w, move |s: &mut ColorField, _, event, w, cx| {
            if let ColorPickerEvent::Change(Some(color)) = event {
                let rgb = color.to_rgb();
                let channel = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
                let hex = format!(
                    "#{:02x}{:02x}{:02x}",
                    channel(rgb.r),
                    channel(rgb.g),
                    channel(rgb.b)
                );
                s.committed = hex.clone();
                s.input.update(cx, |i, cx| i.set_value(hex.clone(), w, cx));
                action(hex, w, cx);
            }
        });
        ColorField {
            input,
            picker,
            committed: value.clone(),
            _subscriptions: vec![text, chosen],
        }
    });
    if model.read(cx).committed != value {
        model.update(cx, |s, cx| {
            s.committed = value.clone();
            s.input.update(cx, |i, cx| i.set_value(value, w, cx));
            s.picker.update(cx, |p, cx| p.set_value(color, w, cx));
        });
    }
    let state = model.read(cx);
    let swatch = if disabled {
        div()
            .w(px(24.))
            .h(px(24.))
            .rounded(px(4.))
            .bg(color)
            .when(size == NcInputSize::Xs, |this| {
                this.border_1().border_color(ui.border.alpha(0.5))
            })
            .opacity(0.4)
            .into_any_element()
    } else {
        div()
            .w(px(24.))
            .h(px(24.))
            .debug_selector(move || swatch_id)
            .relative()
            .child(
                ColorPicker::new(&state.picker)
                    .small()
                    .accessibility_label(label),
            )
            .when(size == NcInputSize::Xs, |this| {
                this.child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(4.))
                        .border_1()
                        .border_color(ui.border.alpha(0.5)),
                )
            })
            .into_any_element()
    };
    let hex = div()
        .debug_selector(move || hex_id)
        .w(px(if size == NcInputSize::Xs { 68. } else { 80. }))
        .flex_shrink_0()
        .child(
            NcInput::new(&state.input, ui)
                .size(size)
                .aria_label(label)
                .monospace(size == NcInputSize::Xs)
                .disabled(disabled),
        )
        .into_any_element();
    (swatch, hex)
}
