//! Per-document equivalents of the editor colors in netcattyMonacoTheme.ts.
use super::*;
use gpui_kit::assets::IconName;
use gpui_kit::base::input::{DiagnosticColors, InputEditorStyle};
use gpui_kit::component::{
    button::{Button, ButtonRounded, ButtonVariants as _},
    highlighter::HighlightTheme,
    Selectable as _, Sizable as _,
};
use std::rc::Rc;

/// The toolkit installs the application's palette while it lays out every input.
/// Project this document's palette before the editor shapes and paints its rows.
/// The hook has no layout size and changes only the matching editor entity.
pub(super) fn before_editor_paint(
    state: Entity<EditorState>,
    tokens: UiTokens,
    right_inset: f32,
) -> impl IntoElement {
    let highlight = if tokens.is_dark {
        HighlightTheme::default_dark()
    } else {
        HighlightTheme::default_light()
    };
    canvas(
        move |_, window, cx| {
            let focused = state.focus_handle(cx).is_focused(window);
            let style = InputEditorStyle {
                foreground: tokens.foreground,
                muted_foreground: tokens.muted_foreground,
                background: tokens.background,
                border: tokens.border,
                selection: tokens
                    .primary
                    .alpha(if focused { 64. / 255. } else { 37. / 255. }),
                caret: tokens.primary,
                diagnostics: DiagnosticColors {
                    error: highlight.style.status.error(cx),
                    warning: highlight.style.status.warning(cx),
                    info: highlight.style.status.info(cx),
                    hint: highlight.style.status.hint(cx),
                },
                highlight_styles: highlight.clone(),
                editor_invisible: highlight.style.editor_invisible,
                editor_active_line: Some(tokens.foreground.alpha(8. / 255.)),
                editor_gutter_background: Some(tokens.background),
                fold_icon_renderer: Some(Rc::new(|row, folded| {
                    Button::new(("fold-icon", row))
                        .ghost()
                        .icon(if folded {
                            IconName::ChevronRight
                        } else {
                            IconName::ChevronDown
                        })
                        .xsmall()
                        .rounded(ButtonRounded::Small)
                        .size(px(14.))
                        .selected(folded)
                        .into_any_element()
                })),
            };
            state.update(cx, |editor, _| {
                editor.set_editor_style(style);
                if right_inset > 0.0 {
                    let size = gpui_kit::component::Size::XSmall;
                    let padding = Edges {
                        left: size.input_px(), right: size.input_px() + px(right_inset),
                        top: px(0.), bottom: px(0.),
                    };
                    editor.set_editor_paddings(padding);
                }
            });
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}
