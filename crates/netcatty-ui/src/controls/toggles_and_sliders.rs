use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NcSwitchSize {
    /// Standard shadcn switch: `h-6 w-11` (`24×44px`), thumb `20×20px`.
    #[default]
    Standard,
    /// Compact HostDetails / Settings toggle: `h-5 w-9` (`20×36px`), thumb `16×16px`.
    Compact,
}

impl NcSwitchSize {
    pub const fn dimensions_px(self) -> (f32, f32, f32) {
        match self {
            Self::Standard => (44.0, 24.0, 20.0),
            Self::Compact => (36.0, 20.0, 16.0),
        }
    }
}

#[derive(IntoElement)]
pub struct NcSwitch {
    pub(super) id: ElementId,
    pub(super) tokens: UiTokens,
    pub(super) checked: bool,
    pub(super) size: NcSwitchSize,
    pub(super) disabled: bool,
    pub(super) on_change: Option<ValueHandler<bool>>,
    pub(super) labelled_focus: Option<(FocusHandle, SharedString)>,
}

impl NcSwitch {
    pub fn new(id: impl Into<ElementId>, checked: bool, tokens: &UiTokens) -> Self {
        Self {
            id: id.into(),
            tokens: *tokens,
            checked,
            size: NcSwitchSize::Standard,
            disabled: false,
            on_change: None,
            labelled_focus: None,
        }
    }

    pub fn size(mut self, size: NcSwitchSize) -> Self {
        self.size = size;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn labelled_focus(mut self, handle: FocusHandle, label: impl Into<SharedString>) -> Self {
        self.labelled_focus = Some((handle, label.into()));
        self
    }

    pub fn on_change(
        mut self,
        handler: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for NcSwitch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        let (track_w, track_h, thumb) = self.size.dimensions_px();
        let next = !self.checked;
        let (focus, label) = match self.labelled_focus.clone() {
            Some((focus, label)) => (focus, Some(label)),
            None => (
                window
                    .use_keyed_state((self.id.clone(), "switch-focus"), cx, |_, cx| cx.focus_handle().tab_stop(true))
                    .read(cx)
                    .clone(),
                None,
            ),
        };

        let max_offset = (track_w - 4.0 - thumb).max(0.0);
        let target_offset = if self.checked { max_offset } else { 0.0 };
        let anim_state = window.use_keyed_state(
            SharedString::from(format!("nc-switch-slide-{}", self.id)),
            cx,
            |_, _| (self.checked, std::time::Instant::now() - std::time::Duration::from_millis(200)),
        );
        let (prev_checked, started_at) = *anim_state.read(cx);
        let (from_offset, elapsed_ms) = if prev_checked != self.checked {
            let now = std::time::Instant::now();
            anim_state.update(cx, |s, _| *s = (self.checked, now));
            (if prev_checked { max_offset } else { 0.0 }, 0.0f32)
        } else {
            let ms = started_at.elapsed().as_secs_f32() * 1000.0;
            (if self.checked { 0.0 } else { max_offset }, ms)
        };
        let duration_ms = 150.0f32;
        let thumb_offset = if elapsed_ms < duration_ms {
            window.request_animation_frame();
            let p = (elapsed_ms / duration_ms).clamp(0.0, 1.0);
            let eased = 1.0 - (1.0 - p).powi(3);
            from_offset + (target_offset - from_offset) * eased
        } else {
            target_offset
        };

        let mut el = div()
            .debug_selector(|| self.id.to_string())
            .id(self.id.clone())
            .when(!self.disabled, |el| {
                el.track_focus(&focus)
                    .tab_index(0)
                    .role(Role::Switch)
                    .when_some(label, |el, label| el.aria_label(label))
                    .aria_toggled(self.checked.into())
                    .focus_visible(move |style| style.shadow(vec![
                        BoxShadow::new(px(0.), px(0.), t.ring).spread_radius(px(4.)),
                        BoxShadow::new(px(0.), px(0.), t.background).spread_radius(px(2.)),
                    ]))
            })
            .w(px(track_w))
            .h(px(track_h))
            .p(px(2.0))
            .rounded(px(RADIUS_FULL))
            .bg(if self.checked { t.primary } else { t.input })
            .flex()
            .flex_row()
            .items_center()
            .flex_shrink_0()
            .when(self.disabled, |this| this.opacity(0.5).cursor_default())
            .when(!self.disabled, |this| this.cursor_pointer())
            .child(
                div()
                    .ml(px(thumb_offset))
                    .w(px(thumb))
                    .h(px(thumb))
                    .rounded(px(RADIUS_FULL))
                    .bg(t.background)
                    .shadow_lg(),
            );

        if !self.disabled {
            if let Some(cb) = self.on_change {
                // Focused GPUI click targets already synthesize a single activation on
                // Enter/Space key-up, including cancellation if focus moved mid-press.
                el = el.on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    cb(next, window, cx);
                });
            }
        }
        el.test_support()
    }
}

// ---------------------------------------------------------------------------
// Checkbox (components/ui/checkbox.tsx)
// ---------------------------------------------------------------------------

#[derive(IntoElement)]
pub struct NcCheckbox {
    pub(super) id: ElementId,
    pub(super) tokens: UiTokens,
    pub(super) checked: bool,
    pub(super) compact_monospace: bool,
    label_metrics: Option<(Pixels, Pixels)>,
    pub(super) label: Option<SharedString>,
    aria_label: Option<SharedString>,
    pub(super) labelled_focus: Option<(FocusHandle, SharedString)>,
    pub(super) disabled: bool,
    pub(super) on_change: Option<ValueHandler<bool>>,
    pub(super) native: Option<(f32, Hsla)>,
    checked_colors: Option<(Hsla, Hsla)>,
}

impl NcCheckbox {
    pub fn new(id: impl Into<ElementId>, checked: bool, tokens: &UiTokens) -> Self {
        Self {
            id: id.into(),
            tokens: *tokens,
            checked,
            compact_monospace: false,
            label_metrics: None,
            label: None,
            aria_label: None,
            labelled_focus: None,
            disabled: false,
            on_change: None,
            native: None,
            checked_colors: None,
        }
    }

    /// Native `<input type="checkbox">` look as Electron renders it: a `size_px` square with the
    /// platform grey border, white when unchecked, `accent` filled with a white check when checked.
    pub fn native_checkbox(mut self, size_px: f32, accent: Hsla) -> Self {
        self.native = Some((size_px, accent));
        self
    }

    /// Override the checked state only. The supplied pair already accounts
    /// for the current disabled state and the check mark's contrast.
    pub fn checked_colors(mut self, fill: Hsla, mark: Hsla) -> Self {
        self.checked_colors = Some((fill, mark));
        self
    }

    pub fn aria_label(mut self, name: impl Into<SharedString>) -> Self {
        self.aria_label = Some(name.into());
        self
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn label_metrics(mut self, size: Pixels, line_height: Pixels) -> Self {
        self.label_metrics = Some((size, line_height));
        self
    }

    /// Compact, keyboard-operable label for lists of protocol identifiers.
    pub fn compact_monospace(mut self) -> Self {
        self.compact_monospace = true;
        self
    }

    pub fn labelled_focus(mut self, focus: &FocusHandle, label: impl Into<SharedString>) -> Self {
        self.labelled_focus = Some((focus.clone(), label.into()));
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_change(
        mut self,
        handler: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

// Native form controls scale the whole mark with the box. The standard
// toolbar icon leaves extra inset and has a much narrower stroke.
fn native_check_mark(size: f32, color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let vertex = |x: f32, y: f32| {
                bounds.center() + point(px((x - 0.5) * size), px((y - 0.5) * size))
            };
            let mut path = PathBuilder::stroke(px(size / 6.));
            path.move_to(vertex(0.2, 0.5));
            path.line_to(vertex(0.4, 0.7));
            path.line_to(vertex(0.8, 0.2));
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        },
    )
    .size_full()
}

impl RenderOnce for NcCheckbox {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        let next = !self.checked;
        let labelled = self.labelled_focus.is_some();

        let mut el = div()
            .debug_selector(|| self.id.to_string())
            .id(self.id)
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .when_some(self.aria_label, |el, name| {
                el.role(Role::CheckBox).aria_toggled(self.checked.into()).aria_label(name)
            })
            .when(self.compact_monospace, |el| el.px(px(4.)).py(px(2.)).rounded(px(4.)).hover(move |s| s.bg(t.accent.alpha(0.4)))
                .when_some(self.label.clone(),|el,label|el.role(gpui_kit::Role::CheckBox).aria_toggled(self.checked.into()).aria_label(label))
                .when(!self.disabled,|el|el.focusable().tab_index(0)))
            .when_some(self.labelled_focus, |el, (focus, label)| {
                el.track_focus(&focus)
                    .role(gpui_kit::Role::CheckBox)
                    .aria_toggled(self.checked.into())
                    .aria_label(label)
                    .rounded(px(4.0))
                    .focus_visible(move |style| style.shadow(vec![
                        BoxShadow::new(px(0.), px(0.), t.ring).spread_radius(px(2.0)),
                    ]))
            })
            .when(self.disabled, |this| this.cursor_default()
                .when(self.checked_colors.is_none() || (!self.checked && self.native.is_none()), |this| this.opacity(0.5)))
            .when(!self.disabled, |this| this.cursor_pointer())
            .child({
                let (box_size, radius, checked_color, unchecked_border, unchecked_bg, check_color) =
                    match self.native {
                        Some((size_px, accent)) => (
                            size_px,
                            2.0,
                            accent,
                            if self.disabled {
                                rgb(if t.is_dark { 0x626262 } else { 0xd3d3d3 }).into()
                            } else if t.is_dark {
                                t.input
                            } else {
                                rgb(0x767676).into()
                            },
                            if t.is_dark {
                                t.background
                            } else {
                                rgb(if self.disabled { 0xf8f8f8 } else { 0xffffff }).into()
                            },
                            rgb(0xffffff).into(),
                        ),
                        None => (
                            if self.compact_monospace { 12. } else { 16. },
                            4.0,
                            t.primary,
                            t.input,
                            t.background,
                            t.primary_foreground,
                        ),
                    };
                let (checked_color, check_color) = self.checked_colors.unwrap_or((checked_color, check_color));
                div()
                    .size(px(box_size))
                    .rounded(px(radius))
                    .border_1()
                    .border_color(if self.checked { checked_color } else { unchecked_border })
                    .bg(if self.checked { checked_color } else { unchecked_bg })
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .when(self.checked && self.native.is_some(), |this| {
                        this.child(native_check_mark(box_size, check_color))
                    })
                    .when(self.checked && self.native.is_none(), |this| {
                        this.child(
                            Icon::new(IconName::Check)
                                .size(px(11.))
                                .text_color(check_color),
                        )
                    })
            })
            .when_some(self.label, |this, label| {
                this.child(
                    div()
                        .text_size(px(if self.compact_monospace {11.} else {13.}))
                        .when_some(self.label_metrics, |el, (size, line)| el.text_size(size).line_height(line))
                        .when(self.compact_monospace, |el|el.font_family("monospace").truncate())
                        .when(!self.compact_monospace, |label| {
                            label.flex_1().min_w_0().whitespace_normal()
                        })
                        .text_color(t.foreground)
                        .child(label),
                )
            });

        if !self.disabled {
            if let Some(cb) = self.on_change {
                let key_cb = cb.clone();
                el = el
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        cb(next, window, cx);
                    })
                    .on_key_down(move |ev, window, cx| {
                        if !labelled && matches!(ev.keystroke.key.as_str(), "enter" | "space") {
                            cx.stop_propagation();
                            key_cb(next, window, cx);
                        }
                    });
            }
        }
        if labelled && self.disabled {
            use gpui_kit::base::A11yDisabledExt as _;
            el.a11y_disabled(true).into_any_element()
        } else {
            el.into_any_element()
        }
    }
}

// ---------------------------------------------------------------------------
// Interactive Horizontal Drag Slider (`NcSlider`)
// ---------------------------------------------------------------------------

/// Compute normalized slider ratio `0.0..=1.0` for `value` within `min..=max`.
pub fn slider_ratio(value: f32, min: f32, max: f32) -> f32 {
    if !value.is_finite() || !min.is_finite() || !max.is_finite() || max <= min {
        return 0.0;
    }
    ((value - min) / (max - min)).clamp(0.0, 1.0)
}

/// Convert a horizontal pointer offset inside a slider track into a clamped,
/// optionally quantized value within `min..=max`.
pub fn slider_value_from_x(
    local_x: f32,
    track_width: f32,
    min: f32,
    max: f32,
    step: Option<f32>,
) -> f32 {
    if !track_width.is_finite() || track_width <= 0.0 || max <= min {
        return min;
    }
    let ratio = (local_x / track_width).clamp(0.0, 1.0);
    let raw = min + ratio * (max - min);
    match step {
        Some(s) if s.is_finite() && s > 0.0 => {
            let steps = ((raw - min) / s).round();
            (min + steps * s).clamp(min, max)
        }
        _ => raw.clamp(min, max),
    }
}

/// Real interactive horizontal drag slider with click-to-seek and left-button drag scrubbing.
#[derive(IntoElement)]
pub struct NcSlider {
    pub(super) id: ElementId,
    pub(super) tokens: UiTokens,
    pub(super) value: f32,
    pub(super) min: f32,
    pub(super) max: f32,
    pub(super) step: Option<f32>,
    range_label: Option<SharedString>,
    pub(super) disabled: bool,
    pub(super) on_change: Option<ValueHandler<f32>>,
}

impl NcSlider {
    pub fn new(
        id: impl Into<ElementId>,
        value: f32,
        min: f32,
        max: f32,
        tokens: &UiTokens,
    ) -> Self {
        Self {
            id: id.into(),
            tokens: *tokens,
            value,
            min,
            max,
            step: None,
            range_label: None,
            disabled: false,
            on_change: None,
        }
    }

    /// Use Chromium range keyboard increments and expose the labelled numeric range.
    pub fn html_range(mut self, label: impl Into<SharedString>) -> Self {
        self.range_label = Some(label.into());
        self
    }

    pub fn step(mut self, step: f32) -> Self {
        if step.is_finite() && step > 0.0 {
            self.step = Some(step);
        }
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_change(
        mut self,
        handler: impl Fn(f32, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

pub(super) fn slider_key_value(
    key: &str, value: f32, min: f32, max: f32, step: Option<f32>, html_range: bool,
) -> Option<f32> {
    let increment = step.filter(|s| *s > 0.).unwrap_or((max - min) / 100.);
    let page = if html_range {
        increment.max((max - min) / 10.)
    } else {
        increment * 10.
    };
    let next = match key {
        "up" | "right" => value + increment,
        "down" | "left" => value - increment,
        "home" => min,
        "end" => max,
        "pageup" => value + page,
        "pagedown" => value - page,
        _ => return None,
    };
    Some(slider_value_from_x(next - min, max - min, min, max, step))
}

// Chromium keeps the entire thumb inside the input even at min/max.
// Click and drag must use the same inset as the thumb's center.
pub(super) fn slider_travel(x: f32, width: f32, inset: f32) -> (f32, f32) {
    (x - inset, (width - 2. * inset).max(0.))
}

impl RenderOnce for NcSlider {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        let ratio = slider_ratio(self.value, self.min, self.max);
        let bounds_cell: Rc<Cell<Bounds<Pixels>>> = Rc::new(Cell::new(Bounds::default()));
        let bounds_for_canvas = bounds_cell.clone();

        let min = self.min;
        let max = self.max;
        let step = self.step;
        let html_range = self.range_label.is_some();
        let inset = if html_range { 7.5 } else { 0. };
        let pointer_value = move |x: Pixels| {
            let b = bounds_cell.get();
            let (local, width) = slider_travel((x - b.origin.x).as_f32(), b.size.width.as_f32(), inset);
            slider_value_from_x(local, width, min, max, step)
        };

        let mut track = div()
            .id(self.id)
            .when_some(self.range_label, |el, label| {
                el.role(Role::Slider)
                    .aria_label(label)
                    .aria_min_numeric_value(f64::from(min))
                    .aria_max_numeric_value(f64::from(max))
                    .aria_numeric_value(f64::from(self.value))
                    .when_some(step, |el, v| el.aria_numeric_value_step(f64::from(v)))
            })
            .relative()
            .w_full()
            .h(px(if html_range { 16. } else { 20. }))
            .flex()
            .items_center()
            .when(self.disabled, |this| this.opacity(0.5).cursor_default())
            .when(!self.disabled, |this| this.cursor_pointer())
            // Prepaint bounds probe so pointer coordinates map accurately onto track width.
            .child(
                canvas(
                    move |bounds, _, _| {
                        bounds_for_canvas.set(bounds);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            // Background rail + active fill + circular thumb.
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(if html_range { 8. } else { 6. }))
                    .rounded(px(RADIUS_FULL))
                    .bg(t.secondary)
                    .child(
                        div()
                            .h_full()
                            .w(relative(ratio))
                            .rounded(px(RADIUS_FULL))
                            .bg(t.primary),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(inset))
                            .right(px(inset))
                            .top(px(if html_range { -3.5 } else { -5. }))
                            .child(div()
                                .absolute()
                                .left(relative(ratio))
                                .ml(px(if html_range { -7.5 } else { -8. }))
                                .size(px(if html_range { 15. } else { 16. }))
                                .rounded(px(RADIUS_FULL))
                                .when(html_range, |knob| knob.bg(t.primary))
                                .when(!html_range, |knob| knob.border_2()
                                    .border_color(t.primary)
                                    .bg(t.background)
                                    .shadow(t.card_shadow()))),
                    ),
            );

        if !self.disabled {
            if let Some(cb) = self.on_change {
                let cb_key = cb.clone();
                let value = self.value;
                track = track
                    .focusable()
                    .tab_index(0)
                    .on_key_down(move |event, window, cx| {
                        let Some(next) = slider_key_value(
                            &event.keystroke.key, value, min, max, step, html_range,
                        ) else { return };
                        if max > min {
                            cb_key(next, window, cx);
                        }
                        cx.stop_propagation();
                    });
                let value_down = pointer_value.clone();
                let cb_down = cb.clone();
                track = track.on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                    cb_down(value_down(ev.position.x), window, cx);
                });
                track = track.on_mouse_move(move |ev, window, cx| {
                    if ev.pressed_button == Some(MouseButton::Left) {
                        cb(pointer_value(ev.position.x), window, cx);
                    }
                });
            }
        }

        track
    }
}

// ---------------------------------------------------------------------------
// Segmented Control & Tabs
// ---------------------------------------------------------------------------

