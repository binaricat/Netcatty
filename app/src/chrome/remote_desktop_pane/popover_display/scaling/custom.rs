use super::*;

/// The toolbar uses parseInt(numberInput.value, 10) followed by a clamp.
/// Host connection settings use a stricter dimension validator.
fn toolbar_dimension(raw: &str) -> Option<u16> {
    let text = raw.trim();
    let value = text.parse::<f64>().ok()?;
    if !value.is_finite() {
        return None;
    }
    let digits = text
        .trim_start_matches(['-', '+'])
        .bytes()
        .take_while(u8::is_ascii_digit);
    let mut count = 0;
    let magnitude = digits.fold(0u16, |n, digit| {
        count += 1;
        n.saturating_mul(10).saturating_add((digit - b'0') as u16)
    });
    if count == 0 {
        return None;
    }
    Some(if text.starts_with('-') {
        200
    } else {
        magnitude.clamp(200, 8192)
    })
}

#[derive(Clone)]
pub(super) struct Fields {
    pub initial: (u16, u16),
    pub w_key: String,
    pub h_key: String,
}

impl Fields {
    pub fn ensure(
        &self,
        w: &mut Window,
        cx: &mut App,
    ) -> [Entity<gpui_kit::component::input::InputState>; 2] {
        [
            UiInputRegistry::ensure(&self.w_key, &self.initial.0.to_string(), "1920", w, cx),
            UiInputRegistry::ensure(&self.h_key, &self.initial.1.to_string(), "1080", w, cx),
        ]
    }
}

fn step_dimension(text: &str, up: bool) -> Option<u16> {
    if text.is_empty() {
        return Some(200);
    }
    let value = text
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
        .unwrap_or(0.);
    let stepped = if up {
        value.floor() + 1.
    } else {
        value.ceil() - 1.
    };
    let next = stepped.clamp(200., 8192.);
    ((up && next > value) || (!up && next < value)).then_some(next as u16)
}

#[derive(IntoElement)]
pub(super) struct Custom {
    pub fields: Fields,
    pub enabled: bool,
    pub apply_focus: FocusHandle,
    pub trigger: FocusHandle,
    pub tokens: UiTokens,
    pub apply: Rc<dyn Fn(Option<(u16, u16)>, bool, &mut Window, &mut App)>,
}

impl RenderOnce for Custom {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let m = netcatty_ui::i18n::Messages::current(cx);
        let [width, height] = self.fields.ensure(w, cx);
        let Fields { w_key, h_key, .. } = self.fields;
        let (step_w, step_h) = (w_key.clone(), h_key.clone());
        let submit = Rc::new(move |close: bool, w: &mut Window, cx: &mut App| {
            if !self.enabled {
                return;
            }
            let owner = w.window_handle().window_id();
            let dimensions = toolbar_dimension(&UiInputRegistry::value(owner, &w_key, cx))
                .zip(toolbar_dimension(&UiInputRegistry::value(owner, &h_key, cx)));
            if let Some((width, height)) = dimensions {
                UiInputRegistry::set_value(&w_key, &width.to_string(), w, cx);
                UiInputRegistry::set_value(&h_key, &height.to_string(), w, cx);
            }
            (self.apply)(dimensions, close, w, cx);
        });
        let enter = submit.clone();
        div()
            .key_context("DesktopResolution")
            .mt(px(8.))
            .flex_shrink_0()
            .px(px(4.))
            .flex()
            .items_center()
            .gap(px(4.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .debug_selector(|| "rd-custom-width".into())
                    .child(
                        NcInput::new(&width, &self.tokens)
                            .size(NcInputSize::Xs)
                            .font_size(px(11.))
                            .height(px(24.))
                            .padding_x(px(6.))
                            .aria_label(m.text("remoteDesktop.display.customWidth"))
                            .monospace(true),
                    ),
            )
            .child(
                div()
                    .text_size(px(10.))
                    .text_color(self.tokens.muted_foreground)
                    .child("×"),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .debug_selector(|| "rd-custom-height".into())
                    .child(
                        NcInput::new(&height, &self.tokens)
                            .size(NcInputSize::Xs)
                            .font_size(px(11.))
                            .height(px(24.))
                            .padding_x(px(6.))
                            .aria_label(m.text("remoteDesktop.display.customHeight"))
                            .monospace(true),
                    ),
            )
            .capture_key_down(move |ev: &KeyDownEvent, w, cx| {
                let key = if width.read(cx).focus_handle(cx).is_focused(w) {
                    &step_w
                } else if height.read(cx).focus_handle(cx).is_focused(w) {
                    &step_h
                } else {
                    return;
                };
                if matches!(ev.keystroke.key.as_str(), "up" | "down") {
                    cx.stop_propagation();
                    w.prevent_default();
                    let raw = UiInputRegistry::value(w.window_handle().window_id(), key, cx);
                    if let Some(n) = step_dimension(&raw, ev.keystroke.key == "up") {
                        UiInputRegistry::set_value(key, &n.to_string(), w, cx);
                    }
                } else if ev.keystroke.key == "enter" {
                    cx.stop_propagation();
                    w.prevent_default();
                    enter(false, w, cx);
                }
            })
            .child(
                NcButton::new("rd-custom-res-apply", &self.tokens)
                    .variant(NcButtonVariant::Outline)
                    .size(NcButtonSize::Xs)
                    .font_size(px(10.))
                    .height(px(24.))
                    .accessibility_label(m.text("remoteDesktop.display.applyResolution"))
                    .when(self.enabled, |b| b.track_focus(&self.apply_focus))
                    .disabled(!self.enabled)
                    .label(m.text("remoteDesktop.display.applyResolution"))
                    .on_click(move |_, w, cx| {
                        w.focus(&self.trigger, cx);
                        submit(true, w, cx);
                    }),
            )
    }
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn toolbar_dimensions_follow_number_input_and_integer_clamp() {
    for (value, up, down) in [
        ("", Some(200), Some(200)),
        ("12", Some(200), None),
        ("9000", None, Some(8192)),
        ("231.4", Some(232), Some(231)),
        ("200", Some(201), None),
        ("8192", None, Some(8191)),
    ] {
        assert_eq!(step_dimension(value, true), up);
        assert_eq!(step_dimension(value, false), down);
    }
    for (input, result) in [
        ("1920", Some(1920)),
        ("0", Some(200)),
        ("-9", Some(200)),
        ("1260.9", Some(1260)),
        ("9999999", Some(8192)),
        ("1e3", Some(200)),
        ("", None),
        ("3px", None),
        ("0x500", None),
    ] {
        assert_eq!(toolbar_dimension(input), result, "{input}");
    }
}
