use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};

use super::*;
use crate::theme::terminal_appearance::{
    preview_font_family_indexed, system_font_snapshot, system_generic_monospace,
};
use netcatty_domain::appearance::AvailableTerminalFont;
use netcatty_ui::i18n::Messages;

const DEFAULT_STACK: &str = "SFMono-Regular, Menlo, Monaco, Consolas, Liberation Mono, Courier New";
const NOTE_FONT_ROW_PITCH_PX: f32 = 26.0;

pub(crate) fn cached_system_font_names(cx: &mut App) -> Vec<String> {
    crate::theme::terminal_appearance::cached_system_font_names(cx)
}

struct NoteFont {
    id: String,
    label: String,
    label_lower: String,
    css: String,
    css_lower: String,
    native: SharedString,
}

struct NoteFonts {
    revision: u64,
    preview_default: SharedString,
    faces: Arc<Vec<NoteFont>>,
}

impl Global for NoteFonts {}

impl NoteFonts {
    fn get(cx: &mut App) -> &Self {
        crate::assets::ensure_mono_fonts_registered(cx);
        let snapshot = system_font_snapshot(cx);
        let needs_rebuild = cx
            .try_global::<Self>()
            .is_none_or(|cached| cached.revision != snapshot.revision);
        if needs_rebuild {
            let catalog = (*snapshot.terminal_fonts).clone();
            let generic = if snapshot.loaded {
                system_generic_monospace().unwrap_or(MONO_FONT_FAMILY)
            } else {
                MONO_FONT_FAMILY
            };
            cx.set_global(Self::new_with_revision(
                snapshot.revision,
                catalog,
                &snapshot.families,
                generic,
            ));
        }
        cx.global::<Self>()
    }

    #[cfg(test)]
    fn new(catalog: Vec<AvailableTerminalFont>, installed: &[String], generic: &str) -> Self {
        Self::new_with_revision(0, catalog, installed, generic)
    }

    fn new_with_revision(
        revision: u64,
        catalog: Vec<AvailableTerminalFont>,
        installed: &[String],
        generic: &str,
    ) -> Self {
        let mut installed_by_lower: HashMap<String, &str> = HashMap::with_capacity(installed.len());
        for name in installed {
            installed_by_lower
                .entry(name.to_ascii_lowercase())
                .or_insert(name.as_str());
        }
        let resolve = |family: &str| {
            SharedString::from(preview_font_family_indexed(
                family,
                &installed_by_lower,
                Some(generic),
            ))
        };
        let faces = catalog
            .into_iter()
            .map(|font| {
                let name = &font.family;
                let css = if name.contains(char::is_whitespace) {
                    format!("\"{name}\", monospace")
                } else {
                    format!("{name}, monospace")
                };
                let label_lower = font.name.to_lowercase();
                let css_lower = css.to_lowercase();
                NoteFont {
                    id: font.id,
                    label: font.name,
                    label_lower,
                    css,
                    css_lower,
                    native: resolve(name),
                }
            })
            .collect();
        Self {
            revision,
            preview_default: resolve(DEFAULT_STACK),
            faces: Arc::new(faces),
        }
    }

    fn selection(&self, stored: Option<&str>) -> Option<usize> {
        let value = stored?;
        self.faces
            .iter()
            .position(|f| value == f.css || value == f.id || value == f.label)
    }
}

pub(super) fn editor_family(
    stored: Option<&str>,
    mode: NoteEditorMode,
    cx: &mut App,
) -> SharedString {
    let fonts = NoteFonts::get(cx);
    match fonts.selection(stored) {
        Some(i) => fonts.faces[i].native.clone(),
        None if mode.is_preview_rendered() => fonts.preview_default.clone(),
        None => MONO_FONT_FAMILY.into(),
    }
}

#[derive(IntoElement)]
pub(super) struct FontMenu {
    pub ui: UiTokens,
    pub left: f32,
    pub body_size: f32,
    pub code_size: f32,
    pub family: Option<String>,
    pub dispatch: NotesActionCallback,
}

impl FontMenu {
    fn size_group(&self, label: &'static str, code: bool) -> impl IntoElement + use<> {
        let ui = self.ui;
        let (sizes, current) = if code {
            ([11, 12, 13, 14, 15, 16, 18], self.code_size)
        } else {
            ([12, 13, 14, 15, 16, 18, 20], self.body_size)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .mt(px(6.))
            .border_t_1()
            .border_color(ui.border.alpha(0.6))
            .pt(px(8.))
            .child(
                div()
                    .h(px(14.67))
                    .text_size(px(11.))
                    .line_height(px(14.67))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(ui.muted_foreground)
                    .child(label),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(4.))
                    .children(sizes.map(|size| {
                        let cb = self.dispatch.clone();
                        let selected = current == size as f32;
                        div()
                            .id((
                                if code {
                                    "note-code-size"
                                } else {
                                    "note-body-size"
                                },
                                size as usize,
                            ))
                            .debug_selector(move || format!("note-{}-size-{size}", if code { "code" } else { "body" }))
                            .h(px(22.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(if code {
                                47.
                            } else if size == 20 {
                                46.
                            } else if matches!(size, 14 | 16) {
                                44.
                            } else {
                                43.
                            }))
                            .rounded(px(4.))
                            .border_1()
                            .text_size(px(12.))
                            .cursor_pointer()
                            .when(code, |el| el.font_family(MONO_FONT_FAMILY))
                            .when(selected, |el| {
                                el.bg(ui.primary)
                                    .border_color(ui.primary)
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(ui.primary_foreground)
                            })
                            .when(!selected, |el| {
                                el.border_color(ui.border)
                                    .text_color(ui.foreground)
                                    .hover(move |s| s.bg(ui.secondary))
                            })
                            .on_click(move |_, w, cx| {
                                let action = if code {
                                    NotesAction::SetCodeFontSize(size as f32)
                                } else {
                                    NotesAction::SetEditorFontSize(size as f32)
                                };
                                cb(action, w, cx);
                            })
                            .child(format!("{size}px"))
                    })),
            )
    }
}

impl RenderOnce for FontMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let ui = self.ui;
        let msg = Messages::current(cx);
        let search = UiInputRegistry::ensure(
            "vault.notes.code-font",
            "",
            msg.text("notes.toolbar.searchFont"),
            window,
            cx,
        );
        let query = search.read(cx).value().trim().to_lowercase();
        let (selected, count, faces) = {
            let fonts = NoteFonts::get(cx);
            (
                fonts.selection(self.family.as_deref()),
                fonts.faces.len() + 1,
                fonts.faces.clone(),
            )
        };
        let default_label = msg.text("notes.toolbar.defaultFont");
        let default_matches = query.is_empty() || default_label.to_lowercase().contains(&query);
        let mut filtered: Vec<Option<usize>> = Vec::with_capacity(faces.len() + 1);
        if default_matches {
            filtered.push(None);
        }
        for (i, face) in faces.iter().enumerate() {
            if query.is_empty()
                || face.label_lower.contains(&query)
                || face.css_lower.contains(&query)
            {
                filtered.push(Some(i));
            }
        }
        let filtered_len = filtered.len();
        let filtered = Arc::new(filtered);
        let list_height = (f32::from(window.viewport_size().height) - 420.).clamp(48., 208.);
        let scroll = window
            .use_keyed_state("note-font-uniform-scroll", cx, |_, _| {
                UniformListScrollHandle::new()
            })
            .read(cx)
            .clone();
        let total_height = (filtered_len as f32) * NOTE_FONT_ROW_PITCH_PX;
        let overflow = total_height > list_height;
        let list: AnyElement = if filtered_len == 0 {
            scroll.scroll_to_item(0, ScrollStrategy::Top);
            div()
                .w_full()
                .py(px(8.))
                .text_center()
                .text_size(px(11.))
                .text_color(ui.muted_foreground)
                .child(msg.text("notes.toolbar.noFontsFound"))
                .into_any_element()
        } else {
            if !overflow {
                scroll.scroll_to_item(0, ScrollStrategy::Top);
            }
            let viewport_h = total_height.min(list_height);
            let dispatch = self.dispatch.clone();
            let vlist = uniform_list("note-font-list", filtered_len, move |range, _, _| {
                range
                    .map(|row_idx| {
                        let index = filtered[row_idx];
                        let face = index.map(|i| &faces[i]);
                        let label: SharedString = match face {
                            Some(f) => f.label.clone().into(),
                            None => default_label.into(),
                        };
                        let value = face.map(|f| f.css.clone());
                        let cb = dispatch.clone();
                        div()
                            .w_full()
                            .h(px(NOTE_FONT_ROW_PITCH_PX))
                            .pb(px(2.))
                            .pr(px(if overflow { 14. } else { 4. }))
                            .child(
                                div()
                                    .id(("note-code-font", index.map_or(0, |i| i + 1)))
                                    .flex()
                                    .flex_none()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.))
                                    .px(px(8.))
                                    .h(px(24.))
                                    .rounded(px(4.))
                                    .text_size(px(12.))
                                    .cursor_pointer()
                                    .when_some(face, |row, f| row.font_family(f.native.clone()))
                                    .child(div().truncate().child(label))
                                    .when(index == selected, |row| {
                                        row.bg(ui.primary)
                                            .text_color(ui.primary_foreground)
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(Icon::new(IconName::Check).size(px(12.)))
                                    })
                                    .when(index != selected, |row| {
                                        row.text_color(ui.foreground)
                                            .hover(move |s| s.bg(ui.secondary))
                                    })
                                    .on_click(move |_, w, cx| {
                                        cb(NotesAction::SetCodeFontFamily(value.clone()), w, cx)
                                    }),
                            )
                    })
                    .collect()
            })
            .track_scroll(&scroll)
            .w_full()
            .h(px(viewport_h));

            if overflow {
                let thumb_bg = ui.muted_foreground.alpha(0.35);
                let thumb_hover = ui.muted_foreground.alpha(0.55);
                div()
                    .relative()
                    .w_full()
                    .h(px(viewport_h))
                    .child(vlist)
                    .child(
                        Scrollbar::vertical(&scroll)
                            .mode(ScrollbarMode::Always)
                            .styles(move |styles| {
                                styles
                                    .track(|s| s.bg(Hsla::transparent_black()))
                                    .thumb(move |s| s.bg(thumb_bg).width(px(4.)))
                                    .thumb_hover(move |s| s.bg(thumb_hover))
                                    .thumb_active(move |s| s.bg(thumb_hover))
                            }),
                    )
                    .into_any_element()
            } else {
                vlist.into_any_element()
            }
        };
        div().absolute().top(px(123.)).left(px(self.left)).child(
            deferred(
                anchored().snap_to_window_with_margin(px(8.)).child(
                    NcPopover::new("note-typography-popover", &ui)
                        .non_deferred()
                        .width(256.)
                        .p(10.)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .h(px(14.67))
                                        .text_size(px(11.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(ui.muted_foreground)
                                        .child(msg.text("notes.toolbar.customCodeFont"))
                                        .child(div().text_size(px(10.)).opacity(0.7).child(
                                            msg.format(
                                                "notes.toolbar.fontsAvailable",
                                                &[("count", &count.to_string())],
                                            ),
                                        )),
                                )
                                .child(
                                    div()
                                        .h(px(24.67))
                                        .flex()
                                        .items_center()
                                        .gap(px(4.))
                                        .px(px(8.))
                                        .rounded(px(4.))
                                        .border_1()
                                        .bg(ui.background)
                                        .border_color(
                                            if search.read(cx).focus_handle(cx).is_focused(window) {
                                                ui.primary
                                            } else {
                                                ui.border
                                            },
                                        )
                                        .child(
                                            Icon::new(IconName::Search)
                                                .size(px(12.))
                                                .text_color(ui.muted_foreground),
                                        )
                                        .child(
                                            Input::new(&search)
                                                .appearance(false)
                                                .p_0()
                                                .h_full()
                                                .text_size(px(11.)),
                                        ),
                                )
                                .child(list),
                        )
                        .child(self.size_group(msg.text("notes.toolbar.bodyFontSize"), false))
                        .child(self.size_group(msg.text("notes.toolbar.codeFontSize"), true)),
                ),
            )
            .with_priority(Z_POPOVER + 2),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn notes_font_menu_resolves_css_legacy_id_and_native_family() {
        let installed = vec![
            "DejaVu Sans Mono".to_string(),
            "Liberation Mono".to_string(),
        ];
        let catalog = netcatty_domain::appearance::available_terminal_fonts(&installed);
        let fonts = NoteFonts::new(catalog, &installed, "DejaVu Sans Mono");
        assert_eq!(fonts.preview_default.as_ref(), "Liberation Mono");
        for value in [
            "\"DejaVu Sans Mono\", monospace",
            "dejavu-sans-mono",
            "DejaVu Sans Mono",
        ] {
            let i = fonts.selection(Some(value)).unwrap();
            assert_eq!(fonts.faces[i].native.as_ref(), "DejaVu Sans Mono");
        }
        assert_eq!(fonts.selection(Some("missing")), None);
        assert_eq!(fonts.selection(None), None);
        let i = fonts.selection(Some("Menlo, monospace")).unwrap();
        assert_eq!(fonts.faces[i].native.as_ref(), "DejaVu Sans Mono");
    }

    #[::core::prelude::v1::test]
    fn notes_font_menu_reset_does_not_change_either_size() {
        let mut state = NotesState::default();
        state.set_font_sizes(Some(16.), Some(18.));
        state.apply(NotesAction::SetCodeFontFamily(Some(
            "Menlo, monospace".into(),
        )));
        assert_eq!(state.code_font_family.as_deref(), Some("Menlo, monospace"));
        state.apply(NotesAction::SetCodeFontFamily(None));
        assert_eq!(state.code_font_family, None);
        assert_eq!(
            (state.editor_font_size_px, state.code_font_size_px),
            (16., 18.)
        );
    }
}
