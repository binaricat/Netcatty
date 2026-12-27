use super::*;

#[allow(dead_code)]
pub(super) fn render_inline_content(
    tokens: &NetcattyTokens,
    text: &str,
    font_size: f32,
    base_color: Hsla,
    strikethrough_all: bool,
) -> AnyElement {
    let spans = parse_inline_spans(text);
    let is_plain_only = spans.len() <= 1 && matches!(spans.first(), None | Some(InlineSpan::Text(_)));

    if is_plain_only {
        return div()
            .text_size(px(font_size))
            .line_height(px(font_size * 1.65))
            .text_color(base_color)
            .when(strikethrough_all, |el| el.line_through())
            .child(text.to_string())
            .into_any_element();
    }

    let mut row = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_y(px(2.0))
        .text_size(px(font_size))
        .line_height(px(font_size * 1.65))
        .text_color(base_color);

    for span in spans {
        match span {
            InlineSpan::Text(t) => {
                // Preserve leading/trailing single word-space transitions cleanly
                let trimmed_start = t.starts_with(' ');
                let trimmed_end = t.ends_with(' ');
                let core = t.trim();
                if !core.is_empty() {
                    row = row.child(
                        div()
                            .when(trimmed_start, |el| el.pl(px(4.0)))
                            .when(trimmed_end, |el| el.pr(px(4.0)))
                            .when(strikethrough_all, |el| el.line_through())
                            .child(core.to_string()),
                    );
                }
            }
            InlineSpan::Code(code) => {
                row = row.child(
                    div()
                        .px(px(5.0))
                        .py(px(2.0))
                        .rounded(px(4.0))
                        .bg(tokens.secondary.alpha(0.90))
                        .font_family(MONO_FONT_FAMILY)
                        .text_size(px((font_size - 1.5).max(11.0)))
                        .line_height(px(font_size * 1.35))
                        .text_color(tokens.foreground)
                        .child(code),
                );
            }
            InlineSpan::Bold(b) => {
                row = row.child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.foreground)
                        .when(strikethrough_all, |el| el.line_through())
                        .child(b),
                );
            }
            InlineSpan::Italic(it) => {
                row = row.child(
                    div()
                        .italic()
                        .text_color(base_color)
                        .when(strikethrough_all, |el| el.line_through())
                        .child(it),
                );
            }
            InlineSpan::Strikethrough(st) => {
                row = row.child(
                    div()
                        .line_through()
                        .text_color(tokens.muted_foreground)
                        .child(st),
                );
            }
            InlineSpan::Link { label, .. } => {
                row = row.child(
                    div()
                        .text_color(tokens.primary)
                        .underline()
                        .child(label),
                );
            }
        }
    }

    row.into_any_element()
}

#[allow(dead_code)]
pub(super) fn render_markdown_document(tokens: &NetcattyTokens, markdown: &str) -> AnyElement {
    let blocks = parse_markdown_blocks(markdown);
    if blocks.is_empty() {
        return div()
            .text_size(px(14.0))
            .text_color(tokens.muted_foreground)
            .child("Nothing to preview yet.")
            .into_any_element();
    }

    let fg = tokens.foreground;
    let body_fg = tokens.foreground.alpha(0.92);
    let muted = tokens.muted_foreground;
    let border = tokens.border.alpha(0.60);

    let mut doc = div()
        .w_full()
        .max_w(px(820.0))
        .flex()
        .flex_col()
        .gap(px(10.0));

    for block in blocks {
        match block {
            MarkdownBlock::Heading { level, text } => {
                let (size, weight, mt) = match level {
                    1 => (24.0, FontWeight::BOLD, 6.0),
                    2 => (19.0, FontWeight::SEMIBOLD, 10.0),
                    3 => (16.0, FontWeight::SEMIBOLD, 8.0),
                    _ => (14.5, FontWeight::SEMIBOLD, 6.0),
                };
                doc = doc.child(
                    div()
                        .pt(px(mt))
                        .pb(px(2.0))
                        .font_weight(weight)
                        .child(render_inline_content(tokens, &text, size, fg, false)),
                );
            }
            MarkdownBlock::MathBlock { source, rendered } => {
                doc = doc.child(
                    div()
                        .id(SharedString::from(format!("note-math-block-{}", source.len())))
                        .w_full()
                        .my(px(8.0))
                        .py(px(6.0))
                        .overflow_x_scroll()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(14.0 * 1.45))
                        .text_color(fg)
                        .child(rendered),
                );
            }
            MarkdownBlock::CodeBlock { language, lines } => {
                doc = doc.child(
                    div()
                        .w_full()
                        .my(px(4.0))
                        .rounded(px(8.0))
                        .bg(tokens.secondary.alpha(0.55))
                        .border_1()
                        .border_color(border)
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .when_some(language, |box_el, lang| {
                            box_el.child(
                                div()
                                    .px(px(12.0))
                                    .py(px(4.0))
                                    .border_b_1()
                                    .border_color(tokens.border.alpha(0.40))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .font_family(MONO_FONT_FAMILY)
                                            .text_size(px(10.5))
                                            .text_color(muted)
                                            .child(lang),
                                    ),
                            )
                        })
                        .child(
                            div()
                                .px(px(12.0))
                                .py(px(10.0))
                                .flex()
                                .flex_col()
                                .gap(px(3.0))
                                .children(lines.into_iter().enumerate().map(|(idx, line)| {
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_start()
                                        .gap(px(12.0))
                                        .font_family(MONO_FONT_FAMILY)
                                        .text_size(px(13.0))
                                        .line_height(px(20.0))
                                        .child(
                                            div()
                                                .w(px(20.0))
                                                .flex_shrink_0()
                                                .text_right()
                                                .text_color(muted.alpha(0.60))
                                                .child(format!("{}", idx + 1)),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_color(fg)
                                                .child(if line.is_empty() {
                                                    " ".to_string()
                                                } else {
                                                    line
                                                }),
                                        )
                                })),
                        ),
                );
            }
            MarkdownBlock::OrderedListItem { marker, text } => {
                doc = doc.child(
                    div()
                        .w_full()
                        .pl(px(6.0))
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap(px(8.0))
                        .child(
                            div()
                                .w(px(20.0))
                                .flex_shrink_0()
                                .text_right()
                                .text_size(px(14.5))
                                .line_height(px(24.0))
                                .text_color(muted)
                                .child(marker),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(render_inline_content(tokens, &text, 14.5, body_fg, false)),
                        ),
                );
            }
            MarkdownBlock::UnorderedListItem { text } => {
                doc = doc.child(
                    div()
                        .w_full()
                        .pl(px(10.0))
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap(px(10.0))
                        .child(
                            div()
                                .h(px(24.0))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .child(
                                    div()
                                        .w(px(5.0))
                                        .h(px(5.0))
                                        .rounded_full()
                                        .bg(muted.alpha(0.85)),
                                ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(render_inline_content(tokens, &text, 14.5, body_fg, false)),
                        ),
                );
            }
            MarkdownBlock::TaskListItem { checked, text } => {
                doc = doc.child(
                    div()
                        .w_full()
                        .pl(px(6.0))
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap(px(8.0))
                        .child(
                            div()
                                .h(px(24.0))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .child(
                                    Icon::new(if checked {
                                        IconName::SquareCheck
                                    } else {
                                        IconName::Square
                                    })
                                    .size(px(14.0))
                                    .text_color(if checked { tokens.primary } else { muted }),
                                ),
                        )
                        .child(div().flex_1().min_w_0().child(render_inline_content(
                            tokens,
                            &text,
                            14.5,
                            if checked { muted } else { body_fg },
                            checked,
                        ))),
                );
            }
            MarkdownBlock::Blockquote { lines } => {
                doc = doc.child(
                    div()
                        .w_full()
                        .my(px(4.0))
                        .pl(px(14.0))
                        .pr(px(12.0))
                        .py(px(8.0))
                        .border_l(px(3.0))
                        .border_color(tokens.primary.alpha(0.65))
                        .bg(tokens.secondary.alpha(0.32))
                        .rounded_r(px(6.0))
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .children(lines.into_iter().map(|line| {
                            render_inline_content(tokens, &line, 14.0, muted, false)
                        })),
                );
            }
            MarkdownBlock::HorizontalRule => {
                doc = doc.child(
                    div()
                        .w_full()
                        .h(px(1.0))
                        .my(px(8.0))
                        .bg(tokens.border.alpha(0.75)),
                );
            }
            MarkdownBlock::Paragraph { text } => {
                doc = doc.child(render_inline_content(tokens, &text, 14.5, body_fg, false));
            }
        }
    }

    doc.into_any_element()
}

pub(super) fn note_share_button<V: 'static>(
    share_focus: &FocusHandle, first: &FocusHandle, muted: Hsla, fg: Hsla, hover_bg: Hsla,
    ui: UiTokens, menu_open: bool,
    on_export_btn: impl Fn(&mut V, NotesAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let label = netcatty_ui::i18n::Messages::current(cx).text("notes.export.share");
    let first_on_click = first.clone();
    let first_on_key = first.clone();
    let on_export_key = on_export_btn.clone();
    div()
        .id("note-export-menu-btn").debug_selector(|| "note-export-menu-btn".into())
        .role(Role::Button)
        .aria_label(label)
        .when(!menu_open, |button| button.tooltip(netcatty_ui::controls::nc_tooltip_builder(label, ui)))
        .track_focus(share_focus)
        .tab_index(0)
        .w(px(32.0))
        .h(px(32.0))
        .flex_shrink_0()
        .rounded(px(6.0))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .text_color(muted)
        .hover(move |s| s.bg(hover_bg).text_color(fg))
        .on_key_down(cx.listener(move |v, ev: &KeyDownEvent, w, cx| {
            if matches!(ev.keystroke.key.as_str(), "enter" | "space") {
                w.prevent_default();
                cx.stop_propagation();
                on_export_key(v, NotesAction::ToggleExportMenu, w, cx);
                w.focus(&first_on_key, cx);
            }
        }))
        .on_click(cx.listener(move |v, _, w, cx| {
            on_export_btn(v, NotesAction::ToggleExportMenu, w, cx);
            w.focus(&first_on_click, cx);
        }))
        .child(Icon::new(IconName::Share2).size(px(16.0)))
}

#[derive(Clone)]
pub(super) struct NotesInlineRename {
    pub(super) item: TreeItem,
    pub(super) rev: u64,
    pub(super) field: Entity<InputState>,
    pub(super) _subscription: std::rc::Rc<Subscription>,
    pub(super) committed: std::rc::Rc<std::cell::Cell<bool>>,
}

#[derive(Clone)]
pub(super) struct NotesHostPickerState {
    pub(super) body_key: String,
    pub(super) open: bool,
    pub(super) query: String,
    pub(super) trigger: char,
    pub(super) selected_index: usize,
    pub(super) scroll: ScrollHandle,
    pub(super) capture: Option<CapturedRange>,
    pub(super) anchor_bounds: Option<Bounds<Pixels>>,
}

#[derive(Clone)]
pub(super) struct NotesHoveredLink {
    pub(super) body_key: String,
    pub(super) href: String,
    pub(super) label: String,
    pub(super) target: NoteLinkTarget,
    pub(super) left: f32,
    pub(super) top: f32,
}

#[derive(Default)]
pub(super) struct NotesUiTransientState {
    pub(super) compact_header: bool,
    pub(super) header_height: Pixels,
    pub(super) header_motion: super::scroll::HeaderMotion,
    pub(super) source_selection: super::workspace_pane::SourceSelectionHistory,
    pub(super) outline: Option<(String, std::rc::Rc<[NoteHeadingItem]>)>,
    pub(super) focused_new_folder_rev: Option<u64>,
    pub(super) folder_input_sub: Option<(String, Subscription)>,
    pub(super) inline_rename: Option<NotesInlineRename>,
    pub(super) wired_block_key: Option<String>,
    pub(super) wired_block_subscriptions: Vec<Subscription>,
    pub(super) pending_wire_key: Option<String>,
    pub(super) active_hosts: NoteHosts,
    pub(super) image_drag: Option<WeakEntity<Option<image_resize::Drag>>>,
    pub(super) canvas_bounds: HashMap<String, Bounds<Pixels>>,
    pub(super) host_picker: Option<NotesHostPickerState>,
    pub(super) hovered_link: Option<NotesHoveredLink>,
    pub(super) last_link_activation: Option<(String, Instant)>,
}

pub(super) fn notes_block_leaf_plain_text(text: &str) -> String {
    normalize_note_heading_text(&text.replace('\u{FFFC}', ""))
}

pub(super) fn find_heading_block_id(
    ed: &BlockEditorState,
    level: u8,
    text: &str,
    occurrence: usize,
) -> Option<BlockId> {
    let wanted = normalize_note_heading_text(text);
    let mut seen = 0usize;
    for leaf in ed.model().document().leaves() {
        if leaf.kind() != (BlockKind::Heading { level }) {
            continue;
        }
        let leaf_text = leaf.text().map(notes_block_leaf_plain_text).unwrap_or_default();
        if leaf_text == wanted {
            if seen == occurrence {
                return Some(leaf.id());
            }
            seen += 1;
        }
    }
    None
}

pub(super) fn align_block_caret_to_top(
    block_ed: Entity<BlockEditorState>,
    attempts_left: u8,
    window: &mut Window,
    cx: &mut App,
) {
    let caret_bounds = block_ed.update(cx, |ed, cx| {
        ed.bounds_for_range(0..0, Bounds::default(), window, cx)
    });
    let scroll_handle = block_ed.read(cx).scroll_handle();
    if let (Some(caret), Some(handle)) = (caret_bounds, scroll_handle) {
        let view_top = handle.bounds().top() + px(14.0);
        let max_y = handle.max_offset().y;
        let current = handle.offset();
        let next_y = (current.y + (view_top - caret.top())).clamp(-max_y, px(0.0));
        if (next_y - current.y).abs() > px(0.5) {
            handle.set_offset(point(current.x, next_y));
            window.refresh();
        }
        return;
    }
    if attempts_left > 0 {
        window.on_next_frame(move |window, cx| {
            align_block_caret_to_top(block_ed, attempts_left - 1, window, cx);
        });
    }
}

// Scroll the source and its gutter together without moving the editing selection.
// A new heading click, manual scroll or viewport clamp interrupts the animation.
fn scroll_source_outline(
    editor: Entity<EditorState>,
    expected: f64,
    target: f64,
    frames: u8,
    window: &mut Window,
    cx: &mut App,
) {
    let current = editor.read(cx).scroll_y_f64();
    if (current - expected).abs() > 0.01 || current == target {
        return;
    }
    let remaining = (frames - 1) as f64 / frames as f64;
    let next = target + (current - target) * remaining.powi(3);
    editor.update(cx, |ed, cx| ed.scroll_by_y_f64(next - current, cx));
    if frames > 1 {
        window.on_next_frame(move |window, cx| {
            scroll_source_outline(editor, next, target, frames - 1, window, cx);
        });
    }
}

pub(super) fn scroll_note_editor_to_heading(
    input_owner: gpui_kit::WindowId,
    body_key: &str,
    mode: NoteEditorMode,
    level: u8,
    text: &str,
    line: usize,
    occurrence: usize,
    window: &mut Window,
    cx: &mut App,
) {
    match mode {
        NoteEditorMode::Source => {
            if let Some(code_ed) = get_code_editor_entity(input_owner, body_key, cx) {
                let ed = code_ed.read(cx);
                let height = ed.line_height().map(f32::from).unwrap_or(VaultLiveCodeEditor::LINE_HEIGHT_PX);
                let target = -(line.saturating_sub(1) as f64 * height as f64 - 12.0).max(0.0);
                let start = ed.scroll_y_f64();
                let frames = if cx.reduce_motion() { 1 } else { 12 };
                scroll_source_outline(code_ed, start, target, frames, window, cx);
            }
        }
        NoteEditorMode::LivePreview | NoteEditorMode::Reading => {
            if let Some(block_ed) = get_block_editor_entity(input_owner, body_key, cx) {
                let target_block = {
                    let ed = block_ed.read(cx);
                    find_heading_block_id(ed, level, text, occurrence)
                };
                if let Some(block_id) = target_block {
                    block_ed.update(cx, |ed, cx| {
                        let _ = ed.set_selection(
                            BlockSelection::caret(BlockPosition::new(block_id, 0)),
                            cx,
                        );
                        ed.reveal_caret(cx);
                    });
                    window.on_next_frame(move |window, cx| {
                        align_block_caret_to_top(block_ed, 2, window, cx);
                    });
                }
            }
        }
    }
}

pub(super) type NotesActionCallback = std::rc::Rc<dyn Fn(NotesAction, &mut Window, &mut App) + 'static>;

pub(super) fn notes_action_callback<V: 'static>(
    cx: &Context<V>,
    on_action: impl Fn(&mut V, NotesAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> NotesActionCallback {
    let weak = cx.entity().downgrade();
    std::rc::Rc::new(move |action: NotesAction, window: &mut Window, cx: &mut App| {
        if let Some(view) = weak.upgrade() {
            let cb = on_action.clone();
            view.update(cx, |v, cx| cb(v, action, window, cx));
        }
    })
}

pub(super) fn dispatch_note_link_target_cb(
    input_owner: gpui_kit::WindowId,
    target: NoteLinkTarget,
    dedup_key: &str,
    dispatch: &NotesActionCallback,
    window: &mut Window,
    cx: &mut App,
) {
    {
        let st = WindowState::<NotesUiTransientState>::get_mut(input_owner, cx);
        let now = Instant::now();
        if let Some((ref prev_key, prev_at)) = st.last_link_activation {
            if prev_key == dedup_key && now.duration_since(prev_at).as_millis() < 350 {
                return;
            }
        }
        st.last_link_activation = Some((dedup_key.to_string(), now));
        st.hovered_link = None;
    }
    let action = match target {
        NoteLinkTarget::Host(NoteHostLinkOpenTarget::SavedHost { host_id, .. }) => {
            NotesAction::ConnectLinkedHost(host_id)
        }
        NoteLinkTarget::Host(NoteHostLinkOpenTarget::DraftSsh {
            label,
            hostname,
            username,
            port,
        }) => NotesAction::ConnectSshLink {
            label,
            hostname,
            username,
            port,
        },
        NoteLinkTarget::ExternalUrl(url) => NotesAction::OpenExternalLink(url),
    };
    dispatch(action, window, cx);
}

pub(super) fn sync_host_picker_from_block_editor(
    input_owner: gpui_kit::WindowId,
    body_key: &str,
    block_ed: &Entity<BlockEditorState>,
    hosts: &[NoteHostCandidate],
    window: &mut Window,
    cx: &mut App,
) {
    let has_ssh_candidates = hosts.iter().any(is_ssh_candidate_host);
    if !has_ssh_candidates {
        let st = WindowState::<NotesUiTransientState>::get_mut(input_owner, cx);
        if st.host_picker.take().is_some() {
            window.refresh();
        }
        return;
    }

    let extracted = {
        let ed = block_ed.read(cx);
        if ed.is_readonly()
            || !ed.model().selection().is_collapsed()
            || ed.block_kind_at_caret() == Some(BlockKind::CodeBlock)
        {
            None
        } else if let Some(prefix) = ed.model().caret_prefix().map(str::to_owned) {
            get_host_picker_trigger_range(&prefix).map(|trigger| {
                let len = prefix.len().saturating_sub(trigger.start_offset);
                let capture = ed.capture_suffix(len).ok();
                let utf16_pos = prefix.encode_utf16().count();
                (trigger, capture, utf16_pos)
            })
        } else {
            None
        }
    };

    let Some((trigger, capture, utf16_pos)) = extracted else {
        let st = WindowState::<NotesUiTransientState>::get_mut(input_owner, cx);
        if st.host_picker.take().is_some() {
            window.refresh();
        }
        return;
    };

    let filtered_len = filter_host_picker_hosts(hosts, &trigger.query).len();
    let anchor_bounds = block_ed.update(cx, |ed, cx| {
        ed.bounds_for_range(utf16_pos..utf16_pos, Bounds::default(), window, cx)
    });

    let need_geometry_retry = anchor_bounds.is_none();
    {
        let st = WindowState::<NotesUiTransientState>::get_mut(input_owner, cx);
        let (next_idx, scroll) = match st.host_picker.as_ref() {
            Some(prev)
                if prev.open
                    && prev.body_key == body_key
                    && prev.query == trigger.query
                    && filtered_len > 0 =>
            {
                (prev.selected_index.min(filtered_len - 1), prev.scroll.clone())
            }
            _ => (0, ScrollHandle::new()),
        };
        st.host_picker = Some(NotesHostPickerState {
            body_key: body_key.to_string(),
            open: true,
            query: trigger.query,
            trigger: trigger.trigger,
            selected_index: next_idx,
            scroll,
            capture,
            anchor_bounds,
        });
    }

    if need_geometry_retry {
        let block_ed_retry = block_ed.clone();
        let key_retry = body_key.to_string();
        window.on_next_frame(move |window, cx| {
            let bounds = block_ed_retry.update(cx, |ed, cx| {
                ed.bounds_for_range(utf16_pos..utf16_pos, Bounds::default(), window, cx)
            });
            if let Some(bounds) = bounds {
                let st = WindowState::<NotesUiTransientState>::get_mut(input_owner, cx);
                if let Some(picker) = st.host_picker.as_mut().filter(|p| p.body_key == key_retry) {
                    picker.anchor_bounds = Some(bounds);
                    window.refresh();
                }
            }
        });
    }
    window.refresh();
}

pub(crate) fn accept_host_picker_selection_cb(
    input_owner: gpui_kit::WindowId,
    body_key: &str,
    host: &NoteHostCandidate,
    block_ed: &Entity<BlockEditorState>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let captured = WindowState::<NotesUiTransientState>::get_existing_mut(input_owner, cx)
        .and_then(|st| st.host_picker.take())
        .filter(|p| p.body_key == body_key)
        .and_then(|p| p.capture);

    let label = get_host_link_label(host);
    let url = format_ssh_deep_link_for_host(host);

    let applied: Option<()> = block_ed.update(cx, |ed, cx| {
        if ed.is_readonly() {
            return None;
        }
        let mut cap = captured.filter(|c| ed.is_capture_current(c)).or_else(|| {
            let prefix = ed.model().caret_prefix()?;
            let trigger = get_host_picker_trigger_range(prefix)?;
            let len = prefix.len().saturating_sub(trigger.start_offset);
            ed.capture_suffix(len).ok()
        })?;
        if ed.replace_captured(&mut cap, &label, cx).is_err() {
            return None;
        }
        if let Some(head) = ed.model().caret() {
            let start = BlockPosition::new(head.block, head.offset.saturating_sub(label.len()));
            if start.offset < head.offset {
                let _ = ed.set_selection(BlockSelection::Text { anchor: start, head }, cx);
                ed.set_link(Some(&url), cx);
                let _ = ed.set_selection(BlockSelection::caret(head), cx);
            }
        }
        ed.focus(window, cx);
        Some(())
    });
    window.refresh();
    applied.is_some()
}

pub(super) fn ensure_note_block_editor_wired_cb(
    input_owner: gpui_kit::WindowId,
    body_key: &str,
    note_id: &str,
    mode: NoteEditorMode,
    block_ed: &Entity<BlockEditorState>,
    dispatch: NotesActionCallback,
    window: &mut Window,
    cx: &mut App,
) {
    let already_wired = WindowState::<NotesUiTransientState>::get(input_owner, cx)
        .is_some_and(|st| st.wired_block_key.as_deref() == Some(body_key));
    if already_wired {
        return;
    }

    let key_owned = body_key.to_string();
    let nid_owned = note_id.to_string();
    let sub = window.subscribe(block_ed, cx, move |entity, event: &BlockEditorEvent, window, cx| {
        let hosts = WindowState::<NotesUiTransientState>::get(input_owner, cx)
            .map(|st| st.active_hosts.clone())
            .unwrap_or_default();
        match event {
            BlockEditorEvent::Changed { .. } | BlockEditorEvent::SelectionChanged => {
                if mode == NoteEditorMode::LivePreview {
                    // The toolbar is a sibling of the editor. Selection-only changes
                    // (including stored marks at the caret) do not update the note.
                    window.refresh();
                    sync_host_picker_from_block_editor(
                        input_owner,
                        &key_owned,
                        &entity,
                        &hosts,
                        window,
                        cx,
                    );
                }
            }
            BlockEditorEvent::Blur => {
                let st = WindowState::<NotesUiTransientState>::get_mut(input_owner, cx);
                if st.host_picker.take().is_some() {
                    window.refresh();
                }
            }
            BlockEditorEvent::LinkHovered { url } => {
                if mode != NoteEditorMode::LivePreview {
                    return;
                }
                let mouse_pos = window.mouse_position();
                if let Some(url_str) = url.as_ref() {
                    let (href, label) = {
                        let ed = entity.read(cx);
                        if let Some((bid, range, link_url)) = ed.link_at(mouse_pos) {
                            let lbl = ed
                                .model()
                                .document()
                                .block(bid)
                                .and_then(|b| b.text())
                                .and_then(|t| t.get(range))
                                .map(|s| s.replace('\u{FFFC}', ""))
                                .filter(|s| !s.trim().is_empty())
                                .unwrap_or_else(|| link_url.to_string());
                            (link_url.to_string(), lbl)
                        } else {
                            (url_str.to_string(), url_str.to_string())
                        }
                    };
                    if let Some(target) = classify_note_link_action(&hosts, &href, Some(&label)) {
                        let st = WindowState::<NotesUiTransientState>::get_mut(input_owner, cx);
                        if let Some(canvas) = st.canvas_bounds.get(&key_owned).copied() {
                            let container_w = f32::from(canvas.size.width);
                            let container_h = f32::from(canvas.size.height);
                            let left = (f32::from(mouse_pos.x - canvas.origin.x) + 8.0)
                                .clamp(0.0, (container_w - LINK_ACTION_SIZE - 6.0).max(0.0));
                            let top = (f32::from(mouse_pos.y - canvas.origin.y) - 18.0)
                                .clamp(0.0, (container_h - LINK_ACTION_SIZE - 6.0).max(0.0));
                            st.hovered_link = Some(NotesHoveredLink {
                                body_key: key_owned.clone(),
                                href,
                                label,
                                target,
                                left,
                                top,
                            });
                            window.refresh();
                            return;
                        }
                    }
                    let st = WindowState::<NotesUiTransientState>::get_mut(input_owner, cx);
                    if st.hovered_link.take().is_some() {
                        window.refresh();
                    }
                } else {
                    let st = WindowState::<NotesUiTransientState>::get_mut(input_owner, cx);
                    let keep = st.hovered_link.as_ref().is_some_and(|hl| {
                        st.canvas_bounds.get(&key_owned).is_some_and(|canvas| {
                            let px_x = f32::from(mouse_pos.x - canvas.origin.x);
                            let px_y = f32::from(mouse_pos.y - canvas.origin.y);
                            is_pointer_inside_link_action_hover_zone(hl.left, hl.top, px_x, px_y)
                        })
                    });
                    if !keep && st.hovered_link.take().is_some() {
                        window.refresh();
                    }
                }
            }
            BlockEditorEvent::EditLinkRequested { .. } if mode == NoteEditorMode::LivePreview => {
                if let Some(dialog) = insert_dialog::InsertDialog::new(
                    &key_owned, MarkdownAction::Link, &entity, window, cx,
                ) {
                    dispatch(NotesAction::OpenInsertDialog(dialog), window, cx);
                }
            }
            BlockEditorEvent::LinkClicked { url } => {
                let mouse_pos = window.mouse_position();
                let (href, label) = {
                    let ed = entity.read(cx);
                    if let Some((bid, range, link_url)) = ed.link_at(mouse_pos) {
                        let lbl = ed
                            .model()
                            .document()
                            .block(bid)
                            .and_then(|b| b.text())
                            .and_then(|t| t.get(range))
                            .map(|s| s.replace('\u{FFFC}', ""))
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| link_url.to_string());
                        (link_url.to_string(), lbl)
                    } else {
                        (url.to_string(), url.to_string())
                    }
                };
                if let Some(target) = classify_note_link_action(&hosts, &href, Some(&label)) {
                    let dedup = format!("click:{nid_owned}:{href}");
                    dispatch_note_link_target_cb(
                        input_owner,
                        target,
                        &dedup,
                        &dispatch,
                        window,
                        cx,
                    );
                }
            }
            _ => {}
        }
    });

    let st = WindowState::<NotesUiTransientState>::get_mut(input_owner, cx);
    st.wired_block_key = Some(body_key.to_string());
    st.wired_block_subscriptions = vec![sub];
    if mode == NoteEditorMode::LivePreview {
        let focus = block_ed.focus_handle(cx);
        let editor = block_ed.downgrade();
        let key_body = body_key.to_owned();
        // Native editor actions run before capture_key_down.
        let keys = cx.intercept_keystrokes(move |event, w, cx| {
            if input_owner != w.window_handle().window_id() || !focus.is_focused(w) {
                return;
            }
            let key = &event.keystroke;
            let Some(editor) = editor.upgrade() else { return };
            if !handle_host_picker_key(input_owner, &key_body, &editor, &key.key, w, cx) {
                if key.modifiers != gpui_kit::Modifiers::secondary_key(cx) {
                    return;
                }
                if key.key.eq_ignore_ascii_case("k") {
                    editor.update(cx, |ed, cx| ed.request_link_edit(cx));
                } else if !key.key.eq_ignore_ascii_case("v") || !canvas::paste_html(&editor, cx) {
                    return;
                }
            }
            w.prevent_default();
            cx.stop_propagation();
        });
        let st = WindowState::<NotesUiTransientState>::get_mut(input_owner, cx);
        st.wired_block_subscriptions.push(keys);
    }
    let st = WindowState::<NotesUiTransientState>::get_mut(input_owner, cx);
    st.pending_wire_key = None;
}

