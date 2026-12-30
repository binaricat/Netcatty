use super::super::*;
use gpui_kit::component::{
    button::{Button, ButtonVariants},
    menu::{DropdownMenu, PopupMenuItem},
};
use netcatty_ui::markdown_editor::{BlockRef, EditorCommand};
use std::collections::HashMap;

const GUTTER: f32 = 34.6;
pub(super) const FIRST_MARGIN: f32 = 4.;
pub(super) const MIN_HEIGHT: f32 = 35.2;
pub(super) const CODE_LEFT: f32 = 40.;
pub(super) const ACTIONS: f32 = 76.8;

const LANGUAGES: &[(&str, &str)] = &[
    ("bash", "Bash"),
    ("c", "C"),
    ("conf", "Config"),
    ("cpp", "C++"),
    ("csharp", "C#"),
    ("css", "CSS"),
    ("dockerfile", "Dockerfile"),
    ("env", "Env"),
    ("go", "Go"),
    ("html", "HTML"),
    ("ini", "INI"),
    ("java", "Java"),
    ("javascript", "JavaScript"),
    ("js", "JavaScript"),
    ("json", "JSON"),
    ("jsx", "JavaScript (React)"),
    ("latex", "LaTeX"),
    ("markdown", "Markdown"),
    ("md", "Markdown"),
    ("nginx", "Nginx"),
    ("plaintext", "Plain text"),
    ("python", "Python"),
    ("rust", "Rust"),
    ("sh", "Shell"),
    ("shell", "Shell"),
    ("sql", "SQL"),
    ("tex", "TeX"),
    ("toml", "TOML"),
    ("ts", "TypeScript"),
    ("tsx", "TypeScript (React)"),
    ("typescript", "TypeScript"),
    ("yaml", "YAML"),
    ("yml", "YAML"),
    ("zsh", "Zsh"),
];

#[derive(Default)]
struct Actions {
    open: bool,
    copied: Option<Task<()>>,
    keep_viewport: std::cell::Cell<bool>,
}

impl Actions {
    fn confirm_copy(&mut self, code: &str, cx: &mut Context<Self>) {
        // GPUI writes return no status. A missing or stale readback must also
        // cancel the previous click's success indicator.
        let actual = cx.read_from_clipboard().and_then(|item| item.text());
        self.copied = if actual.as_deref() == Some(code) {
            Some(cx.spawn(async move |state, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(1500))
                    .await;
                let _ = state.update(cx, |s, cx| {
                    s.copied = None;
                    cx.notify();
                });
            }))
        } else {
            crate::chrome::overlays::toast_error(
                crate::chrome::i18n::Messages::current(cx).text("notes.codeBlock.copyFailed"),
                None,
            );
            None
        };
        cx.notify();
    }
}

fn set_language(
    editor: &mut BlockEditorState,
    id: BlockId,
    lang: &str,
    cx: &mut Context<BlockEditorState>,
) {
    if editor.is_readonly()
        || editor.is_composing()
        || !editor
            .model()
            .document()
            .block(id)
            .is_some_and(|b| b.kind() == BlockKind::CodeBlock)
    {
        return;
    }
    // SetCodeBlock targets the selection head and returns a caret, even for
    // a metadata-only edit. Keep both original endpoints and their affinity.
    let selection = editor.selection().clone();
    if editor.model().caret().is_none_or(|pos| pos.block != id)
        && editor
            .set_selection(BlockSelection::caret(BlockPosition::new(id, 0)), cx)
            .is_err()
    {
        return;
    }
    let _ = editor.run(
        EditorCommand::SetCodeBlock {
            lang: Some(lang.into()),
        },
        cx,
    );
    if editor.selection() != &selection {
        let _ = editor.set_selection(selection, cx);
    }
}

fn toolbar(
    editor: Entity<BlockEditorState>,
    id: BlockId,
    lang: SharedString,
    compact: bool,
    actions: Entity<Actions>,
    ui: UiTokens,
    cx: &App,
) -> impl IntoElement + use<> {
    let reading = editor.read(cx).is_readonly();
    let label = LANGUAGES
        .iter()
        .find(|(key, _)| *key == lang.as_ref())
        .map(|(_, label)| SharedString::from(*label))
        .unwrap_or_else(|| {
            if lang.is_empty() {
                "Plain text".into()
            } else {
                lang.clone()
            }
        });
    let menu_editor = editor.clone();
    let editor_focus = editor.focus_handle(cx);
    let menu_actions = actions.clone();
    let language_actions = actions.clone();
    let copied = actions.read(cx).copied.is_some();
    let icon_only = compact || label.len() > 18;
    let trigger = Button::new("language")
        .ghost()
        .compact()
        .h(px(23.))
        .text_size(px(11.))
        .map(|button| {
            if icon_only {
                button
                    .w(px(23.))
                    .icon(IconName::Code)
                    .accessibility_label(label.clone())
            } else {
                button.label(label.clone()).dropdown_caret(true)
            }
        })
        .dropdown_menu(move |mut menu, _, _| {
            for &(key, label) in LANGUAGES {
                let editor = menu_editor.clone();
                let actions = language_actions.clone();
                menu = menu.item(
                    PopupMenuItem::new(label)
                        .checked(key == lang.as_ref())
                        .on_click(move |_, _, cx| {
                            editor.update(cx, |ed, cx| set_language(ed, id, key, cx));
                            actions.read(cx).keep_viewport.set(true);
                        }),
                );
            }
            menu.scrollable(true).max_h(px(420.))
        })
        .on_open_change(move |open, window, cx| {
            // The popover restores focus before this callback. A highlighted
            // range must not receive typing until the user re-enters the note.
            if !*open && editor_focus.is_focused(window) {
                window.blur(cx);
            }
            menu_actions.update(cx, |s, cx| {
                s.open = *open;
                cx.notify();
            })
        });
    let messages = crate::chrome::i18n::Messages::current(cx);
    div()
        .absolute()
        .flex()
        .items_center()
        .block_mouse_except_scroll()
        .when(reading, |el| el.top(px(3.2)).right(px(2.4)))
        .when(!reading, |el| {
            el.top(px(5.6))
                .right(px(5.6))
                .gap(px(4.))
                .px(px(4.))
                .h(px(32.))
                .bg(ui.background)
                .border_1()
                .border_color(ui.border.alpha(0.65))
                .rounded(px(6.))
                .shadow_sm()
                .map(|el| {
                    if icon_only {
                        el.child(div().id("language-hint").child(trigger).tooltip(move |w, cx| {
                            netcatty_ui::controls::text_tooltip(label.clone()).build(w, cx)
                        }))
                    } else {
                        el.child(trigger)
                    }
                })
        })
        .child(
            div()
                .id("copy")
                .role(Role::Button)
                .aria_label(messages.text(if copied {
                    "notes.codeBlock.copied"
                } else {
                    "action.copy"
                }))
                .debug_selector(|| "note-fence-copy".to_owned())
                .cursor_pointer()
                .size(px(if reading { 23.2 } else { 22. }))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .text_color(if copied {
                    ui.foreground
                } else {
                    ui.muted_foreground
                })
                .hover(|s| {
                    if reading {
                        s.bg(ui.secondary).text_color(ui.foreground)
                    } else {
                        s.bg(rgb(EMERALD_500).alpha(0.12))
                            .text_color(rgb(EMERALD_500))
                    }
                })
                .child(
                    Icon::new(if copied {
                        IconName::Check
                    } else {
                        IconName::Copy
                    })
                    .size(px(10.)),
                )
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    let Some(block) = editor.read(cx).model().document().block(id) else {
                        return;
                    };
                    let Some(code) = block
                        .text()
                        .filter(|_| block.kind() == BlockKind::CodeBlock)
                    else {
                        return;
                    };
                    let code = code.to_owned();
                    cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
                    actions.update(cx, |s, cx| s.confirm_copy(&code, cx));
                }),
        )
}

// gpui-base 0.12 carries the root projection index through quotes, but
// replaces it with the item index in a list. BlockEditor splits only root
// lists into chunks of 32. These indices name layouts, never edit targets.
fn collect_fences(block: BlockRef<'_>, ix: usize, slots: &mut Vec<(usize, BlockId)>) {
    match block.kind() {
        BlockKind::CodeBlock => slots.push((ix, block.id())),
        BlockKind::List { .. } => {
            for (index, child) in block.children().enumerate() {
                collect_fences(child, index, slots);
            }
        }
        BlockKind::Blockquote | BlockKind::ListItem { .. } => {
            for child in block.children() {
                collect_fences(child, ix, slots);
            }
        }
        _ => {}
    }
}

pub(super) fn decorations(
    editor: Entity<BlockEditorState>,
    ui: UiTokens,
    code_size: f32,
    family: SharedString,
    labels: Vec<(SharedString, Option<SharedString>)>,
    replaced: &std::collections::HashSet<BlockId>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let mut units = Vec::new();
    let root = editor.read(cx).model().document().root();
    let first = root.children().next().map(|b| b.id());
    for (ix, block) in root.children().enumerate() {
        if replaced.contains(&block.id()) { continue; }
        let mut slots = Vec::new();
        if matches!(block.kind(), BlockKind::List { .. }) {
            for (i, item) in block.children().enumerate() {
                if i % 32 == 0 && !slots.is_empty() {
                    units.push(std::mem::take(&mut slots));
                }
                collect_fences(item, i % 32, &mut slots);
            }
        } else {
            collect_fences(block, ix, &mut slots);
        }
        if !slots.is_empty() {
            units.push(slots);
        }
    }
    // Take each handle once. It is shared by all occurrences of the layout
    // key in this frame, and must not retain bounds when culled next frame.
    let mut handles = HashMap::new();
    for &(ix, _) in units.iter().flatten() {
        handles.entry(ix).or_insert_with(|| {
            let handle = window
                .use_keyed_state(("codeblock-scroll", ix), cx, |_, _| ScrollHandle::default());
            handle.update(cx, |h, _| std::mem::take(h))
        });
    }
    canvas(
        move |canvas, window, cx| {
            let mut elements = Vec::new();
            handles.retain(|_, h| h.bounds().size.width > px(0.));
            // A projection unit mounts as a whole. A short final chunk can
            // reuse all of its keys from the first without actually mounting.
            units.retain(|unit| {
                unit.len() <= labels.len() && unit.iter().all(|(ix, _)| handles.contains_key(ix))
            });
            let absent = units
                .iter()
                .map(Vec::len)
                .sum::<usize>()
                .saturating_sub(labels.len());
            if absent > 0
                && units
                    .iter()
                    .filter(|u| u.len() > absent)
                    .map(Vec::len)
                    .sum::<usize>()
                    == labels.len()
            {
                units.retain(|u| u.len() > absent);
            }
            let slots = units.into_iter().flatten().collect::<Vec<_>>();
            if labels.len() < handles.len() || labels.len() > slots.len() {
                return elements;
            }
            let inset = px(super::super::NOTES_BODY_INSET);
            let left = canvas.left() + inset;
            let mut owners = HashMap::new();
            for &(ix, id) in &slots {
                let entry = owners.entry(ix).or_insert((id, id));
                entry.1 = id;
            }
            // Only the last prepaint of a shared key owns its bounds. When
            // virtualization hides some owners we cannot zip all candidates
            // with the labels. One label per handle gives exact screen order;
            // otherwise only the unambiguous prefix and suffix are usable.
            let mut order = HashMap::new();
            if slots.len() != labels.len() && labels.len() == handles.len() {
                let mut visible = handles.iter().collect::<Vec<_>>();
                visible.sort_by_key(|(_, h)| h.bounds().top());
                for (index, (&ix, _)) in visible.into_iter().enumerate() {
                    order.insert(ix, index);
                }
            }
            let missing = slots.len() - labels.len();
            let shared = |(ix, _): &(usize, BlockId)| owners[ix].0 != owners[ix].1;
            let start = slots.iter().position(shared).unwrap_or(slots.len());
            let end = slots.iter().rposition(shared).unwrap_or(0);
            let mut next: Option<(BlockId, Bounds<Pixels>)> = None;
            for (index, (ix, id)) in slots.into_iter().enumerate().rev() {
                let mut b = handles[&ix].bounds();
                let state = editor.read(cx);
                let Some(block) = state.model().document().block(id) else {
                    continue;
                };
                let nested = block.parent().is_some_and(|p| p.kind() != BlockKind::Root);
                let label = if missing == 0 || index < start {
                    index
                } else if index > end {
                    index - missing
                } else if let Some(&rank) = order.get(&ix) {
                    if shared(&(ix, id)) && nested {
                        continue;
                    }
                    rank
                } else {
                    continue;
                };
                let (code, lang) = &labels[label];
                let anchored = missing == 0 && owners[&ix].1 != id;
                let mut bottom = None;
                if anchored && Some(id) == first && b.left() > left + px(1.) {
                    b = Bounds::new(
                        point(left, canvas.top() + px(8. + FIRST_MARGIN)),
                        size(canvas.size.width - inset * 2., px(MIN_HEIGHT)),
                    );
                } else if anchored {
                    // Walk contiguous siblings backwards from the measured
                    // last fence. A list renders every continuation as last
                    // (no paragraph gap). Never bridge text or another item.
                    let Some((next_id, bounds)) = next else {
                        continue;
                    };
                    let Some(parent) = block.parent() else {
                        continue;
                    };
                    let gap = match parent.kind() {
                        BlockKind::Blockquote => super::PARAGRAPH_GAP,
                        BlockKind::ListItem { .. } => 0.,
                        _ => continue,
                    };
                    if parent
                        .children()
                        .skip_while(|c| c.id() != id)
                        .nth(1)
                        .map(|c| c.id())
                        != Some(next_id)
                    {
                        continue;
                    }
                    b = bounds;
                    bottom = Some(b.top() - px(gap));
                } else if nested != (b.left() > left + px(1.)) {
                    continue;
                }
                let clip = window.content_mask().bounds;
                if block.text() != Some(code.as_ref()) {
                    continue;
                }
                if !anchored {
                    next = Some((id, b));
                    if !clip.intersects(&b) {
                        continue;
                    }
                }
                let show = state.is_readonly()
                    || (state.focus_handle(cx).is_focused(window)
                        && state.model().caret().is_some_and(|p| p.block == id));
                let actions = window.use_keyed_state(
                    ("note-fence-actions", id.as_u64() as usize),
                    cx,
                    |_, _| Actions::default(),
                );
                // Restoring the selection requests a caret reveal, even after
                // blur. The editor just ran it in prepaint; this sibling still
                // has the actual scroll offset used to lay out this frame.
                if actions.read(cx).keep_viewport.take() {
                    if let Some(scroll) = editor.read(cx).scroll_handle() {
                        scroll.set_offset(canvas.origin - scroll.bounds().origin);
                    }
                }
                let line = window.pixel_snap(super::code_line_height(code_size));
                let mut gutter = div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .h_full()
                    .w(px(GUTTER))
                    .border_r_1()
                    .border_color(ui.border.alpha(0.35))
                    .font_family(family.clone())
                    .text_size(px(13.))
                    .line_height(line)
                    .text_color(ui.muted_foreground.alpha(0.75));
                let mut style = window.text_style();
                style.font_family = family.clone();
                let width = b.size.width - px(CODE_LEFT + ACTIONS);
                let run = style.to_run(code.len());
                let Ok(lines) = window.text_system().shape_text(
                    code.clone(),
                    px(code_size),
                    &[run],
                    Some(width.max(px(1.))),
                    None,
                ) else {
                    continue;
                };
                if anchored {
                    b.size.height = lines
                        .iter()
                        .map(|row| row.size(line).height)
                        .sum::<Pixels>()
                        .max(px(MIN_HEIGHT));
                    if let Some(bottom) = bottom {
                        b.origin.y = bottom - b.size.height;
                    }
                    next = Some((id, b));
                    if !clip.intersects(&b) {
                        continue;
                    }
                }
                let show = show || actions.read(cx).open || b.contains(&window.mouse_position());
                // The expanded language name may extend left of the reserved
                // actions column. Keep long code editable even on hover.
                let compact = lines
                    .iter()
                    .take(3)
                    .any(|row| row.width() + px(130.) > width);
                let mut y = px(0.);
                for (i, row) in lines.iter().enumerate() {
                    if b.top() + y > clip.bottom() {
                        break;
                    }
                    if b.top() + y + line >= clip.top() {
                        gutter = gutter.child(
                            div()
                                .absolute()
                                .right(px(17.))
                                .top(y - px(1.))
                                .child((i + 1).to_string()),
                        );
                    }
                    y += row.size(line).height;
                }
                let mut layer = div()
                    .id(("note-fence", id.as_u64() as usize))
                    .w(b.size.width)
                    .h(b.size.height)
                    .on_hover(|_, window, _| window.refresh())
                    .child(gutter)
                    // The renderer also draws its static label in this column.
                    // Keep it clear of the text, selection and caret.
                    .child(
                        div()
                            .absolute()
                            .right_0()
                            .top_0()
                            .w(px(ACTIONS))
                            .h(px(26.))
                            .bg(ui.background),
                    )
                    .when(show, |el| {
                        el.child(toolbar(
                            editor.clone(),
                            id,
                            lang.clone().unwrap_or_default(),
                            compact,
                            actions,
                            ui,
                            cx,
                        ))
                    })
                    .into_any_element();
                layer.prepaint_as_root(b.origin, b.size.map(AvailableSpace::Definite), window, cx);
                elements.push(layer);
            }
            elements
        },
        |_, elements, window, cx| {
            for mut el in elements {
                el.paint(window, cx);
            }
        },
    )
    .absolute()
    .inset_0()
}

#[cfg(all(test, feature = "ui-tests"))]
#[::core::prelude::v1::test]
fn notes_copy_rejects_a_stale_clipboard_after_success() {
    use crate::chrome::overlays::{ToastHub, ToastKind};
    let scheduler = std::sync::Arc::new(test_scheduler::TestScheduler::new(
        test_scheduler::TestSchedulerConfig::with_seed(0),
    ));
    let app = TestAppContext::build(TestDispatcher::from_scheduler(scheduler), None);
    app.update(|cx| {
        let actions = cx.new(|_| Actions::default());
        cx.write_to_clipboard(ClipboardItem::new_string("previous".to_owned()));
        actions.update(cx, |s, cx| s.confirm_copy("previous", cx));
        assert!(actions.read(cx).copied.is_some());
        actions.update(cx, |s, cx| s.confirm_copy("next", cx));
        assert!(actions.read(cx).copied.is_none());
        let toasts = ToastHub::global().snapshot();
        assert_eq!(toasts.len(), 1);
        assert!(matches!(toasts[0].kind, ToastKind::Error));
        assert_eq!(toasts[0].message, "Failed to copy code block.");
    });
}

#[cfg(all(test, feature = "ui-tests"))]
#[::core::prelude::v1::test]
fn notes_preview_copies_the_hovered_fence_without_moving_selection() {
    struct Preview(Entity<BlockEditorState>);
    impl Render for Preview {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            super::render_preview(
                self.0.clone(),
                "".into(),
                UiTokens::dark_midnight(),
                14.,
                13.,
                MONO_FONT_FAMILY.into(),
                window,
                cx,
            )
        }
    }
    let scheduler = std::sync::Arc::new(test_scheduler::TestScheduler::new(
        test_scheduler::TestSchedulerConfig::with_seed(0),
    ));
    let mut app = TestAppContext::build(TestDispatcher::from_scheduler(scheduler), None);
    app.update(gpui_kit::init);
    app.update(netcatty_ui::init_markdown_editor);
    let (view, ui) = app.add_window_view(|window, cx| {
        Preview(cx.new(|cx| {
            BlockEditorState::new(window, cx).with_source(concat!(
                "```bash\nfirst\nsecond\n```\n\nMiddle\n\n```js\n  third\n\nfourth  \n```\n\n",
                "> ```sql\n> quoted\n> ```\n>\n> ```go\n> next\n> ```\n\n",
                "- item\n\n  ```go\n  listed\n  ```\n\n  ```sql\n  last\n  ```",
            ))
        }))
    });
    let editor = ui.update(|_, cx| view.read(cx).0.clone());
    let before = ui.update(|_, cx| editor.read(cx).selection().clone());
    for (y, text) in [
        (22., "first\nsecond"),
        (102., "  third\n\nfourth  "),
        (175., "quoted"),
        (219., "next"),
        (290., "listed"),
        (325., "last"),
    ] {
        ui.simulate_mouse_move(point(px(100.), px(y)), None, Modifiers::default());
        ui.update(|w, cx| w.draw(cx).clear(cx));
        let button = ui.debug_bounds("note-fence-copy").unwrap();
        ui.simulate_click(button.center(), Modifiers::default());
        ui.update(|_, cx| {
            assert_eq!(
                cx.read_from_clipboard().unwrap().text().as_deref(),
                Some(text)
            );
            assert_eq!(editor.read(cx).selection(), &before);
        });
    }
    ui.update(|_, cx| {
        editor.update(cx, |ed, cx| {
            ed.set_source(
                "```rust\nsame  60\nnext β\n```\n\n```python\nsame  60\nnext β\n```",
                cx,
            )
            .unwrap();
            let doc = ed.model().document();
            let first = doc.first_caret();
            let last = doc.last_caret();
            for (lang, selection) in [
                (
                    "sql",
                    BlockSelection::Text {
                        anchor: first,
                        head: BlockPosition::new(first.block, 8),
                    },
                ),
                (
                    "json",
                    BlockSelection::Text {
                        anchor: last,
                        head: BlockPosition::new(last.block, 9),
                    },
                ),
                (
                    "go",
                    BlockSelection::caret(BlockPosition::new(first.block, 3)),
                ),
                (
                    "css",
                    BlockSelection::Text {
                        anchor: last,
                        head: first,
                    },
                ),
            ] {
                ed.set_selection(selection.clone(), cx).unwrap();
                set_language(ed, last.block, lang, cx);
                assert_eq!(ed.selection(), &selection);
                assert_eq!(
                    ed.source(),
                    format!("```rust\nsame  60\nnext β\n```\n\n```{lang}\nsame  60\nnext β\n```")
                );
            }
        });
    });
    // Inspect a fence while the selection is at the opposite end. A menu
    // change must not reveal that selection, but explicit navigation must.
    let source = format!(
        "Intro\n\n```rust\ninspect\n```\n\n{}End",
        "row\n\n".repeat(100)
    );
    let (scroll, end) = ui.update(|window, cx| {
        window.refresh();
        editor.update(cx, |ed, cx| {
            ed.set_source(&source, cx).unwrap();
            ed.select_end(cx).unwrap();
            (ed.scroll_handle().unwrap(), ed.selection().clone())
        })
    });
    ui.update(|w, cx| w.draw(cx).clear(cx));
    ui.update(|w, cx| w.draw(cx).clear(cx));
    let inspected = point(px(0.), px(-24.));
    assert!(scroll.max_offset().y > px(24.));
    scroll.set_offset(inspected);
    ui.simulate_mouse_move(point(px(100.), px(30.)), None, Modifiers::default());
    ui.update(|w, cx| w.draw(cx).clear(cx));
    let copy = ui.debug_bounds("note-fence-copy").unwrap();
    ui.simulate_click(copy.center() - point(px(32.), px(0.)), Modifiers::default());
    ui.update(|w, cx| w.draw(cx).clear(cx));
    ui.simulate_keystrokes("down enter");
    ui.update(|w, cx| w.draw(cx).clear(cx));
    ui.update(|_, cx| {
        assert!(!editor.read(cx).source().contains("```rust"));
        assert_eq!(editor.read(cx).selection(), &end);
        assert_eq!(scroll.offset(), inspected);
        editor.update(cx, |ed, cx| ed.reveal_caret(cx));
    });
    ui.update(|w, cx| w.draw(cx).clear(cx));
    assert!(scroll.offset().y < inspected.y);
    app.quit();
}
