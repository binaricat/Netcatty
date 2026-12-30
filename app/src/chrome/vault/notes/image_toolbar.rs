//! Toolbar for image atoms in Live Preview. Anchor against the last painted
//! leaf, never a URL match (the same badge can appear repeatedly).
use super::*;

#[derive(Clone)]
struct Target {
    point: Point<Pixels>,
    selection: BlockSelection,
    revision: u64,
    bounds: Bounds<Pixels>,
}

type Hover = Entity<Option<Target>>;

fn set(hover: &Hover, next: Option<Target>, window: &mut Window, cx: &mut App) {
    match (hover.read(cx), &next) {
        (None, None) => return,
        (Some(a), Some(b))
            if a.selection == b.selection && a.revision == b.revision && a.bounds == b.bounds =>
        {
            return;
        }
        _ => {}
    }
    hover.update(cx, |value, _| *value = next);
    window.refresh();
}

pub(super) fn attach(
    root: Stateful<Div>,
    owner: WindowId,
    body_key: &str,
    send: NotesActionCallback,
    ui: UiTokens,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let root = image_resize::attach(root, owner, body_key, ui, window, cx);
    let key = SharedString::from(body_key.to_owned());
    let hover = window.use_keyed_state(
        SharedString::from(format!("note-image:{body_key}")),
        cx,
        |_, _| None::<Target>,
    );
    let movement = hover.clone();
    let leave = hover.clone();
    let hover_action = hover.clone();
    let key_move = key.clone();
    let root = root
        .on_mouse_move(move |ev, w, cx| {
            if movement
                .read(cx)
                .as_ref()
                .is_some_and(|t| t.bounds.contains(&ev.position))
            {
                return;
            }
            let next = (|| {
                if ev.pressed_button.is_some() {
                    return None;
                }
                let editor = get_block_editor_entity(owner, &key_move, cx)?;
                let state = editor.read(cx);
                let (selection, rect, image) = state.image_at(ev.position)?;
                let corner = typography::badges::painted(rect, image).top_right();
                let canvas = WindowState::<NotesUiTransientState>::get(owner, cx)?
                    .canvas_bounds
                    .get(key_move.as_ref())?;
                let origin = point((corner.x - px(51.)).max(canvas.left()), corner.y);
                Some(Target {
                    point: ev.position,
                    selection,
                    revision: state.revision(),
                    bounds: Bounds::new(origin, size(px(51.), px(28.))),
                })
            })();
            set(&movement, next, w, cx);
        })
        .on_hover(move |over, w, cx| {
            // A toolbar hitbox occludes its parent canvas. Keep the target
            // while moving from the picture onto either action.
            if !over
                && !leave
                    .read(cx)
                    .as_ref()
                    .is_some_and(|t| t.bounds.contains(&w.mouse_position()))
            {
                set(&leave, None, w, cx);
            }
        })
        .on_scroll(move |_, w, cx| set(&hover, None, w, cx));

    let Some(target) = hover_action.read(cx).clone() else {
        return root;
    };
    let Some(editor) = get_block_editor_entity(owner, body_key, cx) else {
        return root;
    };
    if editor.read(cx).revision() != target.revision {
        return root;
    }
    let Some(canvas) = WindowState::<NotesUiTransientState>::get(owner, cx)
        .and_then(|st| st.canvas_bounds.get(body_key))
        .copied()
    else {
        return root;
    };
    let at = target.bounds.origin - canvas.origin;
    let labels = netcatty_ui::i18n::Messages::current(cx);
    let mut toolbar = div()
        .id("note-image-actions")
        .absolute()
        .left(at.x)
        .top(at.y)
        .w(px(51.))
        .h(px(28.))
        .flex()
        .items_center()
        .gap(px(1.))
        .p(px(2.))
        .rounded(px(6.))
        .border_1()
        .border_color(ui.border.alpha(0.8))
        .shadow_sm()
        .bg(ui.background.alpha(0.96))
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        });
    for (delete, id, icon, label) in [
        (
            true,
            "note-image-delete",
            IconName::Trash,
            labels.text("notes.image.delete"),
        ),
        (
            false,
            "note-image-edit",
            IconName::Settings,
            labels.text("notes.image.edit"),
        ),
    ] {
        let key = key.clone();
        let send = send.clone();
        let target = target.clone();
        let hover = hover_action.clone();
        toolbar = toolbar.child(
            div()
                .id(id)
                .debug_selector(move || id.to_owned())
                .role(Role::Button)
                .aria_label(label)
                .tooltip(netcatty_ui::controls::nc_tooltip_builder(label, ui))
                .size(px(22.))
                .flex_none()
                .rounded(px(4.))
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .text_color(ui.foreground)
                .hover(move |s| s.bg(ui.secondary.alpha(0.75)))
                .child(Icon::new(icon).size(px(14.)))
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    set(&hover, None, w, cx);
                    let Some(editor) = get_block_editor_entity(owner, &key, cx) else {
                        return;
                    };
                    let state = editor.read(cx);
                    if state.revision() != target.revision || state.is_readonly() {
                        return;
                    }
                    let Some((selection, _, image)) = state.image_at(target.point) else {
                        return;
                    };
                    if selection != target.selection {
                        return;
                    }
                    if delete {
                        editor.update(cx, |ed, cx| {
                            if ed.set_selection(selection, cx).is_ok() {
                                let _ = ed.run(
                                    netcatty_ui::markdown_editor::EditorCommand::DeleteSelection,
                                    cx,
                                );
                            }
                        });
                        w.focus(&editor.focus_handle(cx), cx);
                    } else if let Some(dialog) = insert_dialog::InsertDialog::edit_image(
                        &key,
                        &editor,
                        selection,
                        &image.clone(),
                        w,
                        cx,
                    ) {
                        send(NotesAction::OpenInsertDialog(dialog), w, cx);
                    }
                }),
        );
    }
    root.child(toolbar)
}
