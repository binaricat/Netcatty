//! Both script views share the document parser. Only the dialog reserves a minimap.
use super::*;

#[derive(Clone, Default)]
struct Decorations {
    map: minimap::DocumentMap,
    brackets: brackets::Brackets,
}

pub(crate) fn render(
    editor: Entity<EditorState>,
    tokens: UiTokens,
    expanded: bool,
    w: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let state = w.use_keyed_state(("script-decorations", editor.entity_id()), cx, |w, cx| {
        let view = Decorations::default();
        view.brackets.configure("javascript", tokens.is_dark);
        editor.update(cx, |s, cx| {
            s.set_highlighter_factory(view.map.highlighter_factory(view.brackets.clone()), cx);
            s.set_indent_guides(true, w, cx);
            s.set_scroll_beyond_last_line(Some(0), w, cx);
        });
        view
    });
    let Decorations { map, brackets } = state.read(cx).clone();
    brackets.configure("javascript", tokens.is_dark);
    let width = if expanded {
        map.track_visibility(editor.entity_id(), w, cx);
        let family = netcatty_ui::input::document_font_family(cx);
        let system = cx.text_system();
        let digit = system
            .advance(system.resolve_font(&font(family)), px(13.), '0')
            .map(|advance| advance.width.as_f32())
            .unwrap_or(7.8);
        minimap::width(
            Some(
                (w.viewport_size().width - px(32.))
                    .max(px(2.))
                    .min(px(1024.))
                    - px(2.),
            ),
            digit,
            true,
            editor.read(cx).text().lines_len(),
            w.scale_factor(),
        )
    } else {
        0.
    };
    div()
        .relative()
        .w_full()
        .h_full()
        .overflow_hidden()
        .bg(tokens.background)
        .child(
            div()
                .w_full()
                .h_full()
                .py(px(8.))
                .font_weight(FontWeight::NORMAL)
                .child(
                    NcCodeEditor::new(&editor, &tokens)
                        .document_colors()
                        .document_right_inset(width)
                        .bordered(false)
                        .font_size(13.)
                        .line_height(20.),
                ),
        )
        .child(brackets.surface(
            editor.clone(),
            map.clone(),
            editor.focus_handle(cx),
            tokens.primary,
        ))
        .when(expanded, |d| d.child(map.element(editor, tokens, width)))
}
