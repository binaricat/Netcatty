use super::*;
use netcatty_ui::markdown_editor::{MarkKind, MarkState};

pub(super) fn selected_text(editor: &BlockEditorState) -> String {
    let BlockSelection::Text { anchor, head } = editor.selection() else {
        return String::new();
    };
    if anchor.block == head.block {
        return editor
            .model()
            .document()
            .block(anchor.block)
            .and_then(|block| block.text())
            .and_then(|text| {
                text.get(anchor.offset.min(head.offset)..anchor.offset.max(head.offset))
            })
            .unwrap_or_default()
            .to_owned();
    }
    let mut end = None;
    let mut lines = Vec::new();
    for leaf in editor.model().document().leaves() {
        let text = leaf.text().unwrap_or_default();
        if let Some(last) = end {
            if leaf.id() == last {
                let offset = if last == head.block {
                    head.offset
                } else {
                    anchor.offset
                };
                lines.push(text.get(..offset).unwrap_or_default());
                break;
            }
            lines.push(text);
        } else if leaf.id() == anchor.block || leaf.id() == head.block {
            let (first, last) = if leaf.id() == anchor.block {
                (anchor, head)
            } else {
                (head, anchor)
            };
            lines.push(text.get(first.offset..).unwrap_or_default());
            end = Some(last.block);
        }
    }
    lines.join("\n")
}

fn active_mark(action: MarkdownAction) -> Option<MarkKind> {
    match action {
        MarkdownAction::Bold => Some(MarkKind::Bold),
        MarkdownAction::Italic => Some(MarkKind::Italic),
        MarkdownAction::Strikethrough => Some(MarkKind::Strikethrough),
        MarkdownAction::Underline => Some(MarkKind::Underline),
        MarkdownAction::Code => Some(MarkKind::Code),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn dispatch_toolbar_markdown_action<V: 'static>(
    view: &mut V,
    note_id: &str,
    body_key: &str,
    mode: NoteEditorMode,
    action: MarkdownAction,
    on_action: &(impl Fn(&mut V, NotesAction, &mut Window, &mut Context<V>) + Clone + 'static),
    window: &mut Window,
    cx: &mut Context<V>,
) {
    let input_owner = window.window_handle().window_id();
    match mode {
        NoteEditorMode::LivePreview => {
            if let Some(block_ed) = get_block_editor_entity(input_owner, body_key, cx) {
                if matches!(action, MarkdownAction::Link | MarkdownAction::Image) {
                    if let Some(dialog) =
                        insert_dialog::InsertDialog::new(body_key, action, &block_ed, window, cx)
                    {
                        on_action(view, NotesAction::OpenInsertDialog(dialog), window, cx);
                    }
                    return;
                }
                // BlockEditorEvent::Changed persists through the marker-preserving callback.
                block_ed.update(cx, |ed, cx| {
                    use netcatty_ui::markdown_editor::{BlockKind, EditorCommand};
                    match action {
                        MarkdownAction::Undo => {
                            ed.undo(cx);
                        }
                        MarkdownAction::Redo => {
                            ed.redo(cx);
                        }
                        MarkdownAction::Bold => {
                            let _ = ed.run(EditorCommand::ToggleMark(MarkKind::Bold), cx);
                        }
                        MarkdownAction::Italic => {
                            let _ = ed.run(EditorCommand::ToggleMark(MarkKind::Italic), cx);
                        }
                        MarkdownAction::Strikethrough => {
                            let _ = ed.run(EditorCommand::ToggleMark(MarkKind::Strikethrough), cx);
                        }
                        MarkdownAction::Underline => {
                            let _ = ed.run(EditorCommand::ToggleMark(MarkKind::Underline), cx);
                        }
                        MarkdownAction::Code => {
                            let _ = ed.run(EditorCommand::ToggleMark(MarkKind::Code), cx);
                        }
                        MarkdownAction::H1 => {
                            let _ = ed.run(
                                EditorCommand::SetBlockKind(BlockKind::Heading { level: 1 }),
                                cx,
                            );
                        }
                        MarkdownAction::H2 => {
                            let _ = ed.run(
                                EditorCommand::SetBlockKind(BlockKind::Heading { level: 2 }),
                                cx,
                            );
                        }
                        MarkdownAction::H3 => {
                            let _ = ed.run(
                                EditorCommand::SetBlockKind(BlockKind::Heading { level: 3 }),
                                cx,
                            );
                        }
                        MarkdownAction::H4 => {
                            let _ = ed.run(
                                EditorCommand::SetBlockKind(BlockKind::Heading { level: 4 }),
                                cx,
                            );
                        }
                        MarkdownAction::Bullet => {
                            let _ = ed.run(EditorCommand::ToggleList { ordered: false }, cx);
                        }
                        MarkdownAction::Number => {
                            let _ = ed.run(EditorCommand::ToggleList { ordered: true }, cx);
                        }
                        MarkdownAction::Task => {
                            let _ = ed.run(EditorCommand::ToggleTask, cx);
                        }
                        MarkdownAction::Quote => {
                            let _ = ed.run(EditorCommand::ToggleBlockquote, cx);
                        }
                        MarkdownAction::CodeBlock => {
                            let _ = ed.run(
                                EditorCommand::SetCodeBlock {
                                    lang: Some("bash".into()),
                                },
                                cx,
                            );
                        }
                        MarkdownAction::Table => {
                            let _ = ed.run(EditorCommand::InsertTable { rows: 3, cols: 3 }, cx);
                        }
                        MarkdownAction::Divider => {
                            let _ =
                                ed.run(EditorCommand::InsertBlock(BlockKind::HorizontalRule), cx);
                        }
                        MarkdownAction::Math => {
                            let text = selected_text(ed);
                            let text = text.trim();
                            let fence = "`".repeat(
                                3.max(
                                    text.lines()
                                        .map(|line| {
                                            line.trim_start()
                                                .chars()
                                                .take_while(|ch| *ch == '`')
                                                .count()
                                                + 1
                                        })
                                        .max()
                                        .unwrap_or(0),
                                ),
                            );
                            let math = format!("{fence}latex\n{text}\n{fence}");
                            ed.paste(gpui_kit::ClipboardItem::new_string(math), false, cx);
                        }
                        MarkdownAction::Link | MarkdownAction::Image => unreachable!(),
                    }
                });
                let focus_handle = block_ed.focus_handle(cx);
                window.focus(&focus_handle, cx);
                return;
            }
            // Without the live editor there is no selection to bind a dialog or formula to.
            if matches!(
                action,
                MarkdownAction::Link | MarkdownAction::Image | MarkdownAction::Math
            ) {
                return;
            }
        }
        NoteEditorMode::Source => {
            if let Some(code_ed) = get_code_editor_entity(input_owner, body_key, cx) {
                if matches!(action, MarkdownAction::Undo | MarkdownAction::Redo) {
                    // The source toolbar and keyboard must share the same native history.
                    code_ed.update(cx, |ed, cx| ed.focus(window, cx));
                    if action == MarkdownAction::Undo {
                        window.dispatch_action(Box::new(gpui_kit::base::input::Undo), cx);
                    } else {
                        window.dispatch_action(Box::new(gpui_kit::base::input::Redo), cx);
                    }
                    return;
                }
                let (cur_text, range) = {
                    let s = code_ed.read(cx);
                    (s.value().to_string(), s.selected_range())
                };
                let wrapped = wrap_markdown_syntax(&cur_text, range.start, range.end, action);
                let next_text = wrapped.text;
                // Source actions only wrap or replace the selected span. Replacing
                // the entire buffer resets the viewport to the start and stores
                // another whole document in native undo history.
                let suffix_len = cur_text.len() - range.end;
                code_ed.update(cx, |s, cx| {
                    if next_text != cur_text {
                        let replacement = &next_text[range.start..next_text.len() - suffix_len];
                        s.replace(replacement.to_owned(), window, cx);
                    }
                    s.set_selected_range(wrapped.selection_start..wrapped.selection_end, cx);
                    s.focus(window, cx);
                });
                on_action(
                    view,
                    NotesAction::UpdateNoteMarkdown(note_id.to_string(), next_text),
                    window,
                    cx,
                );
                return;
            }
        }
        NoteEditorMode::Reading => return,
    }

    on_action(
        view,
        NotesAction::ApplyMarkdownAction {
            note_id: note_id.to_string(),
            action,
            selection: None,
        },
        window,
        cx,
    );
}

#[derive(Clone, Copy)]
enum Tool {
    Format(MarkdownAction),
    Typography,
    Heading,
    More,
}

impl Tool {
    fn label(self) -> &'static str {
        match self {
            Self::Format(a) => a.label_key(),
            Self::Typography => "notes.toolbar.typography",
            Self::Heading => "notes.toolbar.headingLevel",
            Self::More => "terminal.toolbar.more",
        }
    }
}

const ITEMS: [(&str, IconName, Tool); 19] = {
    use MarkdownAction as M;
    use Tool::Format;
    [
        ("undo", IconName::Undo2, Format(M::Undo)),
        ("redo", IconName::Redo2, Format(M::Redo)),
        ("typography", IconName::Type, Tool::Typography),
        ("heading", IconName::Heading, Tool::Heading),
        ("bold", IconName::Bold, Format(M::Bold)),
        ("italic", IconName::Italic, Format(M::Italic)),
        ("strike", IconName::Strikethrough, Format(M::Strikethrough)),
        ("underline", IconName::Underline, Format(M::Underline)),
        ("code", IconName::Code, Format(M::Code)),
        ("bullet", IconName::List, Format(M::Bullet)),
        ("number", IconName::ListOrdered, Format(M::Number)),
        ("task", IconName::SquareCheck, Format(M::Task)),
        ("quote", IconName::Quote, Format(M::Quote)),
        ("codeblock", IconName::FileCode, Format(M::CodeBlock)),
        ("math", IconName::Sigma, Format(M::Math)),
        ("table", IconName::Table, Format(M::Table)),
        ("divider", IconName::Minus, Format(M::Divider)),
        ("link", IconName::Link, Format(M::Link)),
        ("image", IconName::Image, Format(M::Image)),
    ]
};
const SEPARATORS: [usize; 3] = [2, 9, 12];

pub(super) fn inline_count(width: f32) -> usize {
    // NoteToolbar.tsx: 26px icons, 2px gap, and 9px dividers with an extra gap.
    let required = |n: usize| {
        let separators = SEPARATORS.iter().filter(|&&i| i < n).count();
        (n * 28 + separators * 11) as f32 - 2.
    };
    if width >= required(ITEMS.len()) {
        return ITEMS.len();
    }
    (1..ITEMS.len())
        .rev()
        .find(|&n| required(n) + 28. <= width)
        .unwrap_or(0)
}

type Activate = std::rc::Rc<dyn Fn(Tool, &mut Window, &mut App)>;

#[derive(IntoElement)]
struct FormatStrip {
    ui: UiTokens,
    activate: Activate,
    dismiss: NotesActionCallback,
    open: bool,
    live_body: Option<String>,
    typography: bool,
    heading: bool,
}

impl RenderOnce for FormatStrip {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let ui = self.ui;
        let messages = netcatty_ui::i18n::Messages::current(cx);
        let measured = window.use_keyed_state("note-format-row-count", cx, |_, _| {
            std::cell::Cell::new(ITEMS.len())
        });
        let count = measured.read(cx).get();
        let editor = self
            .live_body
            .as_deref()
            .and_then(|key| get_block_editor_entity(window.window_handle().window_id(), key, cx));
        let primary = ui.primary;
        let open = self.open;
        let dismiss = self.dismiss;
        let measure = canvas(
            move |b, w, cx| {
                let next = inline_count(f32::from(b.size.width));
                if measured.read(cx).replace(next) != next {
                    let dismiss = dismiss.clone();
                    w.on_next_frame(move |w, cx| {
                        if open && next == ITEMS.len() {
                            dismiss(NotesAction::ClosePopovers, w, cx);
                        }
                        w.refresh();
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();
        let button = |id: &'static str, icon: IconName, tool: Tool, collapsed: bool| {
            let label = messages.text(tool.label());
            let marked = match tool {
                Tool::Format(action) => active_mark(action).is_some_and(|kind| {
                    editor
                        .as_ref()
                        .is_some_and(|ed| ed.read(cx).model().mark_state(kind) == MarkState::On)
                }),
                _ => false,
            };
            let active = match tool {
                Tool::Heading => self.heading,
                Tool::Typography => self.typography,
                Tool::More => open,
                _ => false,
            };
            let activate = self.activate.clone();
            div()
                .id(SharedString::from(format!("note-fmt-{id}")))
                .debug_selector(move || format!("note-fmt-{id}"))
                .role(Role::Button)
                .aria_label(label)
                .flex()
                .items_center()
                .flex_shrink_0()
                .cursor_pointer()
                .text_color(ui.muted_foreground)
                .when(!marked, |el| {
                    el.hover(move |s| s.bg(ui.muted).text_color(ui.foreground))
                })
                .when(active, |el| el.bg(ui.secondary).text_color(ui.foreground))
                .when(marked, |el| {
                    el.bg(primary.alpha(0.15))
                        .text_color(primary)
                        .hover(move |s| s.bg(primary.alpha(0.20)).text_color(primary))
                        .when(cfg!(test), |el| {
                            el.child(
                                div()
                                    .absolute()
                                    .debug_selector(move || format!("note-fmt-{id}-active")),
                            )
                        })
                })
                .when(!collapsed, |el| {
                    el.size(px(26.))
                        .justify_center()
                        .rounded(px(6.))
                        .tooltip(netcatty_ui::controls::nc_tooltip_builder(label, ui))
                })
                .when(collapsed, |el| {
                    el.w_full()
                        .h(px(28.))
                        .px(px(8.))
                        .gap(px(8.))
                        .rounded(px(4.))
                        .text_size(px(12.))
                        .line_height(px(16.))
                })
                .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                .on_click(move |_, w, cx| activate(tool, w, cx))
                .child(Icon::new(icon).size(px(14.)))
                .when(collapsed, |el| {
                    el.child(div().min_w_0().truncate().child(label))
                })
        };
        let mut row = div()
            .id("note-format-row")
            .debug_selector(|| "note-format-row".into())
            .relative()
            .min_w_0()
            .w_full()
            .h(px(26.))
            .flex()
            .items_center()
            .gap(px(2.))
            .overflow_hidden()
            .child(measure);
        for (i, (id, icon, tool)) in ITEMS.into_iter().take(count).enumerate() {
            if SEPARATORS.contains(&i) {
                row = row.child(
                    div()
                        .flex_shrink_0()
                        .w(px(1.))
                        .h(px(16.))
                        .mx(px(4.))
                        .bg(ui.border.alpha(0.8)),
                );
            }
            row = row.child(button(id, icon, tool, false));
        }
        if count < ITEMS.len() {
            let max_height = (f32::from(window.viewport_size().height) - 26.).clamp(28., 502.);
            let trigger = div()
                .relative()
                .flex_none()
                .size(px(26.))
                .child(button(
                    "more",
                    IconName::EllipsisVertical,
                    Tool::More,
                    false,
                ))
                .when(open, |el| {
                    el.child(
                        div().absolute().top(px(30.)).left_0().child(
                            deferred(
                                anchored().snap_to_window_with_margin(px(8.)).child(
                                    NcPopover::new("note-format-menu", &ui)
                                        .non_deferred()
                                        .width(212.)
                                        .p(4.)
                                        .child(
                                            div()
                                                .id("note-format-options")
                                                .debug_selector(|| "note-format-options".into())
                                                .max_h(px(max_height))
                                                .overflow_y_scroll()
                                                .flex()
                                                .flex_col()
                                                .children(ITEMS.into_iter().skip(count).map(
                                                    |(id, icon, tool)| button(id, icon, tool, true),
                                                )),
                                        ),
                                ),
                            )
                            .with_priority(Z_POPOVER + 1),
                        ),
                    )
                });
            row = row.child(trigger);
        }
        div()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .px(px(12.))
            .py(px(6.))
            .border_b_1()
            .border_color(ui.border.alpha(0.70))
            .bg(ui.card.alpha(0.40))
            .child(row)
    }
}

pub(super) fn render_note_format_toolbar<V: 'static>(
    tokens: &NetcattyTokens,
    state: &NotesState,
    note_id: &str,
    body_key: &str,
    active_mode: NoteEditorMode,
    on_action: impl Fn(&mut V, NotesAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let view = cx.weak_entity();
    let id = note_id.to_owned();
    let key = body_key.to_owned();
    let open = state.format_menu_open;
    FormatStrip {
        ui: to_ui_tokens(tokens),
        open,
        live_body: (active_mode == NoteEditorMode::LivePreview).then(|| key.clone()),
        heading: state.heading_menu_open,
        typography: state.typography_menu_open,
        dismiss: notes_action_callback(cx, on_action.clone()),
        activate: std::rc::Rc::new(move |tool, w, cx| {
            let _ = view.update(cx, |v, cx| match tool {
                Tool::More => on_action(v, NotesAction::ToggleFormatMenu, w, cx),
                Tool::Heading => on_action(v, NotesAction::ToggleHeadingMenu, w, cx),
                Tool::Typography => on_action(v, NotesAction::ToggleTypographyMenu, w, cx),
                Tool::Format(action) => {
                    if open {
                        on_action(v, NotesAction::ClosePopovers, w, cx);
                    }
                    dispatch_toolbar_markdown_action(
                        v,
                        &id,
                        &key,
                        active_mode,
                        action,
                        &on_action,
                        w,
                        cx,
                    );
                }
            });
        }),
    }
}

#[cfg(all(test, feature = "ui-tests"))]
pub(crate) fn note_block_editor_scroll_y(
    owner: gpui_kit::WindowId,
    note_id: &str,
    editor_rev: u64,
    mode_tag: &str,
    cx: &App,
) -> Option<f32> {
    let key = format!("{NOTES_BODY_PREFIX}{note_id}.{editor_rev}.{mode_tag}");
    let ed = get_block_editor_entity(owner, &key, cx)?;
    let handle = ed.read(cx).scroll_handle()?;
    Some(f32::from(handle.offset().y))
}

#[cfg(all(test, feature = "ui-tests"))]
pub(crate) fn note_source_editor_entity(
    owner: gpui_kit::WindowId,
    note_id: &str,
    editor_rev: u64,
    cx: &App,
) -> Option<Entity<gpui_kit::component::input::EditorState>> {
    let key = format!("{NOTES_BODY_PREFIX}{note_id}.{editor_rev}.src");
    get_code_editor_entity(owner, &key, cx)
}

#[cfg(all(test, feature = "ui-tests"))]
pub(crate) fn note_block_editor_text_point(
    owner: gpui_kit::WindowId,
    note_id: &str,
    editor_rev: u64,
    mode_tag: &str,
    needle: &str,
    window: &mut Window,
    cx: &mut App,
) -> Option<Point<Pixels>> {
    let key = format!("{NOTES_BODY_PREFIX}{note_id}.{editor_rev}.{mode_tag}");
    let ed = get_block_editor_entity(owner, &key, cx)?;
    let hit = ed.read(cx).model().document().leaves().find_map(|leaf| {
        let text = leaf.text()?;
        let offset = text.find(needle)?;
        let pos_bytes = offset + (needle.len() / 2);
        let utf16 = text[..pos_bytes].encode_utf16().count();
        Some((leaf.id(), pos_bytes, utf16))
    })?;
    ed.update(cx, |ed, cx| {
        let _ = ed.set_selection(BlockSelection::caret(BlockPosition::new(hit.0, hit.1)), cx);
        ed.bounds_for_range(hit.2..hit.2, Bounds::default(), window, cx)
            .map(|b| b.center())
    })
}
