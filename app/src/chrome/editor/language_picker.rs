use super::*;

#[cfg(all(test, feature = "ui-tests"))]
#[path = "language_picker/tests.rs"]
mod tests;

/// Filterable Language Picker popover (`TextEditorPane.tsx:524-531`, `sftp-062`, `sftp-083`).
/// Lists all 44 sorted official languages; resets filter on close/select.
#[derive(IntoElement)]
pub(in crate::chrome::editor) struct EditorLanguagePopover {
    pub(in crate::chrome::editor) current_language_id: String,
    pub(in crate::chrome::editor) tokens: UiTokens,
    pub(in crate::chrome::editor) on_close: Rc<dyn Fn(&mut Window, &mut App)>,
    pub(in crate::chrome::editor) on_select: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
}

#[derive(Default)]
struct LanguageCursor {
    query: String,
    searching: bool,
    active: Option<usize>,
    scroll: ScrollHandle,
}

impl RenderOnce for EditorLanguagePopover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        use gpui_kit::base::input::{Enter, MoveDown, MoveUp};
        let field = language_filter_input(window, cx);
        let raw = field.read(cx).value().to_string();
        let cursor = window.use_keyed_state("editor-language-cursor", cx, |window, cx| {
            let label =
                netcatty_ui::i18n::Messages::current(cx).text("sftp.editor.syntaxHighlight");
            field.update(cx, |input, cx| input.set_placeholder(label, window, cx));
            LanguageCursor {
                query: get_language_name(&self.current_language_id),
                ..Default::default()
            }
        });
        // Editing the query resets navigation even if the normalized text did
        // not change (for example after appending a space).
        let (active, scroll, searching) = cursor.update(cx, |state, _| {
            if state.query != raw {
                state.searching = true;
                state.query.clone_from(&raw);
                state.active = None;
                state.scroll.set_offset(Default::default());
            }
            (state.active, state.scroll.clone(), state.searching)
        });
        let query = if searching {
            raw.trim().to_ascii_lowercase()
        } else {
            String::new()
        };
        let languages = get_supported_languages()
            .into_iter()
            .filter(|lang| {
                query.is_empty()
                    || [lang.name, lang.id]
                        .iter()
                        .any(|s| s.to_ascii_lowercase().contains(&query))
            })
            .collect::<Vec<_>>();
        let tokens = self.tokens;
        let messages = netcatty_ui::i18n::Messages::current(cx);
        let count = languages.len();
        let selected = active
            .or_else(|| (count == 1).then_some(0))
            .and_then(|index| languages.get(index))
            .map(|lang| lang.id);
        let hover_cursor = cursor.clone();
        let change = move |next: bool, window: &mut Window, cx: &mut App| {
            cx.stop_propagation();
            window.prevent_default();
            if count == 0 {
                return;
            }
            cursor.update(cx, |state, _| {
                let index = match (state.active, next) {
                    (Some(i), true) => (i + 1) % count,
                    (Some(i), false) => (i + count - 1) % count,
                    (None, true) => 0,
                    (None, false) => count - 1,
                };
                state.active = Some(index);
                state.scroll.scroll_to_item(index);
            });
            window.refresh();
        };
        let down = change.clone();
        let select = self.on_select.clone();
        let options = div()
            .id("editor-lang-popover-list")
            .debug_selector(|| "editor-lang-popover-list".into())
            .role(Role::ListBox)
            .line_height(px(16.))
            .w_full()
            .max_h(px(280.))
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .flex()
            .flex_col()
            .p(px(4.))
            .when(count == 0, |panel| {
                panel.child(
                    div()
                        .debug_selector(|| "editor-lang-empty".into())
                        .w_full()
                        .py(px(16.))
                        .text_center()
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .text_color(tokens.muted_foreground)
                        .child(messages.text("common.noResultsFound")),
                )
            })
            .children(languages.into_iter().enumerate().map(|(i, lang)| {
                let on_select = self.on_select.clone();
                let current = self.current_language_id == lang.id;
                let cursor = hover_cursor.clone();
                div()
                    .id(SharedString::from(format!("editor-lang-opt-{}", lang.id)))
                    .role(Role::ListBoxOption)
                    .aria_label(lang.name)
                    .aria_selected(current)
                    .debug_selector(move || format!("editor-lang-{}", lang.id))
                    .w_full()
                    .h(px(40.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(12.))
                    .rounded(px(RADIUS_MD))
                    .cursor_pointer()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens.popover_foreground)
                    .when(current, |row| {
                        row.bg(tokens.primary.alpha(0.10))
                            .text_color(tokens.foreground)
                    })
                    .when(active == Some(i), |row| {
                        row.bg(tokens.secondary.alpha(0.80))
                    })
                    // Keyboard scrolling can move a row beneath a stationary
                    // pointer. Only actual pointer movement takes over selection.
                    .on_mouse_move(move |_, window, cx| {
                        if cursor.read(cx).active != Some(i) {
                            cursor.update(cx, |state, _| {
                                state.active = Some(i);
                                state.scroll.scroll_to_item(i);
                            });
                            window.refresh();
                        }
                    })
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        on_select(lang.id.into(), window, cx);
                    })
                    .gap(px(12.))
                    .child(div().flex_1().min_w_0().truncate().child(lang.name))
                    .when(current, |row| {
                        row.child(
                            Icon::new(IconName::Check)
                                .size(px(16.))
                                .flex_shrink_0()
                                .text_color(tokens.primary),
                        )
                    })
            }));
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(4.))
            .capture_action(move |_: &MoveDown, w, cx| down(true, w, cx))
            .capture_action(move |_: &MoveUp, w, cx| change(false, w, cx))
            .capture_action(move |_: &Enter, w, cx| {
                cx.stop_propagation();
                w.prevent_default();
                if let Some(id) = selected {
                    select(id.to_owned(), w, cx);
                }
            })
            .child(
                div()
                    .w_full()
                    .h(px(24.))
                    .flex()
                    .items_center()
                    .bg(tokens.background)
                    .border_1()
                    .border_color(tokens.ring)
                    .rounded(px(RADIUS_MD))
                    .child(
                        div().debug_selector(|| "editor-language-field".into())
                            .min_w_0().flex_1().h_full().px(px(12.)).child(
                            gpui_kit::component::input::Input::new(&field)
                                .aria_label(messages.text("sftp.editor.syntaxHighlight"))
                                .appearance(false)
                                .h_full()
                                .p_0()
                                .text_size(px(12.))
                                .text_color(tokens.foreground),
                        ),
                    )
                    .when(!raw.is_empty(), |row| {
                        row.child(
                            div()
                                .id("editor-clear-language-open")
                                .debug_selector(|| "editor-clear-language-open".into())
                                .role(Role::Button)
                                .aria_label(messages.text("common.clear"))
                                .pr(px(4.))
                                .cursor_pointer()
                                .text_color(tokens.muted_foreground)
                                .hover(move |s| s.text_color(tokens.foreground))
                                .on_click(move |_, window, cx| {
                                    cx.stop_propagation();
                                    (self.on_select)(String::new(), window, cx);
                                })
                                .child(Icon::new(IconName::X).size(px(14.))),
                        )
                    })
                    .child(
                        div()
                            .id("editor-collapse-language")
                            .debug_selector(|| "editor-collapse-language".into())
                            .pr(px(12.))
                            .cursor_pointer()
                            .opacity(0.5)
                            .on_click(move |_, window, cx| {
                                cx.stop_propagation();
                                (self.on_close)(window, cx);
                            })
                            .child(Icon::new(IconName::ChevronDown).size(px(16.))),
                    ),
            )
            .child(
                NcPopover::new("editor-lang-popover", &tokens)
                    .non_deferred()
                    .shadow_md()
                    .p(0.)
                    .child(options),
            )
    }
}

pub(in crate::chrome::editor) fn language_filter_input(
    window: &mut Window,
    cx: &mut App,
) -> Entity<InputState> {
    let label = netcatty_ui::i18n::Messages::current(cx).text("sftp.editor.syntaxHighlight");
    UiInputRegistry::ensure(EDITOR_LANG_FILTER_KEY, "", label, window, cx)
}

pub(in crate::chrome::editor) fn clear_language_filter_input(window: &mut Window, cx: &mut App) {
    let filter_input = language_filter_input(window, cx);
    if !filter_input.read(cx).value().is_empty() {
        filter_input.update(cx, |s, cx| s.set_value("", window, cx));
    }
}
