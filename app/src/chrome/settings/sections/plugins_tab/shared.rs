//! Shared 1:1 Electron visual primitives for Settings -> Plugins:
//! - `PluginBrandIcon` (`components/plugins/PluginBrandIcon.tsx`)
//! - `PluginAuthorRow` (`components/plugins/PluginAuthorRow.tsx`)
//! - `.plugin-card` & `.plugin-marketplace-grid` (`plugin-marketplace.css`)
//! - Enabled/Disabled state pill (`PluginPackageManager.tsx`)
//! - Emerald update pill (`PluginSettingsLanding.tsx` / `PluginPackageManager.tsx`)

use std::sync::Arc;

use netcatty_domain::plugin_market::{CatalogEntry, InstalledPluginSource};

use super::super::*;
use crate::chrome::settings::LocalPluginItem;

/// Short source icon + localized label matching `PluginAuthorRow.tsx`.
pub(super) fn short_source_badge(
    source: &InstalledPluginSource,
    messages: &crate::chrome::i18n::Messages,
) -> (IconName, String) {
    match source.kind.as_str() {
        "official" if source.catalog_id().is_some() => (
            IconName::Package,
            messages
                .text("settings.plugins.sources.short.official")
                .to_owned(),
        ),
        "github" => (IconName::Globe, "GitHub".to_owned()),
        "third-party" if source.catalog_id().is_some() => (
            IconName::Globe,
            messages
                .text("settings.plugins.sources.short.thirdparty")
                .to_owned(),
        ),
        _ => (
            IconName::HardDrive,
            messages.text("settings.plugins.sources.short.local").to_owned(),
        ),
    }
}

/// Navigation, settings and both markets resolve theme icons identically.
fn theme_icon_from_manifest(icon: Option<&serde_json::Value>) -> Option<IconName> {
    let icon = icon?;
    (icon["kind"] == "theme").then(|| {
        crate::chrome::plugins::resolve_plugin_contribution_icon(icon["name"].as_str())
    })
}

/// 1:1 `PluginBrandIcon.tsx`: clean unboxed brand icon at exact Electron sizes (`32`, `40`, `48`).
pub(super) fn render_plugin_brand_icon(
    icons: Option<&[Option<Arc<gpui_kit::Image>>; 2]>,
    brand_icon: Option<&serde_json::Value>,
    dark: usize,
    size_px: f32,
    tokens: &NetcattyTokens,
) -> AnyElement {
    let container = div()
        .w(px(size_px))
        .h(px(size_px))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center();

    if let Some(theme_icon) = theme_icon_from_manifest(brand_icon) {
        return container
            .child(
                Icon::new(theme_icon)
                    .size(px(size_px * 0.85))
                    .text_color(tokens.muted_foreground),
            )
            .into_any_element();
    }

    if let Some(pair) = icons {
        if let Some(logo) = pair[dark].as_ref().or(pair[1 - dark].as_ref()) {
            return container
                .child(
                    netcatty_ui::preview::image_preview(logo.clone())
                        .size(px(size_px))
                        .object_fit(ObjectFit::Contain),
                )
                .into_any_element();
        }
    }

    container
        .child(
            Icon::new(IconName::Package)
                .size(px(size_px * 0.82))
                .text_color(tokens.muted_foreground),
        )
        .into_any_element()
}

/// 1:1 `PluginAuthorRow.tsx`:
/// `flex min-w-0 items-center gap-3 overflow-hidden text-xs text-muted-foreground`
/// Author + optional `BadgeCheck` (14px, `text-primary`) + optional source icon (12px) + short label.
pub(super) fn render_plugin_author_row(
    author: &str,
    official_maintained: bool,
    source_badge: Option<(IconName, String)>,
    tokens: &NetcattyTokens,
) -> AnyElement {
    div()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .text_size(px(12.0))
        .line_height(px(16.0))
        .text_color(tokens.muted_foreground)
        .when(!author.is_empty() || official_maintained, |el| {
            el.child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .when(!author.is_empty(), |row| {
                        row.child(div().min_w_0().truncate().child(author.to_owned()))
                    })
                    .when(official_maintained, |row| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .child(
                                    Icon::new(IconName::BadgeCheck)
                                        .size(px(14.0))
                                        .text_color(tokens.primary),
                                ),
                        )
                    }),
            )
        })
        .when_some(source_badge, |el, (icon, label)| {
            el.child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        Icon::new(icon)
                            .size(px(12.0))
                            .text_color(tokens.muted_foreground),
                    )
                    .child(label),
            )
        })
        .into_any_element()
}

/// Apply Electron `plugin-marketplace.css` `.plugin-card` surface + shadow + hover states.
pub(super) fn style_plugin_card(el: Stateful<Div>, tokens: &NetcattyTokens, is_dark: bool) -> Stateful<Div> {
    let base = el
        .w_full()
        .min_w_0()
        .min_h(px(200.0))
        .p(px(16.0))
        .rounded(px(8.0))
        .flex()
        .flex_col()
        .gap(px(12.0));

    if is_dark {
        let hover_bg = tokens.muted.alpha(0.30);
        base.bg(tokens.muted.alpha(0.20))
            .hover(move |s| s.bg(hover_bg))
    } else {
        let rest_shadow = vec![BoxShadow {
            color: tokens.foreground.alpha(0.06),
            offset: point(px(0.0), px(1.0)),
            blur_radius: px(4.0),
            spread_radius: px(0.0),
            inset: false,
        }];
        let hover_shadow = vec![BoxShadow {
            color: tokens.foreground.alpha(0.09),
            offset: point(px(0.0), px(2.0)),
            blur_radius: px(8.0),
            spread_radius: px(0.0),
            inset: false,
        }];
        base.bg(tokens.card)
            .border_1()
            .border_color(tokens.border.alpha(0.35))
            .shadow(rest_shadow)
            .hover(move |s| s.shadow(hover_shadow.clone()))
    }
}

/// Responsive CSS `grid-template-columns: repeat(auto-fill, minmax(min(100%, 280px), 1fr))`
/// computed from the Settings window viewport width.
pub(super) fn render_plugin_card_grid(
    cards: Vec<AnyElement>,
    window: &Window,
    gap_px: f32,
) -> Div {
    let dialog_w = (f32::from(window.viewport_size().width) - 32.0).clamp(320.0, 1180.0);
    let inner_w = (dialog_w - 48.0).max(280.0);
    let cols = (((inner_w + gap_px) / (280.0 + gap_px)).floor() as usize).clamp(1, 3);

    let mut grid = div().w_full().flex().flex_col().gap(px(gap_px));
    let mut iter = cards.into_iter();
    loop {
        let mut row_items: Vec<AnyElement> = Vec::with_capacity(cols);
        for _ in 0..cols {
            if let Some(card) = iter.next() {
                row_items.push(card);
            }
        }
        if row_items.is_empty() {
            break;
        }
        let mut row = div().w_full().flex().flex_row().gap(px(gap_px));
        for idx in 0..cols {
            if idx < row_items.len() {
                let item = std::mem::replace(&mut row_items[idx], div().into_any_element());
                row = row.child(div().flex_1().min_w_0().child(item));
            } else {
                row = row.child(div().flex_1().min_w_0());
            }
        }
        grid = grid.child(row);
    }
    grid
}

/// Exact Electron `PluginPackageManager.tsx` state pill toggle (`h-7 rounded-full px-3 text-xs`).
pub(super) fn render_state_pill_button(
    id: SharedString,
    debug_sel: String,
    enabled: bool,
    label: String,
    tokens: &NetcattyTokens,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let (bg, hover_bg, fg, hover_fg) = if enabled {
        // color-mix(in srgb, primary 40%, foreground)
        let mixed = Hsla {
            h: tokens.primary.h,
            s: tokens.primary.s * 0.55,
            l: (tokens.primary.l * 0.45 + tokens.foreground.l * 0.55).clamp(0.0, 1.0),
            a: 1.0,
        };
        (
            tokens.primary.alpha(0.10),
            tokens.primary.alpha(0.15),
            mixed,
            mixed,
        )
    } else {
        (
            tokens.muted.alpha(0.60),
            tokens.muted,
            tokens.muted_foreground,
            tokens.foreground,
        )
    };

    div()
        .id(id)
        .debug_selector(move || debug_sel.clone())
        .h(px(28.0))
        .px(px(12.0))
        .flex_shrink_0()
        .rounded_full()
        .bg(bg)
        .hover(move |s| s.bg(hover_bg).text_color(hover_fg))
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .child(label)
        .on_click(on_click)
        .into_any_element()
}

/// Exact Electron emerald update pill button (`h-5` compact or `h-7` detail header).
pub(super) fn render_update_pill(
    id: SharedString,
    debug_sel: String,
    label: String,
    is_updating: bool,
    disabled: bool,
    detail_size: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let height = if detail_size { 28.0 } else { 20.0 };
    let px_pad = if detail_size { 12.0 } else { 8.0 };
    let font_size = if detail_size { 12.0 } else { 11.0 };
    let icon_size = if detail_size { 12.0 } else { 11.0 };

    div()
        .id(id)
        .debug_selector(move || debug_sel.clone())
        .h(px(height))
        .px(px(px_pad))
        .flex_shrink_0()
        .rounded_full()
        .bg(if disabled {
            Hsla::from(rgb(0x059669)).opacity(0.5)
        } else {
            Hsla::from(rgb(0x059669))
        })
        .hover(move |s| {
            if disabled {
                s
            } else {
                s.bg(rgb(0x10b981))
            }
        })
        .cursor(if disabled {
            CursorStyle::Arrow
        } else {
            CursorStyle::PointingHand
        })
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .text_size(px(font_size))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(0xffffff))
        .child(
            Icon::new(if is_updating {
                IconName::LoaderCircle
            } else {
                IconName::ArrowUp
            })
            .size(px(icon_size))
            .text_color(rgb(0xffffff)),
        )
        .child(label)
        .on_click(move |ev, window, cx| {
            cx.stop_propagation();
            if !disabled {
                on_click(ev, window, cx);
            }
        })
        .into_any_element()
}

/// 3-line description preview matching Tailwind `line-clamp-3`.
pub(super) fn clamp_three_lines(text: &str) -> String {
    let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.chars().count() > 140 {
        let s: String = normalized.chars().take(137).collect();
        format!("{s}…")
    } else {
        normalized
    }
}

/// Reuse only metadata for the exact archive installed from this market.
pub(super) fn find_catalog_entry_for_installed<'a>(
    view: &'a SettingsWindowView,
    plugin: &LocalPluginItem,
) -> Option<&'a CatalogEntry> {
    view.active_catalog_entry(&plugin.source, &plugin.id)
        .filter(|entry| {
            entry.matches_package(
                &plugin.id,
                &plugin.version,
                &plugin.archive_sha256,
                &plugin.manifest_sha256,
            )
        })
}

pub(super) fn is_official_maintained(
    source: &InstalledPluginSource,
    entry: Option<&CatalogEntry>,
) -> bool {
    entry.is_some_and(|e| {
        e.officially_maintained(&source.id, source.origin.as_deref().unwrap_or_default())
    })
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn theme_icon_uses_manifest_and_never_infers_from_plugin_id() {
    use serde_json::json;
    let theme = json!({"id":"org.example.theme","icon":{"kind":"theme","name":"palette"}});
    assert!(matches!(
        theme_icon_from_manifest(theme.get("icon")),
        Some(IconName::Palette)
    ));
    let archive = json!({"id":"org.example.theme","icon":{"kind":"asset","name":"palette"}});
    assert!(theme_icon_from_manifest(archive.get("icon")).is_none());
    assert!(theme_icon_from_manifest(None).is_none());
}
