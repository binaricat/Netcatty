//! Monaco skip occurrence, comment and whitespace chords. A prefix belongs to
//! the focused code surface, never the shell, the find field or another tab.
use super::*;
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

pub(in crate::chrome::editor) type Prefix = Rc<Cell<Option<Instant>>>;

pub(in crate::chrome::editor) fn bind_skip(
    document: &str,
    editor: &Entity<EditorState>,
    prefix: Prefix,
    window: &mut Window,
    cx: &mut App,
) {
    let owner = window.window_handle();
    let focus = editor.focus_handle(cx);
    window.use_keyed_state(
        ("file-skip-chord", editor.entity_id()),
        cx,
        |w, cx: &mut Context<[Subscription; 3]>| {
            let document = document.to_owned();
            prefix.set(None);
            let blur = prefix.clone();
            let out = w.on_focus_out(&focus, cx, move |_, _, _| blur.set(None));
            let activation = prefix.clone();
            let active = cx.observe_window_activation(w, move |_, _, _| activation.set(None));
            let keys = cx.intercept_keystrokes(move |event, w, cx| {
                if owner != w.window_handle() || !focus.is_focused(w) {
                    return;
                }
                let key = &event.keystroke;
                let primary = key.modifiers == Modifiers::secondary_key(cx);
                let now = cx.background_executor().now();
                let pending = prefix.take().filter(|deadline| now < *deadline);
                // Native delete-to-edge actions can split CRLF. Resolve here before
                // the input keymap, but let pending chords consume their second key.
                let edge = line_operations::delete_edge_shortcut(key);
                if pending.is_none()
                    && edge.is_none()
                    && !(primary && key.key.eq_ignore_ascii_case("k"))
                {
                    return;
                }
                // Keep the dialog's configurable close-tab shortcut ahead of Monaco.
                if cx
                    .try_global::<netcatty_terminal::input::font_zoom::Bindings>()
                    .is_some_and(|b| {
                        b.matching_application_actions(key)
                            .any(|a| a == "close-tab")
                    })
                {
                    return;
                }
                match pending {
                    Some(deadline) if primary && key.key.eq_ignore_ascii_case("d") => {
                        // The pane's key handler has the live search options and consumes it.
                        prefix.set(Some(deadline));
                        return;
                    }
                    Some(_)
                        if primary
                            && (key.key.eq_ignore_ascii_case("c")
                                || key.key.eq_ignore_ascii_case("u")) =>
                    {
                        let mode = if key.key.eq_ignore_ascii_case("c") {
                            line_comments::CommentMode::Add
                        } else {
                            line_comments::CommentMode::Remove
                        };
                        if let Some(language) = cx
                            .try_global::<CodeEditorRuntimeGlobal>()
                            .and_then(|g| g.tabs.get(&document))
                            .filter(|binding| Rc::ptr_eq(&binding.skip_prefix, &prefix))
                            .map(|binding| binding.comment_language.clone())
                        {
                            line_comments::apply(&document, &language, false, mode, w, cx);
                        }
                    }
                    Some(_) if primary && key.key.eq_ignore_ascii_case("x") => {
                        line_operations::trim(&document, w, cx);
                    }
                    None => {
                        if let Some(edge) = edge {
                            if !line_operations::delete_edge(&document, edge, w, cx) {
                                return;
                            }
                        } else {
                            prefix.set(Some(now + Duration::from_secs(5)));
                        }
                    }
                    Some(_) => {} // Monaco consumes unrecognized second keys, including Escape.
                }
                w.prevent_default();
                cx.stop_propagation();
            });
            [keys, out, active]
        },
    );
}
