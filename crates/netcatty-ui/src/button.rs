//! Official Netcatty Button primitive (`components/ui/button.tsx`).
//!
//! Uses `RADIUS_MD` (`8.4px`), `disabled: opacity(0.5)`, and exact shadcn variants/sizes.

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::tokens::{RADIUS_MD, UiTokens};

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NcButtonVariant {
    #[default]
    Default,
    Destructive,
    Outline,
    OutlineDestructive,
    Secondary,
    /// Flat action in a Vault toolbar.
    VaultHeader,
    Ghost,
    Link,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NcButtonSize {
    /// `h-10 px-4` (40px) — official shadcn default (e.g. AsidePanel footer Save).
    #[default]
    Default,
    /// `h-9 px-3` (36px) — standard compact action button.
    Sm,
    /// `h-8 px-2.5` (32px) — toolbar / header buttons.
    Compact,
    /// `h-7 px-2` (28px) — inline / tool approval buttons.
    Xs,
    /// `h-7 px-3 text-[11px]` — compact dialog footer action.
    DialogSm,
    /// `h-11 px-8` (44px) — prominent CTA.
    Lg,
    /// `h-10 w-10` (40×40).
    Icon,
    /// `h-8 w-8` (32×32).
    IconSm,
    /// `h-7 w-7` (28×28).
    IconXs,
}

impl NcButtonSize {
    pub const fn height_px(self) -> f32 {
        match self {
            Self::Default | Self::Icon => 40.0,
            Self::Sm => 36.0,
            Self::Compact | Self::IconSm => 32.0,
            Self::Xs | Self::DialogSm | Self::IconXs => 28.0,
            Self::Lg => 44.0,
        }
    }

    pub const fn horizontal_padding_px(self) -> f32 {
        match self {
            Self::Default => 16.0,
            Self::Sm | Self::DialogSm => 12.0,
            Self::Compact => 10.0,
            Self::Xs => 8.0,
            Self::Lg => 32.0,
            Self::Icon | Self::IconSm | Self::IconXs => 0.0,
        }
    }

    pub const fn is_icon_only(self) -> bool {
        matches!(self, Self::Icon | Self::IconSm | Self::IconXs)
    }

    pub const fn font_size_px(self) -> f32 {
        match self {
            Self::Default | Self::Lg => 13.5,
            Self::Sm => 13.0,
            Self::Compact => 12.0,
            Self::Xs => 11.5,
            Self::DialogSm => 11.0,
            Self::Icon | Self::IconSm | Self::IconXs => 13.0,
        }
    }

    pub const fn icon_size_px(self) -> f32 {
        match self {
            Self::Default | Self::Lg | Self::Icon => 15.0,
            Self::Sm | Self::IconSm => 14.0,
            Self::Compact => 13.0,
            Self::Xs | Self::DialogSm | Self::IconXs => 12.0,
        }
    }
}

/// Reusable Netcatty button following `components/ui/button.tsx` 1:1.
#[derive(IntoElement)]
pub struct NcButton {
    id: ElementId,
    tokens: UiTokens,
    variant: NcButtonVariant,
    size: NcButtonSize,
    height_override: Option<Pixels>,
    min_width: Option<Pixels>,
    width_override: Option<Pixels>,
    label: Option<SharedString>,
    accessibility_label: Option<SharedString>,
    aria_description: Option<SharedString>,
    border_color_override: Option<Hsla>,
    text_color_override: Option<Hsla>,
    hover_text_color_override: Option<Hsla>,
    focus_handle: Option<FocusHandle>,
    reveal_group: Option<&'static str>,
    content: Option<AnyElement>,
    leading_icon: Option<IconName>,
    icon_size: Option<Pixels>,
    loading: bool,
    trailing_icon: Option<IconName>,
    full_width: bool,
    wrap_label: bool,
    disabled: bool,
    active: bool,
    radius_override: Option<Pixels>,
    gap_override: Option<Pixels>,
    font_size_override: Option<Pixels>,
    on_click: Option<ClickHandler>,
}

impl NcButton {
    pub fn new(id: impl Into<ElementId>, tokens: &UiTokens) -> Self {
        Self {
            id: id.into(),
            tokens: *tokens,
            variant: NcButtonVariant::Default,
            size: NcButtonSize::Default,
            height_override: None,
            min_width: None,
            width_override: None,
            label: None,
            accessibility_label: None,
            aria_description: None,
            border_color_override: None,
            text_color_override: None,
            hover_text_color_override: None,
            focus_handle: None,
            reveal_group: None,
            content: None,
            leading_icon: None,
            icon_size: None,
            loading: false,
            trailing_icon: None,
            full_width: false,
            wrap_label: false,
            disabled: false,
            active: false,
            radius_override: None,
            gap_override: None,
            font_size_override: None,
            on_click: None,
        }
    }

    pub fn variant(mut self, variant: NcButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn size(mut self, size: NcButtonSize) -> Self {
        self.size = size;
        self
    }

    pub fn height(mut self, height: Pixels) -> Self {
        self.height_override = Some(height);
        self
    }

    pub fn min_width(mut self, width: Pixels) -> Self {
        self.min_width = Some(width);
        self
    }

    pub fn width(mut self, width: Pixels) -> Self {
        self.width_override = Some(width);
        self
    }

    /// Provide the handle for dialogs that manage keyboard focus.
    pub fn track_focus(mut self, focus: &FocusHandle) -> Self {
        self.focus_handle = Some(focus.clone());
        self
    }

    /// Expose a named native button to keyboard and assistive technology.
    pub fn accessibility_label(mut self, label:impl Into<SharedString>) -> Self {
        self.accessibility_label=Some(label.into());
        self
    }

    pub fn aria_description(mut self, description: impl Into<SharedString>) -> Self {
        self.aria_description = Some(description.into());
        self
    }

    pub fn border_color(mut self, color: Hsla) -> Self {
        self.border_color_override = Some(color);
        self
    }

    pub fn text_colors(mut self, normal: Hsla, hover: Hsla) -> Self {
        self.text_color_override = Some(normal);
        self.hover_text_color_override = Some(hover);
        self
    }

    pub fn content(mut self, element: impl IntoElement) -> Self {
        self.content=Some(element.into_any_element());
        self
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.leading_icon = Some(icon);
        self
    }

    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    pub fn icon_size(mut self, size: Pixels) -> Self {
        self.icon_size = Some(size);
        self
    }

    pub fn trailing_icon(mut self, icon: IconName) -> Self {
        self.trailing_icon = Some(icon);
        self
    }

    /// Let the caption wrap within the parent, keeping the usual height as a minimum.
    pub fn wrap_label(mut self) -> Self {
        self.wrap_label = true;
        self
    }

    pub fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// Keep secondary controls reachable with the keyboard even when idle.
    pub fn reveal_on_group_hover(mut self, group: &'static str) -> Self {
        self.reveal_group = Some(group);
        self
    }

    pub fn gap_px(mut self, gap: Pixels) -> Self {
        self.gap_override = Some(gap);
        self
    }

    pub fn font_size(mut self, size: Pixels) -> Self {
        self.font_size_override = Some(size);
        self
    }

    pub fn rounded_full(mut self) -> Self {
        self.radius_override = Some(px(9999.0));
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for NcButton {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        let vault_header = self.variant == NcButtonVariant::VaultHeader;
        let h = self.height_override.unwrap_or_else(|| px(self.size.height_px()));
        let radius = self.radius_override.unwrap_or_else(|| px(RADIUS_MD));
        let icon_sz = self.icon_size.unwrap_or_else(|| px(self.size.icon_size_px()));

        let (bg, hover_bg, text_color, hover_text, border_color) = match self.variant {
            NcButtonVariant::Default => (
                t.primary,
                t.primary.alpha(0.90),
                t.primary_foreground,
                t.primary_foreground,
                None,
            ),
            NcButtonVariant::Destructive => (
                t.destructive,
                t.destructive.alpha(0.90),
                t.destructive_foreground,
                t.destructive_foreground,
                None,
            ),
            NcButtonVariant::Outline => (
                if self.active {
                    t.accent
                } else {
                    t.background
                },
                t.accent,
                t.foreground,
                t.accent_foreground,
                Some(t.input),
            ),
            NcButtonVariant::OutlineDestructive => (
                t.background,
                t.destructive.alpha(0.10),
                t.destructive,
                t.destructive,
                Some(t.destructive.alpha(0.50)),
            ),
            NcButtonVariant::Secondary => (
                t.secondary,
                t.secondary.alpha(0.80),
                t.secondary_foreground,
                t.secondary_foreground,
                None,
            ),
            NcButtonVariant::VaultHeader => (
                crate::vault::toolbar_fill(t.foreground, self.active),
                crate::vault::toolbar_fill(t.foreground, true),
                t.foreground,
                t.foreground,
                None,
            ),
            NcButtonVariant::Ghost => (
                if self.active {
                    t.accent
                } else {
                    Hsla::transparent_black()
                },
                t.subtle_hover(),
                if self.active {
                    t.accent_foreground
                } else {
                    t.foreground.alpha(0.86)
                },
                t.foreground,
                None,
            ),
            NcButtonVariant::Link => (
                Hsla::transparent_black(),
                Hsla::transparent_black(),
                t.primary,
                t.primary.alpha(0.82),
                None,
            ),
        };

        let named=self.accessibility_label.is_some();
        let border_color = self.border_color_override.or(border_color);
        let text_color = self.text_color_override.unwrap_or(text_color);
        let hover_text = self.hover_text_color_override.unwrap_or(hover_text);
        let mut el = div()
            .debug_selector(||self.id.to_string())
            .id(self.id)
            .when_some(self.accessibility_label,|el,label|el.role(gpui_kit::Role::Button).aria_label(label)
                .when(!self.disabled,|el|el.focusable().tab_index(0)))
            .when_some(self.aria_description, |el, desc| el.aria_description(desc))
            .when_some(self.reveal_group.filter(|_| !self.active), |el, group| {
                el.opacity(0.)
                    .group_hover(group, |style| style.opacity(1.))
                    .focus(|style| style.opacity(1.))
            })
            .when_some(self.focus_handle, |el, focus| {
                el.track_focus(&focus).focus_visible(move |style| {
                    // A spread shadow shows through a transparent ghost button.
                    // Keep the ring outside the text and icon.
                    let style = if bg.a == 0. { style.bg(t.background) } else { style };
                    style.shadow(vec![
                        BoxShadow::new(px(0.), px(0.), t.ring).spread_radius(px(2.0)),
                    ])
                })
            })
            .when(!self.wrap_label, |button| button.h(h))
            .when(self.wrap_label, |button| {
                button.min_h(h).max_w_full().min_w_0().py(px(6.))
            })
            .when_some(self.min_width, |button, width| button.min_w(width))
            .when_some(self.width_override, |button, width| button.w(width))
            .rounded(radius)
            .flex()
            .flex_row()
            .when(self.variant == NcButtonVariant::VaultHeader && crate::i18n::Messages::current(_cx).is_rtl(), |row| row.flex_row_reverse())
            .items_center()
            .justify_center()
            .gap(self.gap_override.unwrap_or_else(|| px(if vault_header { 8.0 } else { 6.0 })))
            .text_size(self.font_size_override.unwrap_or_else(|| px(self.size.font_size_px())))
            .font_weight(FontWeight::MEDIUM)
            .bg(bg)
            .text_color(text_color)
            .when(self.size.is_icon_only(), |this| this.w(h).flex_shrink_0())
            .when(!self.size.is_icon_only(), |this| {
                this.px(px(if vault_header { 12.0 } else { self.size.horizontal_padding_px() }))
            })
            .when(self.full_width, |this| this.w_full())
            .when_some(border_color, |this, bc| this.border_1().border_color(bc))
            .when(self.disabled, |this| {
                this.opacity(0.5).cursor_default()
            })
            .when(!self.disabled, |this| {
                this.cursor_pointer()
                    .hover(move |s| s.bg(hover_bg).text_color(hover_text))
            })
            .when(self.loading, |this| {
                this.child(Icon::new(IconName::LoaderCircle).size(px(14.)).with_animation(
                    "button-spinner",
                    Animation::new(std::time::Duration::from_secs(1)).repeat(),
                    |icon, phase| icon.transform(Transformation::rotate(percentage(phase))),
                ))
            })
            .when_some(self.leading_icon.filter(|_| !self.loading), |this, icon| {
                this.child(Icon::new(icon).size(icon_sz))
            })
            .when_some(self.label, |this, label| {
                this.child(
                    div()
                        .when(self.wrap_label, |text| text.min_w_0().whitespace_normal())
                        .when(!self.wrap_label, |text| text.truncate())
                        .child(label),
                )
            })
            .children(self.content)
            .when_some(self.trailing_icon, |this, icon| {
                this.child(Icon::new(icon).size(icon_sz))
            });

        if !self.disabled {
            if let Some(handler) = self.on_click {
                el = el.on_click(move |ev, window, cx| handler(ev, window, cx));
            }
        }

        if named && self.disabled {
            use gpui_kit::base::A11yDisabledExt as _;
            el.test_support().a11y_disabled(true).into_any_element()
        } else if named {
            el.test_support().into_any_element()
        } else {
            el.into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{NcButtonSize, NcButtonVariant};

    #[test]
    fn button_sizes_match_official_spec() {
        assert_eq!(NcButtonSize::Default.height_px(), 40.0);
        assert_eq!(NcButtonSize::Sm.height_px(), 36.0);
        assert_eq!(NcButtonSize::Compact.height_px(), 32.0);
        assert_eq!(NcButtonSize::Xs.height_px(), 28.0);
        assert_eq!(NcButtonSize::Lg.height_px(), 44.0);
        assert_eq!(NcButtonSize::Icon.height_px(), 40.0);
        assert_eq!(NcButtonSize::IconSm.height_px(), 32.0);
        assert_eq!(NcButtonSize::IconXs.height_px(), 28.0);
        assert!(NcButtonSize::IconSm.is_icon_only());
        assert!(!NcButtonSize::Sm.is_icon_only());
    }

    #[test]
    fn vault_header_variant_is_distinct() {
        assert_ne!(NcButtonVariant::VaultHeader, NcButtonVariant::Secondary);
        assert_ne!(NcButtonVariant::VaultHeader, NcButtonVariant::Outline);
        assert_ne!(NcButtonVariant::VaultHeader, NcButtonVariant::Ghost);
    }
}
