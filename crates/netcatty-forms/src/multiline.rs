use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::{Sizable as _, Size as InputSize};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_ui::tokens::{MONO_FONT_FAMILY, RADIUS_MD, UiTokens};

/// True multi-line textarea backed by `gpui_kit::component::input::TextareaState` + `Textarea`.
///
/// Unlike `InputState` (which is strictly single-line and strips `\n`), `TextareaState` preserves
/// all newlines, soft-wrapping, selection, and multi-line editing cleanly.
#[derive(IntoElement)]
pub struct NcMultilineTextarea {
    state: Entity<TextareaState>,
    aria_label: Option<SharedString>,
    tokens: UiTokens,
    min_height_px: f32,
    max_height_px: Option<f32>,
    height_px: Option<f32>,
    full_height: bool,
    monospace: bool,
    compact: bool,
    bordered: bool,
    disabled: bool,
    readonly: bool,
    error: bool,
    font_size_px: Option<f32>,
    padding_x_px: Option<f32>,
    padding_y_px: Option<f32>,
}

impl NcMultilineTextarea {
    pub fn new(state: &Entity<TextareaState>, tokens: &UiTokens) -> Self {
        Self {
            state: state.clone(),
            aria_label: None,
            tokens: *tokens,
            min_height_px: 80.0,
            max_height_px: None,
            height_px: None,
            full_height: false,
            monospace: false,
            compact: false,
            bordered: true,
            disabled: false,
            readonly: false,
            error: false,
            font_size_px: None,
            padding_x_px: None,
            padding_y_px: None,
        }
    }

    pub fn aria_label(mut self, name: impl Into<SharedString>) -> Self {
        self.aria_label = Some(name.into());
        self
    }

    /// Opt-in text size for callers that must match an Electron `text-xs` textarea.
    pub fn font_size(mut self, size_px: f32) -> Self {
        self.font_size_px = Some(size_px);
        self
    }

    /// Small form field with 16px lines and a visible focus border.
    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    /// Opt-in horizontal padding (`px-2` in the reference).
    pub fn padding_x(mut self, padding_px: f32) -> Self {
        self.padding_x_px = Some(padding_px);
        self
    }

    /// Opt-in vertical padding (`py-1.5` in the reference).
    pub fn padding_y(mut self, padding_px: f32) -> Self {
        self.padding_y_px = Some(padding_px);
        self
    }

    pub fn min_h(mut self, height_px: f32) -> Self {
        self.min_height_px = height_px.max(40.0);
        self
    }

    pub fn max_h(mut self, height_px: f32) -> Self {
        self.max_height_px = Some(height_px.max(self.min_height_px));
        self
    }

    pub fn h(mut self, height_px: f32) -> Self {
        self.height_px = Some(height_px.max(40.0));
        self
    }

    pub fn h_full(mut self) -> Self {
        self.full_height = true;
        self
    }

    pub fn monospace(mut self, monospace: bool) -> Self {
        self.monospace = monospace;
        self
    }

    pub fn bordered(mut self, bordered: bool) -> Self {
        self.bordered = bordered;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn readonly(mut self, readonly: bool) -> Self {
        self.readonly = readonly;
        self
    }

    pub fn error(mut self, error: bool) -> Self {
        self.error = error;
        self
    }
}

impl RenderOnce for NcMultilineTextarea {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        // The multiline editor adds its own insets even with appearance(false).
        // Treat the compact padding as the total distance from border to glyphs.
        let compact = self.compact;
        let size = InputSize::Small;
        let focused = compact && self.state.read(cx).focus_handle(cx).is_focused(window);
        let border_col = if self.error {
            t.destructive
        } else if focused {
            t.ring
        } else if compact {
            t.border.alpha(0.6)
        } else {
            t.input
        };
        let mut x = self.padding_x_px.unwrap_or(12.);
        let mut y = self.padding_y_px.unwrap_or(8.);
        if compact {
            x = (x - f32::from(size.input_px())).max(0.);
            y = (y - f32::from(size.input_py())).max(0.);
        }

        let mut textarea = Textarea::new(&self.state)
            .when_some(self.aria_label, |el, name| el.aria_label(name))
            .appearance(false)
            .when(compact, |el| el.with_size(size).line_height(px(16.)))
            .when(compact && self.state.read(cx).value().is_empty(), |el| {
                el.opacity(0.65)
            })
            .when(self.padding_x_px.is_some(), |t| t.px_0())
            .when(self.padding_y_px.is_some(), |t| t.py_0())
            .when_some(self.font_size_px, |t, size| t.text_size(px(size)))
            .bordered(false)
            .disabled(self.disabled)
            .readonly(self.readonly);
        if let Some(h) = self.height_px {
            textarea = if self.padding_y_px.is_some() {
                textarea.h_full()
            } else {
                textarea.h(px(h))
            };
        } else if self.full_height {
            textarea = textarea.h(relative(1.0));
        }

        div()
            .w_full()
            .when(self.full_height, |this| this.flex_1().min_h_0().h_full())
            .when(!self.full_height, |this| {
                this.min_h(px(self.min_height_px))
                    .when_some(self.height_px, |el, h| el.h(px(h)))
                    .when_some(self.max_height_px, |el, max_h| el.max_h(px(max_h)))
            })
            .px(px(x))
            .py(px(y))
            .rounded(px(RADIUS_MD))
            .when(self.bordered, |this| {
                this.border_1().border_color(border_col).bg(t.background)
            })
            .text_size(px(self.font_size_px.unwrap_or(13.0)))
            .text_color(t.foreground)
            .when(self.monospace, |this| {
                this.font_family(if cfg!(target_os = "macos") {
                    "Menlo"
                } else {
                    MONO_FONT_FAMILY
                })
            })
            .when(self.disabled, |this| this.opacity(0.5))
            .child(textarea)
    }
}
