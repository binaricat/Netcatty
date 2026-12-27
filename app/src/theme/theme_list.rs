//! Verbatim GPUI port of official `components/ThemeList.tsx` and `components/ThemeSelectPanel.tsx`.
//!
//! Renders the real built-in 198-theme catalog (184 user-visible in manual mode, or 124
//! UI-matched in follow-app mode) plus custom themes, search/filter/favorite toggles,
//! optional Auto entry, hidden UI-match notice, and deleted custom theme notice.

#![allow(dead_code)]

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::OnceLock;

use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_domain::appearance::{
    is_ui_match_terminal_theme_id, TerminalTheme as DomainTerminalTheme, TerminalThemeType,
    TERMINAL_THEME_AUTO,
};
use netcatty_terminal::themes::{
    all_themes, parse_hex_hsla, user_visible_themes, TerminalTheme as RendererTerminalTheme,
};

use super::terminal_appearance::domain_to_renderer_theme;
use super::NetcattyTokens;

/// Callback invoked when a user selects a theme ID in `ThemeList` or `ThemeSelectPanel`.
pub type ThemeSelectCallback = Rc<dyn Fn(String, &mut Window, &mut App)>;

/// Optional callback invoked when toggling a favorite theme ID.
pub type ThemeFavoriteCallback = Rc<dyn Fn(String, &mut Window, &mut App)>;

/// Optional callback invoked when clicking Edit on a custom theme row.
pub type ThemeEditCallback = Rc<dyn Fn(String, &mut Window, &mut App)>;

/// Pre-parsed 4-color swatch values (`bg`, `ansi[2]`, `ansi[4]`, `ansi[3]`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SwatchColors {
    pub bg: Hsla,
    pub green: Hsla,
    pub blue: Hsla,
    pub yellow: Hsla,
}

fn parse_swatch_colors(theme: &RendererTerminalTheme) -> SwatchColors {
    SwatchColors {
        bg: parse_hex_hsla(&theme.background).unwrap_or_else(|| rgb(0x0d1117).into()),
        green: parse_hex_hsla(&theme.ansi[2]).unwrap_or_else(|| rgb(0x3fb950).into()),
        blue: parse_hex_hsla(&theme.ansi[4]).unwrap_or_else(|| rgb(0x58a6ff).into()),
        yellow: parse_hex_hsla(&theme.ansi[3]).unwrap_or_else(|| rgb(0xd29922).into()),
    }
}

fn builtin_swatch_cache() -> &'static HashMap<&'static str, SwatchColors> {
    static CACHE: OnceLock<HashMap<&'static str, SwatchColors>> = OnceLock::new();
    CACHE.get_or_init(|| {
        all_themes()
            .iter()
            .map(|t| (t.id.as_str(), parse_swatch_colors(t)))
            .collect()
    })
}

/// Lookup cached `SwatchColors` for any theme (O(1) cached hit for built-in themes,
/// fallback parse only for custom themes).
pub fn swatch_colors_for_theme(theme: &RendererTerminalTheme) -> SwatchColors {
    builtin_swatch_cache()
        .get(theme.id.as_str())
        .copied()
        .unwrap_or_else(|| parse_swatch_colors(theme))
}

/// Borrow a built-in theme by ID with zero cloning.
pub fn builtin_theme_ref_by_id(id: &str) -> Option<&'static RendererTerminalTheme> {
    all_themes().iter().find(|t| t.id == id)
}

/// Persisted virtualized scroll state for `render_theme_list`.
pub struct ThemeListVirtualState {
    list: ListState,
    fingerprint: u64,
    count: usize,
}

impl Default for ThemeListVirtualState {
    fn default() -> Self {
        Self::new()
    }
}

impl ThemeListVirtualState {
    pub fn new() -> Self {
        Self {
            list: ListState::new(0, ListAlignment::Top, px(208.0))
                .with_uniform_item_height(px(56.0)),
            fingerprint: 0,
            count: 0,
        }
    }

    fn sync(&mut self, row_count: usize, fingerprint: u64) -> ListState {
        if self.fingerprint != fingerprint || self.count != row_count {
            self.list.reset_with_uniform_height(row_count, px(56.0));
            self.fingerprint = fingerprint;
            self.count = row_count;
        }
        self.list.clone()
    }
}

#[derive(Default)]
struct ThemeListWindowStates(HashMap<(WindowId, &'static str), ThemeListVirtualState>);
impl Global for ThemeListWindowStates {}

/// Borrow or initialize a persisted `ThemeListVirtualState` keyed by `(WindowId, key)`
/// for call sites that do not receive `&mut Window` (e.g. `HostAsideSubPanel`).
pub fn with_window_theme_list_state<R>(
    window_id: WindowId,
    key: &'static str,
    cx: &mut App,
    f: impl FnOnce(&mut ThemeListVirtualState) -> R,
) -> R {
    let states = cx.default_global::<ThemeListWindowStates>();
    if states.0.len() > 32 && !states.0.contains_key(&(window_id, key)) {
        states.0.clear();
    }
    let entry = states
        .0
        .entry((window_id, key))
        .or_insert_with(ThemeListVirtualState::new);
    f(entry)
}

/// Props matching official `ThemeListProps` plus search/favorites filtering.
#[derive(Debug, Clone)]
pub struct ThemeListProps {
    pub selected_theme_id: String,
    pub filter_type: Option<TerminalThemeType>,
    pub show_auto_option: bool,
    pub search_query: String,
    pub favorites_only: bool,
    pub favorite_ids: Vec<String>,
    pub custom_themes: Vec<DomainTerminalTheme>,
}

impl Default for ThemeListProps {
    fn default() -> Self {
        Self {
            selected_theme_id: "netcatty-dark".to_string(),
            filter_type: None,
            show_auto_option: false,
            search_query: String::new(),
            favorites_only: false,
            favorite_ids: Vec::new(),
            custom_themes: Vec::new(),
        }
    }
}

/// Partitioned sections computed from `ThemeListProps` (pure helper for UI & unit tests).
/// Built-in themes are borrowed `&'static` references (zero per-frame struct/String cloning).
#[derive(Debug, Clone)]
pub struct ThemeListSections {
    pub hidden_selected_theme: Option<&'static RendererTerminalTheme>,
    pub deleted_selected_theme_id: Option<String>,
    pub dark_themes: Vec<&'static RendererTerminalTheme>,
    pub light_themes: Vec<&'static RendererTerminalTheme>,
    pub custom_themes: Vec<RendererTerminalTheme>,
}

/// Compute exact visible sections matching `components/ThemeList.tsx:66-92`.
pub fn compute_theme_list_sections(props: &ThemeListProps) -> ThemeListSections {
    let query = props.search_query.trim().to_ascii_lowercase();
    let fav_set: Option<HashSet<&str>> = props
        .favorites_only
        .then(|| props.favorite_ids.iter().map(String::as_str).collect());
    let matches_filter = |id: &str, name: &str| -> bool {
        if let Some(ref favs) = fav_set {
            if !favs.contains(id) {
                return false;
            }
        }
        if query.is_empty() {
            return true;
        }
        name.to_ascii_lowercase().contains(&query) || id.to_ascii_lowercase().contains(&query)
    };

    let selected = props.selected_theme_id.as_str();
    let known_builtin = builtin_theme_ref_by_id(selected);
    let is_known_custom = props.custom_themes.iter().any(|t| t.id == selected);

    let deleted_selected_theme_id = if !selected.is_empty()
        && selected != TERMINAL_THEME_AUTO
        && !is_ui_match_terminal_theme_id(selected)
        && known_builtin.is_none()
        && !is_known_custom
    {
        Some(selected.to_string())
    } else {
        None
    };

    let hidden_selected_theme = if is_ui_match_terminal_theme_id(selected) {
        known_builtin
    } else {
        None
    };

    let visible = user_visible_themes();
    let dark_themes =
        if props.filter_type.is_none() || props.filter_type == Some(TerminalThemeType::Dark) {
            visible
                .iter()
                .filter(|t| t.is_dark && matches_filter(&t.id, &t.name))
                .collect()
        } else {
            Vec::new()
        };

    let light_themes =
        if props.filter_type.is_none() || props.filter_type == Some(TerminalThemeType::Light) {
            visible
                .iter()
                .filter(|t| !t.is_dark && matches_filter(&t.id, &t.name))
                .collect()
        } else {
            Vec::new()
        };

    let custom_themes = props
        .custom_themes
        .iter()
        .filter(|t| {
            let polarity_ok = props.filter_type.is_none_or(|ft| ft == t.theme_type);
            polarity_ok && matches_filter(&t.id, &t.name)
        })
        .map(domain_to_renderer_theme)
        .collect();

    ThemeListSections {
        hidden_selected_theme,
        deleted_selected_theme_id,
        dark_themes,
        light_themes,
        custom_themes,
    }
}

/// Render the official 3-bar color swatch preview from pre-parsed `SwatchColors`.
pub fn render_theme_swatch_colors(
    colors: SwatchColors,
    border_color: Hsla,
    width: f32,
    height: f32,
) -> Div {
    let compact = width <= 32.0;
    let square = width == 32. && height == 32.;
    let (bar_height, green_width, blue_width, yellow_width) = if square {
        (4., 12., 20., 8.)
    } else if compact {
        (2., 10., 16., 6.)
    } else {
        (4., 16., 24., 12.)
    };

    div()
        .w(px(width))
        .h(px(height))
        .flex_shrink_0()
        .rounded(px(if square { 6. } else { 4. }))
        .bg(colors.bg)
        .border(px(if compact && !square { 0.5 } else { 1. }))
        .border_color(border_color)
        .pl(px(if compact { 4. } else { 6. }))
        .flex()
        .flex_col()
        .justify_center()
        .items_start()
        .gap(px(2.0))
        .child(
            div()
                .h(px(bar_height))
                .w(px(green_width))
                .rounded_full()
                .bg(colors.green),
        )
        .child(
            div()
                .h(px(bar_height))
                .w(px(blue_width))
                .rounded_full()
                .bg(colors.blue),
        )
        .child(
            div()
                .h(px(bar_height))
                .w(px(yellow_width))
                .rounded_full()
                .bg(colors.yellow),
        )
}

/// Render the official 3-bar color swatch preview (`ThemeList.tsx:33-40` & `ThemeSidePanel.tsx:57-64`).
pub fn render_theme_swatch(
    theme: &RendererTerminalTheme,
    border_color: Hsla,
    width: f32,
    height: f32,
) -> Div {
    render_theme_swatch_colors(swatch_colors_for_theme(theme), border_color, width, height)
}

fn theme_choice(id: String, theme_id: String, select: ThemeSelectCallback) -> Stateful<Div> {
    let keyboard_select = select.clone();
    let keyboard_id = theme_id.clone();
    div()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id.clone())
        .tab_index(0)
        .on_click(move |_, w, cx| select(theme_id.clone(), w, cx))
        .on_key_down(move |event, w, cx| {
            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                cx.stop_propagation();
                w.prevent_default();
                keyboard_select(keyboard_id.clone(), w, cx);
            }
        })
}

enum ThemeListRow {
    Auto,
    HiddenNotice(&'static RendererTerminalTheme),
    MissingNotice(String),
    SectionHeader {
        title: String,
        top_gap: bool,
    },
    BuiltinTheme {
        section_id: &'static str,
        section_idx: usize,
        theme: &'static RendererTerminalTheme,
        swatch: SwatchColors,
    },
    CustomTheme {
        section_idx: usize,
        theme: RendererTerminalTheme,
        swatch: SwatchColors,
    },
    EmptyNotice,
}

fn flatten_theme_list_rows(
    props: &ThemeListProps,
    sections: ThemeListSections,
    messages: netcatty_ui::i18n::Messages,
) -> (Vec<ThemeListRow>, u64) {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    props.show_auto_option.hash(&mut hasher);
    props.filter_type.hash(&mut hasher);
    props.search_query.trim().hash(&mut hasher);
    props.favorites_only.hash(&mut hasher);
    if props.favorites_only {
        props.favorite_ids.hash(&mut hasher);
    }
    sections
        .hidden_selected_theme
        .map(|t| t.id.as_str())
        .hash(&mut hasher);
    sections.deleted_selected_theme_id.hash(&mut hasher);
    sections.dark_themes.len().hash(&mut hasher);
    sections.light_themes.len().hash(&mut hasher);
    sections.custom_themes.len().hash(&mut hasher);
    for custom in &sections.custom_themes {
        custom.id.hash(&mut hasher);
    }
    let fingerprint = hasher.finish();

    let mut rows = Vec::with_capacity(
        sections.dark_themes.len() + sections.light_themes.len() + sections.custom_themes.len() + 6,
    );

    if props.show_auto_option {
        rows.push(ThemeListRow::Auto);
    }
    if let Some(hidden) = sections.hidden_selected_theme {
        rows.push(ThemeListRow::HiddenNotice(hidden));
    }
    if let Some(missing_id) = sections.deleted_selected_theme_id {
        rows.push(ThemeListRow::MissingNotice(missing_id));
    }

    let mut had_section = false;
    if !sections.dark_themes.is_empty() {
        rows.push(ThemeListRow::SectionHeader {
            title: messages
                .text("settings.terminal.themeModal.darkThemes")
                .to_uppercase(),
            top_gap: false,
        });
        for (idx, theme) in sections.dark_themes.into_iter().enumerate() {
            rows.push(ThemeListRow::BuiltinTheme {
                section_id: "dark",
                section_idx: idx,
                swatch: swatch_colors_for_theme(theme),
                theme,
            });
        }
        had_section = true;
    }

    if !sections.light_themes.is_empty() {
        rows.push(ThemeListRow::SectionHeader {
            title: messages
                .text("settings.terminal.themeModal.lightThemes")
                .to_uppercase(),
            top_gap: had_section,
        });
        for (idx, theme) in sections.light_themes.into_iter().enumerate() {
            rows.push(ThemeListRow::BuiltinTheme {
                section_id: "light",
                section_idx: idx,
                swatch: swatch_colors_for_theme(theme),
                theme,
            });
        }
        had_section = true;
    }

    if !sections.custom_themes.is_empty() {
        rows.push(ThemeListRow::SectionHeader {
            title: messages.text("terminal.customTheme.section").to_uppercase(),
            top_gap: had_section,
        });
        for (idx, theme) in sections.custom_themes.into_iter().enumerate() {
            let swatch = parse_swatch_colors(&theme);
            rows.push(ThemeListRow::CustomTheme {
                section_idx: idx,
                theme,
                swatch,
            });
        }
        had_section = true;
    }

    if !had_section {
        rows.push(ThemeListRow::EmptyNotice);
    }

    (rows, fingerprint)
}

#[allow(clippy::too_many_arguments)]
fn render_theme_item_row(
    id_prefix: &'static str,
    section_id: &'static str,
    section_idx: usize,
    theme: &RendererTerminalTheme,
    swatch: SwatchColors,
    is_custom_section: bool,
    is_selected: bool,
    is_fav: bool,
    fg: Hsla,
    muted: Hsla,
    primary: Hsla,
    hover_bg: Hsla,
    active_bg: Hsla,
    border: Hsla,
    on_select: ThemeSelectCallback,
    on_toggle_favorite: Option<ThemeFavoriteCallback>,
    on_edit_custom: Option<ThemeEditCallback>,
) -> AnyElement {
    let theme_id = theme.id.clone();
    let fav_id = theme.id.clone();
    let edit_id = theme.id.clone();
    let subtitle = if theme.is_dark { "Dark" } else { "Light" };
    let row_id = format!("{id_prefix}-theme-{}", theme.id);
    let edit_cb = if is_custom_section {
        on_edit_custom
    } else {
        None
    };

    div()
        .w_full()
        .when(section_idx > 0, |wrap| wrap.pt(px(4.0)))
        .child(
            theme_choice(row_id, theme_id, on_select)
                .w_full()
                .px(px(12.0))
                .py(px(10.0))
                .cursor_pointer()
                .bg(if is_selected {
                    active_bg
                } else {
                    Hsla::transparent_black()
                })
                .hover(move |s| {
                    if is_selected {
                        s.bg(active_bg)
                    } else {
                        s.bg(hover_bg)
                    }
                })
                .flex()
                .items_center()
                .gap(px(12.0))
                .child(render_theme_swatch_colors(swatch, border, 48.0, 32.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(14.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if is_selected { primary } else { fg })
                                .truncate()
                                .child(theme.name.clone()),
                        )
                        .child(div().text_size(px(10.0)).text_color(muted).child(subtitle)),
                )
                .when_some(on_toggle_favorite, |el, cb| {
                    let star_color = if is_fav {
                        rgb(0xfbbf24).into()
                    } else {
                        muted.alpha(0.45)
                    };
                    el.child(
                        div()
                            .id(SharedString::from(format!(
                                "{id_prefix}-{section_id}-fav-{section_idx}"
                            )))
                            .w(px(22.0))
                            .h(px(22.0))
                            .rounded(px(4.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover_bg))
                            .on_click(move |_, window, cx| {
                                cx.stop_propagation();
                                cb(fav_id.clone(), window, cx);
                            })
                            .child(
                                Icon::new(IconName::Star)
                                    .size(px(12.0))
                                    .text_color(star_color),
                            ),
                    )
                })
                .when_some(edit_cb, |el, cb| {
                    el.child(
                        div()
                            .id(SharedString::from(format!(
                                "{id_prefix}-{section_id}-edit-{section_idx}"
                            )))
                            .w(px(22.0))
                            .h(px(22.0))
                            .rounded(px(4.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover_bg))
                            .on_click(move |_, window, cx| {
                                cx.stop_propagation();
                                cb(edit_id.clone(), window, cx);
                            })
                            .child(
                                Icon::new(IconName::Pencil).size(px(11.0)).text_color(muted),
                            ),
                    )
                })
                .when(is_selected, |el| {
                    el.child(
                        Icon::new(IconName::Check)
                            .size(px(16.0))
                            .text_color(primary),
                    )
                }),
        )
        .into_any_element()
}

/// Render virtualized `ThemeList` matching `components/ThemeList.tsx`.
#[allow(clippy::too_many_arguments)]
pub fn render_theme_list(
    id_prefix: &'static str,
    tokens: &NetcattyTokens,
    props: &ThemeListProps,
    scroll_state: &mut ThemeListVirtualState,
    on_select: ThemeSelectCallback,
    on_toggle_favorite: Option<ThemeFavoriteCallback>,
    on_edit_custom: Option<ThemeEditCallback>,
    messages: netcatty_ui::i18n::Messages,
) -> AnyElement {
    let sections = compute_theme_list_sections(props);
    let (rows, fingerprint) = flatten_theme_list_rows(props, sections, messages);
    let list_state = scroll_state.sync(rows.len(), fingerprint);
    let rows = Rc::new(rows);
    let selected_id = Rc::new(props.selected_theme_id.clone());
    let favorite_set: Rc<HashSet<String>> =
        Rc::new(props.favorite_ids.iter().cloned().collect());
    let is_auto_selected = props.selected_theme_id == TERMINAL_THEME_AUTO;
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let primary = tokens.primary;
    let hover_bg = tokens.muted;
    let active_bg = primary.alpha(0.1);
    let border = tokens.border.alpha(0.5);
    let notice_border = tokens.border.alpha(0.6);
    let notice_bg = tokens.muted.alpha(0.3);
    let auto_grad_start = tokens.muted;
    let auto_grad_end = tokens.background;
    let thumb_bg = tokens.muted_foreground.alpha(0.38);
    let thumb_hover = tokens.muted_foreground.alpha(0.55);

    let list_el = list(list_state.clone(), move |ix, _window, _cx| {
        let Some(row) = rows.get(ix) else {
            return div().into_any_element();
        };
        match row {
            ThemeListRow::Auto => div()
                .w_full()
                .pb(px(12.0))
                .child(
                    theme_choice(
                        format!("{id_prefix}-auto"),
                        TERMINAL_THEME_AUTO.into(),
                        on_select.clone(),
                    )
                    .w_full()
                    .px(px(12.0))
                    .py(px(10.0))
                    .rounded(px(6.0))
                    .cursor_pointer()
                    .bg(if is_auto_selected {
                        active_bg
                    } else {
                        Hsla::transparent_black()
                    })
                    .hover(move |s| {
                        if is_auto_selected {
                            s.bg(active_bg)
                        } else {
                            s.bg(hover_bg)
                        }
                    })
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .w(px(48.0))
                            .h(px(32.0))
                            .flex_shrink_0()
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(border)
                            .bg(linear_gradient(
                                135.,
                                linear_color_stop(auto_grad_start, 0.),
                                linear_color_stop(auto_grad_end, 1.),
                            ))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(IconName::WandSparkles)
                                    .size(px(14.0))
                                    .text_color(muted),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if is_auto_selected { primary } else { fg })
                                    .truncate()
                                    .child(messages.text("settings.terminal.theme.auto")),
                            )
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .text_color(muted)
                                    .truncate()
                                    .child(messages.text("settings.terminal.theme.autoDesc")),
                            ),
                    )
                    .when(is_auto_selected, |el| {
                        el.child(
                            Icon::new(IconName::Check)
                                .size(px(16.0))
                                .text_color(primary),
                        )
                    }),
                )
                .into_any_element(),

            ThemeListRow::HiddenNotice(hidden) => div()
                .w_full()
                .pb(px(16.0))
                .child(
                    div()
                        .debug_selector(move || format!("{id_prefix}-hidden"))
                        .px(px(12.0))
                        .py(px(10.0))
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(notice_border)
                        .bg(notice_bg)
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(10.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(muted)
                                .child(messages.text("terminal.hiddenTheme.title").to_uppercase()),
                        )
                        .child(
                            div()
                                .text_size(px(14.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(fg)
                                .child(hidden.name.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(muted)
                                .child(messages.text("terminal.hiddenTheme.desc")),
                        ),
                )
                .into_any_element(),

            ThemeListRow::MissingNotice(missing_id) => div()
                .w_full()
                .pb(px(16.0))
                .child(
                    div()
                        .debug_selector(move || format!("{id_prefix}-missing"))
                        .px(px(12.0))
                        .py(px(10.0))
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(notice_border)
                        .bg(notice_bg)
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(10.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(muted)
                                .child("MISSING THEME"),
                        )
                        .child(
                            div()
                                .text_size(px(14.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(fg)
                                .child(missing_id.clone()),
                        )
                        .child(div().text_size(px(11.0)).text_color(muted).child(
                            "This custom theme is no longer available. Pick another theme to replace it.",
                        )),
                )
                .into_any_element(),

            ThemeListRow::SectionHeader { title, top_gap } => div()
                .w_full()
                .when(*top_gap, |d| d.pt(px(16.0)))
                .px(px(12.0))
                .pb(px(8.0))
                .text_size(px(10.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(muted)
                .child(title.clone())
                .into_any_element(),

            ThemeListRow::BuiltinTheme {
                section_id,
                section_idx,
                theme,
                swatch,
            } => render_theme_item_row(
                id_prefix,
                section_id,
                *section_idx,
                theme,
                *swatch,
                false,
                selected_id.as_str() == theme.id.as_str(),
                favorite_set.contains(theme.id.as_str()),
                fg,
                muted,
                primary,
                hover_bg,
                active_bg,
                border,
                on_select.clone(),
                on_toggle_favorite.clone(),
                None,
            ),

            ThemeListRow::CustomTheme {
                section_idx,
                theme,
                swatch,
            } => render_theme_item_row(
                id_prefix,
                "custom",
                *section_idx,
                theme,
                *swatch,
                true,
                selected_id.as_str() == theme.id.as_str(),
                favorite_set.contains(theme.id.as_str()),
                fg,
                muted,
                primary,
                hover_bg,
                active_bg,
                border,
                on_select.clone(),
                on_toggle_favorite.clone(),
                on_edit_custom.clone(),
            ),

            ThemeListRow::EmptyNotice => div()
                .px(px(16.0))
                .py(px(24.0))
                .text_size(px(12.0))
                .text_color(muted)
                .child("No matching themes found.")
                .into_any_element(),
        }
    })
    .size_full();

    div()
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .h_full()
        .overflow_hidden()
        .child(list_el)
        .child(
            Scrollbar::vertical(&list_state)
                .id(SharedString::from(format!("{id_prefix}-scrollbar")))
                .mode(ScrollbarMode::Always)
                .styles(move |styles| {
                    styles
                        .track(|s| s.bg(Hsla::transparent_black()))
                        .thumb(move |s| {
                            s.bg(thumb_bg)
                                .width(px(4.0))
                                .inset(px(3.0))
                                .radius(px(2.0))
                        })
                        .thumb_hover(move |s| s.bg(thumb_hover))
                        .thumb_active(move |s| s.bg(thumb_hover))
                }),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{
        compute_theme_list_sections, flatten_theme_list_rows, swatch_colors_for_theme,
        ThemeListProps, ThemeListRow,
    };
    use netcatty_domain::appearance::TerminalThemeType;

    #[test]
    fn theme_list_sections_partition_184_user_visible_and_detect_hidden_or_missing() {
        let props = ThemeListProps::default();
        let sections = compute_theme_list_sections(&props);
        assert_eq!(
            sections.dark_themes.len() + sections.light_themes.len(),
            184
        );
        assert!(sections.hidden_selected_theme.is_none());
        assert!(sections.deleted_selected_theme_id.is_none());

        // Hidden UI-match theme triggers notice card.
        let mut hidden_props = ThemeListProps::default();
        hidden_props.selected_theme_id = "ui-snow".to_string();
        let hidden_sec = compute_theme_list_sections(&hidden_props);
        assert_eq!(
            hidden_sec
                .hidden_selected_theme
                .as_ref()
                .map(|t| t.id.as_str()),
            Some("ui-snow")
        );
        assert!(hidden_sec.deleted_selected_theme_id.is_none());

        // Deleted custom theme triggers missing notice card.
        let mut missing_props = ThemeListProps::default();
        missing_props.selected_theme_id = "custom-deleted-123".to_string();
        let missing_sec = compute_theme_list_sections(&missing_props);
        assert_eq!(
            missing_sec.deleted_selected_theme_id.as_deref(),
            Some("custom-deleted-123")
        );

        // Search + favorites filter.
        let mut filtered = ThemeListProps::default();
        filtered.search_query = "dracula".to_string();
        let filtered_sec = compute_theme_list_sections(&filtered);
        assert_eq!(filtered_sec.dark_themes.len(), 1);
        assert_eq!(filtered_sec.dark_themes[0].id, "dracula");
        assert!(filtered_sec.light_themes.is_empty());

        // Polarity filter (`filter_type`).
        let mut dark_only = ThemeListProps::default();
        dark_only.filter_type = Some(TerminalThemeType::Dark);
        let dark_sec = compute_theme_list_sections(&dark_only);
        assert!(!dark_sec.dark_themes.is_empty());
        assert!(dark_sec.light_themes.is_empty());

        // Swatch cache returns deterministic Hsla colors and flattened rows include section headers.
        let first_swatch = swatch_colors_for_theme(dark_sec.dark_themes[0]);
        assert_eq!(first_swatch, swatch_colors_for_theme(dark_sec.dark_themes[0]));
        let (rows, _) = flatten_theme_list_rows(
            &dark_only,
            dark_sec,
            netcatty_ui::i18n::Messages::for_locale("en"),
        );
        assert!(matches!(rows.first(), Some(ThemeListRow::SectionHeader { .. })));
        assert_eq!(rows.len(), sections.dark_themes.len() + 1);
    }
}
