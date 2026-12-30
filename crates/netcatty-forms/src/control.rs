//! Official Netcatty Input primitive (`components/ui/input.tsx`).
//!
//! Wraps REAL `gpui_kit::component::input::Input::new(&Entity<InputState>)` with exact
//! `rounded(RADIUS_MD)` (`8.4px`), `border_1 border_color(tokens.input)`, and `bg(tokens.background)`.

use crate::NcInputSize;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use netcatty_ui::tokens::{MONO_FONT_FAMILY, RADIUS_MD, UiTokens};

/// Real editable single-line text input styled 1:1 with `components/ui/input.tsx`.
#[derive(IntoElement)]
pub struct NcInput {
    state: Entity<InputState>,
    tokens: UiTokens,
    aria_label: Option<SharedString>,
    size: NcInputSize,
    leading_icon: Option<IconName>,
    right_padding: Option<Pixels>,
    right_aligned: bool,
    trailing: Option<AnyElement>,
    monospace: bool,
    disabled: bool,
    error: bool,
    cleanable: bool,
    mask_toggle: bool,
    borderless: bool,
    height: Option<Pixels>,
    font_size: Option<Pixels>,
    padding_x: Option<Pixels>,
}

impl NcInput {
    pub fn new(state: &Entity<InputState>, tokens: &UiTokens) -> Self {
        Self {
            state: state.clone(),
            tokens: *tokens,
            aria_label: None,
            size: NcInputSize::Default,
            leading_icon: None,
            right_padding: None,
            right_aligned: false,
            trailing: None,
            monospace: false,
            disabled: false,
            error: false,
            cleanable: false,
            mask_toggle: false,
            borderless: false,
            height: None,
            font_size: None,
            padding_x: None,
        }
    }

    pub fn height(mut self, height: Pixels) -> Self {
        self.height = Some(height);
        self
    }

    /// Override the text size of the field and its placeholder (`text-sm` = 14px in Electron).
    pub fn font_size(mut self, size: Pixels) -> Self {
        self.font_size = Some(size);
        self
    }

    /// Override the horizontal field padding (`px-3` = 12px in Electron).
    pub fn padding_x(mut self, padding: Pixels) -> Self {
        self.padding_x = Some(padding);
        self
    }

    pub fn size(mut self, size: NcInputSize) -> Self {
        self.size = size;
        self
    }

    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = Some(label.into());
        self
    }

    /// Keep numeric input and caret aligned on every render.
    pub fn text_right(mut self) -> Self {
        self.right_aligned = true;
        self
    }

    pub fn right_padding(mut self, padding: Pixels) -> Self {
        self.right_padding = Some(padding);
        self
    }

    pub fn leading_icon(mut self, icon: IconName) -> Self {
        self.leading_icon = Some(icon);
        self
    }

    pub fn trailing(mut self, element: impl IntoElement) -> Self {
        self.trailing = Some(element.into_any_element());
        self
    }

    pub fn monospace(mut self, monospace: bool) -> Self {
        self.monospace = monospace;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn error(mut self, error: bool) -> Self {
        self.error = error;
        self
    }

    pub fn cleanable(mut self, cleanable: bool) -> Self {
        self.cleanable = cleanable;
        self
    }

    pub fn mask_toggle(mut self, mask_toggle: bool) -> Self {
        self.mask_toggle = mask_toggle;
        self
    }

    /// Drop the field chrome so the input sits inside a host row (Electron `Input` with
    /// `border-0 bg-transparent px-0 h-8 text-sm`).
    pub fn borderless(mut self, borderless: bool) -> Self {
        self.borderless = borderless;
        self
    }
}

impl RenderOnce for NcInput {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        let border_col = if self.error { t.destructive } else if self.size == NcInputSize::Xs { t.border } else { t.input };

        let host_field = matches!(self.size, NcInputSize::HostField | NcInputSize::HostPort);
        let search = self.size == NcInputSize::VaultSearch;
        let rtl_search = search && netcatty_ui::i18n::Messages::current(cx).is_rtl();
        // GPUI clips an overflowing empty hint from the right even with text_right.
        // Lay out the full bidi line and anchor it to the right until typing begins.
        let hint_width = (rtl_search && self.state.read(cx).value().is_empty()).then(|| {
            let hint = self.state.read(cx).presentation().placeholder().clone();
            let run = window.text_style().to_run(hint.len());
            window.text_system().shape_line(hint, px(14.), &[run], None).width.ceil()
        });
        let focused = search && self.state.read(cx).focus_handle(cx).is_focused(window);
        let inline = self.size == NcInputSize::Inline;
        let toolbar = self.size == NcInputSize::Toolbar;
        let mut input = Input::new(&self.state)
            .appearance(false)
            .when_some(self.font_size, |el, size| el.text_size(size))
            .when(host_field || search, |el| el.h_full().p_0().text_size(self.font_size.unwrap_or(px(14.))))
            .when(self.borderless, |el| el.p_0().text_size(px(14.)))
            .when(inline || toolbar, |el| el.h_full().p_0().text_size(px(12.)))
            .when(self.size == NcInputSize::HostPort, |el| el.text_center())
            .when(self.right_aligned || rtl_search, |el| el.text_right())
            .when_some(hint_width, |el, width| el.min_w(width))
            .when_some(self.aria_label, |this, label| this.aria_label(label))
            .when(self.size == NcInputSize::Xs, |this| this.h_full().p_0().text_size(self.font_size.unwrap_or(px(10.))).font_family(MONO_FONT_FAMILY))
            .disabled(self.disabled)
            .cleanable(self.cleanable);
        if self.mask_toggle {
            input = input.mask_toggle();
        }

        div()
            .w_full()
            .h(self.height.unwrap_or(px(self.size.height_px())))
            .px(self.padding_x.unwrap_or(px(if host_field || search { 12. } else if self.size == NcInputSize::Xs { 6. } else { 10. })))
            .when(inline, |field| field.px(px(7.)))
            .when_some(self.right_padding, |field, padding| field.pr(padding))
            .rounded(px(if self.size == NcInputSize::Xs { 4. } else { RADIUS_MD }))
            .when(!self.borderless && !toolbar && !search, |field| field.border_1().border_color(border_col).bg(t.background))
            .when(search, |field| {
                field.debug_selector(|| "vault-toolbar-search".into())
                    .bg(netcatty_ui::vault::toolbar_fill(t.foreground, focused))
                    .hover(move |s| s.bg(netcatty_ui::vault::toolbar_fill(t.foreground, true)))
            })
            .when(toolbar, |field| field.px(px(8.)).bg(t.muted.alpha(0.3)))
            .when(self.borderless, |field| field.h(px(32.)).px(px(0.)))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .text_size(self.font_size.unwrap_or(px(if self.borderless { 14. } else { self.size.font_size_px() })))
            .text_color(t.foreground)
            .when(self.monospace, |this| this.font_family(if cfg!(target_os = "macos") { "Menlo" } else { MONO_FONT_FAMILY }))
            .when(self.disabled, |this| this.opacity(0.5))
            .when_some(self.leading_icon.or(search.then_some(IconName::Search)), |this, icon| {
                this.child(
                    Icon::new(icon)
                        .size(px(if inline || toolbar { 12.0 } else { 14.0 }))
                        .text_color(t.muted_foreground.alpha(0.75)),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(inline || toolbar, |field| field.h_full())
                    .when(rtl_search, |field| field.flex().flex_row_reverse().items_center().overflow_hidden())
                    .child(input),
            )
            .when_some(self.trailing, |this, trailing| this.child(trailing))
    }
}
