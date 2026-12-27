//! Official Netcatty Vault layout & icon primitives:
//! - `NcVaultPageHeader` (`min-h(56px) px(16px) py(8px)`)
//! - `NcVaultEntityIcon` (`44×44` `Lg` / `32×32` `Sm` `rounded(RADIUS_XL)` semantic color wells)

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::tokens::{MONO_FONT_FAMILY, RADIUS_MD, RADIUS_XL, UiTokens, tabular_numbers};

/// Grid auto-placement is always physical left to right. Pad the last
/// visual row before reversing so its first host stays on the right.
pub fn grid_row(mut children: Vec<AnyElement>, columns: usize, rtl: bool) -> Div {
    if rtl {
        debug_assert!(children.len() <= columns);
        children.resize_with(columns.max(children.len()), || div().into_any_element());
        children.reverse();
    }
    div().w_full().grid().grid_cols(columns as u16).gap(px(12.)).children(children)
}

/// Transparent so the page surface owns the top corners, even when actions wrap.
pub fn vault_toolbar(border: Hsla) -> Div {
    div()
        .w_full()
        .min_h(px(56.0))
        .border_b_1()
        .border_color(border.alpha(0.40))
        .px(px(16.0))
        .py(px(8.0))
        .flex_shrink_0()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_x(px(12.0))
        .gap_y(px(8.0))
}

/// Shared by the search field, split buttons and regular Vault actions.
pub fn toolbar_fill(foreground: Hsla, highlighted: bool) -> Hsla {
    foreground.alpha(if highlighted { 0.11 } else { 0.06 })
}

/// Flat Vault toolbar tab / filter button matching `VaultSearch` and `VaultHeader` buttons.
pub fn vault_toolbar_tab(
    id: impl Into<ElementId>,
    tokens: &UiTokens,
    active: bool,
    icon: Option<IconName>,
    label: impl Into<SharedString>,
    count: Option<usize>,
) -> Stateful<Div> {
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let hover = toolbar_fill(fg, true);
    let label: SharedString = label.into();
    div()
        .id(id)
        .h(px(40.0))
        .px(px(12.0))
        .rounded(px(RADIUS_MD))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .flex_shrink_0()
        .cursor_pointer()
        .text_size(px(13.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if active { tokens.primary } else { muted })
        .when(active, |el| el.bg(tokens.primary.alpha(0.12)))
        .when(!active, |el| {
            el.bg(toolbar_fill(fg, false))
                .hover(move |s| s.bg(hover).text_color(fg))
        })
        .when_some(icon, |el, icon| el.child(Icon::new(icon).size(px(15.0))))
        .child(label)
        .when_some(count, |el, n| {
            el.child(
                div()
                    .font_family(MONO_FONT_FAMILY)
                    .font_features(tabular_numbers())
                    .text_size(px(10.0))
                    .opacity(0.75)
                    .child(n.to_string()),
            )
        })
}

/// Official Vault subpage header (`min-h-[56px] px-4 py-2`).
#[derive(IntoElement)]
pub struct NcVaultPageHeader {
    tokens: UiTokens,
    title: SharedString,
    subtitle: Option<SharedString>,
    leading: Option<AnyElement>,
    search_slot: Option<AnyElement>,
    actions: Vec<AnyElement>,
}

impl NcVaultPageHeader {
    pub fn new(title: impl Into<SharedString>, tokens: &UiTokens) -> Self {
        Self {
            tokens: *tokens,
            title: title.into(),
            subtitle: None,
            leading: None,
            search_slot: None,
            actions: Vec::new(),
        }
    }

    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    pub fn leading(mut self, element: impl IntoElement) -> Self {
        self.leading = Some(element.into_any_element());
        self
    }

    pub fn search(mut self, element: impl IntoElement) -> Self {
        self.search_slot = Some(element.into_any_element());
        self
    }

    pub fn action(mut self, element: impl IntoElement) -> Self {
        self.actions.push(element.into_any_element());
        self
    }
}

impl RenderOnce for NcVaultPageHeader {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        // Transparent background (no unrounded opaque rect at (0,0)) so the parent rounded-xl
        // `vault-surface` clips cleanly with zero top-left/top-right square corner leak.
        vault_toolbar(t.border)
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .min_w_0()
                    .when_some(self.leading, |this, el| this.child(el))
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(15.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.foreground)
                                    .truncate()
                                    .child(self.title),
                            )
                            .when_some(self.subtitle, |this, sub| {
                                this.child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(t.muted_foreground)
                                        .truncate()
                                        .child(sub),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .flex_shrink_0()
                    .when_some(self.search_slot, |this, s| this.child(s))
                    .children(self.actions),
            )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NcEntityIconSize {
    /// `44×44px` card/grid entity icon well (`rounded-xl`).
    #[default]
    Lg,
    /// `32×32px` list-row entity icon well (`rounded-xl`, `VaultEntityIcon.tsx:14`).
    Sm,
}

impl NcEntityIconSize {
    pub const fn box_px(self) -> f32 {
        match self {
            Self::Lg => 44.0,
            Self::Sm => 32.0,
        }
    }

    pub const fn glyph_px(self) -> f32 {
        match self {
            Self::Lg => 20.0,
            Self::Sm => 15.0,
        }
    }

    pub const fn radius_px(self) -> f32 {
        match self {
            Self::Lg | Self::Sm => RADIUS_XL,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NcEntityIconTone {
    Primary,
    Emerald,
    Amber,
    Rose,
    Sky,
    Violet,
    Cyan,
    Teal,
    /// `bg-sky-600 text-white dark:bg-sky-400 dark:text-slate-950` (`VaultEntityIcon.tsx:23`).
    ProxySocks,
    /// `bg-violet-600 text-white dark:bg-violet-400 dark:text-slate-950` (`VaultEntityIcon.tsx:24`).
    ProxyCommand,
    Muted,
    Custom(Hsla),
}

impl NcEntityIconTone {
    /// Solid high-contrast light/dark `(background, foreground)` fill pair (`VaultEntityIcon.tsx:16-24`).
    pub fn resolve_colors(self, t: &UiTokens) -> (Hsla, Hsla) {
        let dark_glyph = Hsla::from(rgb(0x020617));
        let light_glyph = Hsla::from(rgb(0xFFFFFF));
        let glyph = if t.is_dark { dark_glyph } else { light_glyph };
        match self {
            Self::Primary => (t.primary, t.primary_foreground),
            Self::Emerald => (Hsla::from(rgb(if t.is_dark { 0x34D399 } else { 0x059669 })), glyph),
            Self::Amber => (Hsla::from(rgb(if t.is_dark { 0xFBBF24 } else { 0xD97706 })), glyph),
            Self::Rose => (Hsla::from(rgb(if t.is_dark { 0xFB7185 } else { 0xE11D48 })), glyph),
            Self::Sky => (Hsla::from(rgb(if t.is_dark { 0x38BDF8 } else { 0x0369A1 })), glyph),
            Self::Violet => (Hsla::from(rgb(if t.is_dark { 0xA78BFA } else { 0x6D28D9 })), glyph),
            Self::Cyan => (Hsla::from(rgb(if t.is_dark { 0x22D3EE } else { 0x0891B2 })), glyph),
            Self::Teal => (Hsla::from(rgb(if t.is_dark { 0x2DD4BF } else { 0x0D9488 })), glyph),
            Self::ProxySocks => {
                (Hsla::from(rgb(if t.is_dark { 0x38BDF8 } else { 0x0284C7 })), glyph)
            }
            Self::ProxyCommand => {
                (Hsla::from(rgb(if t.is_dark { 0xA78BFA } else { 0x7C3AED })), glyph)
            }
            Self::Muted => (t.secondary, t.secondary_foreground),
            Self::Custom(c) => (c, glyph),
        }
    }
}

/// Semantic rounded-xl icon well used across Hosts, Keychain, Proxies, Port Forwarding, Snippets, and Notes.
#[derive(IntoElement)]
pub struct NcVaultEntityIcon {
    tokens: UiTokens,
    icon: IconName,
    tone: NcEntityIconTone,
    size: NcEntityIconSize,
}

impl NcVaultEntityIcon {
    pub fn new(icon: IconName, tone: NcEntityIconTone, tokens: &UiTokens) -> Self {
        Self {
            tokens: *tokens,
            icon,
            tone,
            size: NcEntityIconSize::Lg,
        }
    }

    pub fn size(mut self, size: NcEntityIconSize) -> Self {
        self.size = size;
        self
    }
}

impl RenderOnce for NcVaultEntityIcon {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let (bg, fg) = self.tone.resolve_colors(&self.tokens);

        div()
            .w(px(self.size.box_px()))
            .h(px(self.size.box_px()))
            .rounded(px(self.size.radius_px()))
            .bg(bg)
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .child(
                Icon::new(self.icon)
                    .size(px(self.size.glyph_px()))
                    .text_color(fg),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn vault_entity_icon_solid_high_contrast_light_and_dark_fills() {
        let light = UiTokens::light_snow();
        let dark = UiTokens::dark_midnight();
        let white = Hsla::from(rgb(0xFFFFFF));
        let slate_950 = Hsla::from(rgb(0x020617));

        let cases = [
            (NcEntityIconTone::Sky, 0x0369A1, 0x38BDF8),
            (NcEntityIconTone::Violet, 0x6D28D9, 0xA78BFA),
            (NcEntityIconTone::Cyan, 0x0891B2, 0x22D3EE),
            (NcEntityIconTone::Teal, 0x0D9488, 0x2DD4BF),
            (NcEntityIconTone::Emerald, 0x059669, 0x34D399),
            (NcEntityIconTone::ProxySocks, 0x0284C7, 0x38BDF8),
            (NcEntityIconTone::ProxyCommand, 0x7C3AED, 0xA78BFA),
        ];
        for (tone, expected_light, expected_dark) in cases {
            let (l_bg, l_fg) = tone.resolve_colors(&light);
            assert_eq!(l_bg, Hsla::from(rgb(expected_light)));
            assert_eq!(l_bg.a, 1.0, "entity icon fill must be solid");
            assert_eq!(l_fg, white);

            let (d_bg, d_fg) = tone.resolve_colors(&dark);
            assert_eq!(d_bg, Hsla::from(rgb(expected_dark)));
            assert_eq!(d_bg.a, 1.0, "entity icon fill must be solid");
            assert_eq!(d_fg, slate_950);
        }

        assert_eq!(
            NcEntityIconTone::Primary.resolve_colors(&light),
            (light.primary, light.primary_foreground)
        );
        assert_eq!(NcEntityIconSize::Lg.box_px(), 44.0);
        assert_eq!(NcEntityIconSize::Sm.box_px(), 32.0);
        assert_eq!(NcEntityIconSize::Lg.radius_px(), RADIUS_XL);
        assert_eq!(NcEntityIconSize::Sm.radius_px(), RADIUS_XL);
    }
}
