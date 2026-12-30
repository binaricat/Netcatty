//! Match MDXEditor's ImageResizer. Only mouse-up changes the document.
use super::*;
use gpui_kit::base::text::editor_host::{BlockNode, InlineNode, Paragraph};

#[derive(Clone)]
pub(super) struct Drag {
    editor: EntityId,
    revision: u64,
    anchor: BlockPosition,
    selection: BlockSelection,
    direction: (i8, i8),
    start: Point<Pixels>,
    original: Size<Pixels>,
    size: Size<Pixels>,
    limit: Size<Pixels>,
    image: gpui_kit::base::text::editor_host::ImageNode,
}

impl Drag {
    fn update(&mut self, position: Point<Pixels>) {
        let (x, y) = self.direction;
        let offset = position - self.start;
        let adjust = |base: Pixels, delta: Pixels, sign: i8, max: Pixels| {
            (base + px(f32::from(delta).ceil() * f32::from(sign)))
                .max(px(100.))
                .min(max.max(px(1.)))
        };
        if x != 0 {
            self.size.width = adjust(self.original.width, offset.x, x, self.limit.width);
        }
        if y != 0 {
            self.size.height = if x != 0 {
                self.size.width * (self.original.height / self.original.width)
            } else {
                adjust(self.original.height, offset.y, y, self.limit.height)
            };
        }
    }

    pub(super) fn project(&self, id: BlockId, node: &BlockNode) -> Option<BlockNode> {
        if self.anchor.block != id {
            return None;
        }
        let BlockNode::Paragraph(p) = node else {
            return None;
        };
        let mut offset = 0;
        let mut projected = Paragraph::default();
        for child in p.children() {
            if let Some(image) = child.as_image().filter(|_| offset == self.anchor.offset) {
                let mut image = image.clone();
                // As in the saved projection, width wins over height.
                image.width = Some(self.size.width.into());
                image.height = None;
                projected.push(InlineNode::image(image));
            } else {
                projected.push(child.clone());
            }
            offset += if child.as_image().is_some() || child.as_custom().is_some() {
                '\u{fffc}'.len_utf8()
            } else {
                child.text().len()
            };
        }
        Some(BlockNode::Paragraph(projected.with_leaf_key(id.as_u64())))
    }

    fn valid(&self, editor: &Entity<BlockEditorState>, cx: &App) -> bool {
        let state = editor.read(cx);
        self.editor == editor.entity_id()
            && !state.is_readonly()
            && self.revision == state.revision()
            && state.selection() == &self.selection
    }

    fn finish(self, editor: &Entity<BlockEditorState>, w: &mut Window, cx: &mut App) {
        if self.original == self.size || !self.valid(editor, cx) {
            return;
        }
        let dimensions =
            [self.size.width, self.size.height].map(|v| Some(f32::from(v).round().max(1.) as u32));
        let md = insert_dialog::markdown(
            true,
            self.image.alt.as_deref().unwrap_or_default(),
            &self.image.url,
            self.image.title.as_deref().unwrap_or_default(),
            dimensions,
        );
        editor.update(cx, |e, cx| {
            e.paste(
                ClipboardItem::new_string_with_metadata(
                    md,
                    insert_dialog::INLINE_MARKDOWN.to_owned(),
                ),
                false,
                cx,
            );
        });
        w.focus(&editor.focus_handle(cx), cx);
    }
}

pub(super) fn preview(editor: &Entity<BlockEditorState>, w: &Window, cx: &App) -> Option<Drag> {
    let drag = WindowState::<NotesUiTransientState>::get(w.window_handle().window_id(), cx)?
        .image_drag
        .as_ref()?
        .upgrade()?;
    drag.read(cx)
        .as_ref()
        .filter(|d| d.valid(editor, cx))
        .cloned()
}

type Active = Entity<Option<Drag>>;
fn watch(drag: Active, editor: Entity<BlockEditorState>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |_, _, w, _| {
            let moved = drag.clone();
            w.on_mouse_event(move |ev: &MouseMoveEvent, phase, w, cx| {
                if phase.capture() && moved.read(cx).is_some() {
                    moved.update(cx, |slot, _| {
                        if ev.pressed_button == Some(MouseButton::Left) {
                            slot.as_mut().unwrap().update(ev.position);
                        } else {
                            *slot = None;
                        }
                    });
                    cx.stop_propagation();
                    w.refresh();
                }
            });
            w.on_mouse_event(move |ev: &MouseUpEvent, phase, w, cx| {
                if phase.capture() && ev.button == MouseButton::Left && drag.read(cx).is_some() {
                    if let Some(mut d) = drag.update(cx, |slot, _| slot.take()) {
                        if ev.position != d.start {
                            d.update(ev.position);
                        }
                        d.finish(&editor, w, cx);
                    }
                    w.refresh();
                    cx.stop_propagation();
                }
            });
        },
    )
    .absolute()
    .size_full()
}

pub(super) fn attach(
    mut root: Stateful<Div>,
    owner: WindowId,
    key: &str,
    ui: UiTokens,
    w: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let Some(editor) = get_block_editor_entity(owner, key, cx) else {
        return root;
    };
    let drag = w.use_keyed_state(
        SharedString::from(format!("image-scale:{key}")),
        cx,
        |_, _| None::<Drag>,
    );
    let notes = WindowState::<NotesUiTransientState>::get_mut(owner, cx);
    notes.image_drag = Some(drag.downgrade());
    let Some(canvas) = notes.canvas_bounds.get(key).copied() else {
        return root;
    };
    root = root.child(watch(drag.clone(), editor.clone()));
    let state = editor.read(cx);
    let Some((selection, mut rect, image)) = state.selected_image() else {
        return root;
    };
    let BlockSelection::Text { anchor, head } = selection else {
        return root;
    };
    let anchor = if anchor.offset < head.offset {
        anchor
    } else {
        head
    };
    rect = typography::badges::painted(rect, image);
    let at = rect.center();
    let original = rect.size.map(|n| px(f32::from(n).round().max(1.)));
    let limit = size(canvas.size.width - px(20.), canvas.size.height - px(20.));
    let initial = Drag {
        editor: editor.entity_id(),
        revision: state.revision(),
        selection,
        anchor,
        direction: (0, 0),
        original,
        size: original,
        start: at,
        limit,
        image: image.clone(),
    };
    if let Some(active) = drag.read(cx).as_ref().filter(|d| d.valid(&editor, cx)) {
        rect.size.width = active.size.width;
        rect.size.height = active.size.width * (active.original.height / active.original.width);
    }
    let origin = rect.origin - canvas.origin;
    let blue = hsla(208. / 360., 1., 0.5, 1.);
    root = root.child(
        div()
            .absolute()
            .left(origin.x - px(2.))
            .top(origin.y - px(2.))
            .w(rect.size.width + px(4.))
            .h(rect.size.height + px(4.))
            .rounded(px(6.))
            .border_2()
            .border_color(hsla(211. / 360., 1., 0.79, 1.)),
    );
    let badge = matches!(image.width,Some(DefiniteLength::Absolute(AbsoluteLength::Pixels(width))) if width<=px(96.));
    let mx = if badge { px(6.4) } else { px(0.) };
    let my = if badge { px(5.6) } else { px(0.) };
    for (name, x, y, cursor) in [
        ("n", 0, -1, CursorStyle::ResizeUp),
        ("ne", 1, -1, CursorStyle::ResizeUpRightDownLeft),
        ("e", 1, 0, CursorStyle::ResizeRight),
        ("se", 1, 1, CursorStyle::ResizeUpLeftDownRight),
        ("s", 0, 1, CursorStyle::ResizeDown),
        ("sw", -1, 1, CursorStyle::ResizeUpRightDownLeft),
        ("w", -1, 0, CursorStyle::ResizeLeft),
        ("nw", -1, -1, CursorStyle::ResizeUpLeftDownRight),
    ] {
        let left = origin.x - mx
            + match x {
                -1 => px(-6.),
                0 => (rect.size.width + mx * 2.) * 0.48,
                _ => rect.size.width + mx * 2. - px(1.),
            };
        let top = origin.y - my
            + match y {
                -1 => px(-6.),
                0 => (rect.size.height + my * 2.) * 0.52 - px(7.),
                _ => rect.size.height + my * 2. - px(5.),
            };
        let drag = drag.clone();
        let mut next = initial.clone();
        next.direction = (x, y);
        root = root.child(
            div()
                .id(SharedString::from(format!("note-image-resize-{name}")))
                .debug_selector(move || format!("note-image-resize-{name}"))
                .absolute()
                .left(left)
                .top(top)
                .size(px(7.))
                .bg(blue)
                .border_1()
                .border_color(ui.border.alpha(0.7))
                .cursor(cursor)
                .on_mouse_down(MouseButton::Left, move |ev, w, cx| {
                    let mut d = next.clone();
                    d.start = ev.position;
                    drag.update(cx, |slot, _| *slot = Some(d));
                    cx.stop_propagation();
                    w.refresh();
                }),
        );
    }
    root
}
