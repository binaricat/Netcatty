use super::*;
use crate::chrome::vault::known_hosts::{get_code_editor_entity, VaultLiveCodeEditor};

/// Mount the same registry entry in either surface, preserving edits, selection and undo.
pub(super) fn command_editor<V: 'static>(
    state: &SnippetsState,
    item: &SnippetItem,
    ui: &UiTokens,
    on_action: impl Fn(&mut V, SnippetsAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let key = format!(
        "{SNIPPETS_EDIT_PREFIX}{}.{}.code",
        item.id, state.editor_rev
    );
    let id = item.id.clone();
    let callback = view_text_callback(cx, on_action.clone(), move |value| {
        SnippetsAction::SetItemCode(id.clone(), value)
    });
    div()
        .w_full()
        .debug_selector(|| "snippet-command-surface".into())
        .relative()
        .when(state.command_expanded, |el| el.h_full())
        .when(!state.command_expanded, |el| el.h(px(state.command_height)))
        .rounded(px(RADIUS_MD))
        .border_1()
        .border_color(if item.kind.is_automation_script() { ui.border.alpha(0.6) } else { ui.border })
        .overflow_hidden()
        .child(if item.kind.is_automation_script() {
            ScriptEditor { expanded: false, key, initial: item.code.clone(), ui: *ui, changed: Some(callback) }.into_any_element()
        } else {
            HighlightedCommand {
                editor: VaultLiveCodeEditor::new(key.clone(), item.code.clone(), "ls -l", "bash", ui)
                    .on_change(callback),
                key,
                dark: ui.is_dark,
            }.into_any_element()
        })
        .when(!state.command_expanded, |el| {
            el.child(resizer(state, ui, on_action, cx))
        })
}

#[derive(Clone)]
struct Resize;

fn resizer<V: 'static>(
    state: &SnippetsState,
    ui: &UiTokens,
    on_action: impl Fn(&mut V, SnippetsAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let start = state.command_resize_start.clone();
    let drag = start.clone();
    let end = start.clone();
    let height = state.command_height;
    let finish_action = on_action.clone();
    let finish = move |v: &mut V, _: &MouseUpEvent, w: &mut Window, cx: &mut Context<V>| {
        if end.take().is_some() {
            finish_action(v, SnippetsAction::FinishResize, w, cx);
        }
    };
    div()
        .id("snippet-command-resize")
        .debug_selector(|| "snippet-command-resize".into())
        .absolute()
        .bottom_0()
        .left_0()
        .right_0()
        .h(px(10.))
        .cursor_row_resize()
        .aria_label(Messages::current(cx).text(if state.script_draft() { "scripts.editor.resize" } else { "snippets.scriptEditor.resize" }))
        .flex()
        .items_center()
        .justify_center()
        .hover(|s| s.bg(ui.muted.alpha(0.3)))
        .child(div().w(px(if state.script_draft() { 40. } else { 36. })).h(px(2.)).rounded_full().bg(ui.border.alpha(0.8)))
        .on_mouse_down(MouseButton::Left, move |e, _, cx| {
            start.set(Some((e.position.y.as_f32(), height)));
            cx.stop_propagation();
        })
        .on_drag(Resize, |_, _, _, cx| cx.new(|_| EmptyView))
        .on_drag_move(cx.listener(move |v, e: &DragMoveEvent<Resize>, w, cx| {
            if let Some((origin, h)) = drag.get() {
                on_action(
                    v,
                    SnippetsAction::ResizeCommand(h + e.event.position.y.as_f32() - origin),
                    w,
                    cx,
                );
            }
        }))
        .on_mouse_up(MouseButton::Left, cx.listener(finish.clone()))
        .on_mouse_up_out(MouseButton::Left, cx.listener(finish))
}

pub(super) fn expand_button<V: 'static>(
    item: &SnippetItem,
    revision: u64,
    ui: &UiTokens,
    on_action: impl Fn(&mut V, SnippetsAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> NcButton {
    let weak = cx.entity().downgrade();
    let key = format!("{SNIPPETS_EDIT_PREFIX}{}.{revision}.code", item.id);
    NcButton::new("snippet-expand-command", ui)
        .variant(NcButtonVariant::Ghost)
        .size(NcButtonSize::Xs)
        .height(px(24.))
        .icon_size(px(12.))
        .text_colors(ui.muted_foreground, ui.foreground)
        .icon(IconName::Maximize2)
        .label(Messages::current(cx).text("snippets.scriptEditor.expand"))
        .on_click(move |_, w, cx| {
            if let Some(view) = weak.upgrade() {
                view.update(cx, |v, cx| {
                    on_action(v, SnippetsAction::SetCommandExpanded(true), w, cx)
                });
                let key = key.clone();
                w.on_next_frame(move |window, cx| {
                    if let Some(editor) =
                        get_code_editor_entity(window.window_handle().window_id(), &key, cx)
                    {
                        editor.update(cx, |s, cx| s.focus(window, cx));
                    }
                });
            }
        })
}

pub(super) fn expanded_command<V: 'static>(
    state: &SnippetsState,
    viewport_width: f32,
    ui: &UiTokens,
    on_action: impl Fn(&mut V, SnippetsAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> Option<NcDialog> {
    if !state.command_expanded {
        return None;
    }
    let id = state.editing_id.as_ref()?;
    let item = &state.draft_for(id)?.item;
    let messages = Messages::current(cx);
    let weak = cx.entity().downgrade();
    let editor = command_editor(state, item, ui, on_action.clone(), cx);
    let close = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
        if let Some(view) = weak.upgrade() {
            view.update(cx, |v, cx| {
                on_action(v, SnippetsAction::SetCommandExpanded(false), window, cx)
            });
        }
    };
    Some(
        NcDialog::new(
            "snippet-command-dialog",
            messages.text("snippets.scriptEditor.modalTitle"),
            ui,
        )
        .shadcn_layout()
        .backdrop_alpha(0.)
        .width((viewport_width * 0.90).min(896.))
        .max_height_fraction(0.85)
        .title_line_height(18.)
        .header_padding(20., 32., 0., 24.)
        .footer_padding(4., 24., 0., 24.)
        .on_close(close.clone())
        .child(ExpandedSurface(editor.into_any_element()))
        .footer(
            NcButton::new("snippet-close-command", ui)
                .label(messages.text("common.close"))
                .on_click(close),
        ),
    )
}

#[derive(IntoElement)]
struct ExpandedSurface(AnyElement);

impl RenderOnce for ExpandedSurface {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        // SnippetScriptEditor.tsx uses min(85vh, 640px). Account for the title,
        // both gaps, footer button, padding and border before laying out the editor.
        let dialog = (f32::from(window.viewport_size().height) * 0.85).min(640.);
        div().w_full().h(px((dialog - 140.).max(1.))).child(self.0)
    }
}

/// The real input moves into the dialog so there is only one undo history.
/// Keep its live draft visible on the underlying panel without a second input.
pub(super) fn inline_preview(item: &SnippetItem, height: f32, ui: &UiTokens) -> impl IntoElement {
    let mut panel = div().debug_selector(|| "snippet-inline-preview".into())
        .w_full().h(px(height)).overflow_hidden().rounded(px(RADIUS_MD))
        .border_1().border_color(ui.border.alpha(0.6)).bg(ui.background)
        .font_family(MONO_FONT_FAMILY).text_size(px(13.)).line_height(px(20.)).pt(px(8.));
    for (i, line) in item.code.lines().take((height / 20.).ceil() as usize).enumerate() {
        let text: String = line.chars().take(1024).collect();
        let color = if ui.is_dark { 0x5eead4 } else { 0x007a75 };
        let highlights = Template::parse(&text).parameter_ranges().map(|range| {
            (range, HighlightStyle { color: Some(rgb(color).into()), ..Default::default() })
        }).collect::<Vec<_>>();
        panel = panel.child(div().flex().h(px(20.)).gap(px(12.))
            .when(i == 0, |row| row.bg(ui.secondary.alpha(0.45)))
            .child(div().w(px(52.)).flex_shrink_0().text_right().child((i+1).to_string()))
            .child(StyledText::new(text).with_highlights(highlights)));
    }
    panel
}

use gpui_kit::base::input::TextDecoration;
use gpui_kit::component::input::{EditorState, InputEvent};
use gpui_kit::component::Theme;
use netcatty_domain::snippet_parameters::Template;

/// Keep the native Bash highlighter and layer only snippet-specific markup over it.
#[derive(IntoElement)]
struct HighlightedCommand {
    editor: VaultLiveCodeEditor,
    key: String,
    dark: bool,
}

impl RenderOnce for HighlightedCommand {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let owner = window.window_handle().window_id();
        let fresh = get_code_editor_entity(owner, &self.key, cx).is_none();
        let surface = RenderOnce::render(self.editor, window, cx).into_any_element();
        // One collection per registered editor, shared by both mounts. Its weak
        // reference does not keep a closed draft alive.
        if fresh {
            if let Some(editor) = get_code_editor_entity(owner, &self.key, cx) {
                editor.update(cx, |s, cx| {
                    s.set_soft_wrap(true, window, cx);
                    s.set_highlighter_factory(crate::chrome::editor::editor_highlighter_factory(), cx);
                });
                let dark = self.dark;
                let colors = editor.update(cx, |s, cx| {
                    let colors = s.create_decorations_collection(command_colors(s, dark), cx);
                    let theme_colors = colors.clone();
                    cx.observe_global::<Theme>(move |s, cx| {
                        let next = command_colors(s, Theme::global(cx).is_dark());
                        let collection = theme_colors.clone();
                        let app: &mut App = cx;
                        app.defer(move |cx| collection.set(next, cx));
                    })
                    .detach();
                    colors
                });
                cx.subscribe(&editor, move |ed, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        colors.set(command_colors(ed.read(cx), Theme::global(cx).is_dark()), cx);
                    }
                })
                .detach();
            }
        }
        surface
    }
}

fn command_colors(s: &EditorState, dark: bool) -> Vec<TextDecoration> {
    // Keep optional decorations bounded when pasting large scripts.
    if s.text().len() <= 128 * 1024 {
        parameter_colors(&s.value(), dark)
    } else {
        Vec::new()
    }
}

fn parameter_colors(source: &str, dark: bool) -> Vec<TextDecoration> {
    if !source.contains("{{") {
        return Vec::new();
    }
    let brace = rgb(if dark { 0x82aaff } else { 0x245ad6 });
    let name = rgb(if dark { 0x5eead4 } else { 0x007a75 });
    let mut result = Vec::new();
    for span in Template::parse(source).parameter_ranges().take(1024) {
        for (range, color) in [
            (span.start..span.start + 2, brace),
            (span.start + 2..span.end - 2, name),
            (span.end - 2..span.end, brace),
        ] {
            result.push(TextDecoration::new(
                range,
                HighlightStyle {
                    color: Some(color.into()),
                    ..Default::default()
                },
            ));
        }
    }
    result
}

#[::core::prelude::v1::test]
fn snippet_draft_parameter_colors_preserve_utf8_ranges_and_go_actions() {
    let src = "echo 你好 {{用户:匿名}} {{.Name}} {{用户}}";
    let light = parameter_colors(src, false);
    let dark = parameter_colors(src, true);
    assert_ne!(light, dark);
    assert_eq!(
        light
            .iter()
            .map(|d| &src[d.range.clone()])
            .collect::<Vec<_>>(),
        ["{{", "用户:匿名", "}}", "{{", "用户", "}}"]
    );
    assert_eq!(parameter_colors(&"{{x}}".repeat(2048), true).len(), 3072);
}
