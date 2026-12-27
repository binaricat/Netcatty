//! Monaco positions the finder against the document and keeps 15 pixels at its left edge.
use super::*;

const INITIAL: f32 = 419.0;
pub(super) const RIGHT: f32 = 28.0;
pub(super) const COUNT_WIDTH: f32 = 69.0;

// Monaco 0.55.1 resolves these labels when it creates the widget. The
// find/replace inputs have Enter bindings in addition to global shortcuts.
pub(super) fn label(id: &str, mac: bool) -> Option<&'static str> {
    Some(match (id, mac) {
        ("editor-find-toggle-rep", _) => "Toggle Replace",
        ("editor-find-case", true) => "Match Case (⌥⌘C)",
        ("editor-find-case", false) => "Match Case (Alt+C)",
        ("editor-find-whole-word", true) => "Match Whole Word (⌥⌘W)",
        ("editor-find-whole-word", false) => "Match Whole Word (Alt+W)",
        ("editor-find-regex", true) => "Use Regular Expression (⌥⌘R)",
        ("editor-find-regex", false) => "Use Regular Expression (Alt+R)",
        ("editor-find-prev", true) => "Previous Match (⇧Enter)",
        ("editor-find-prev", false) => "Previous Match (Shift+Enter)",
        ("editor-find-next", _) => "Next Match (Enter)",
        ("editor-find-selection", true) => "Find in Selection (⌥⌘L)",
        ("editor-find-selection", false) => "Find in Selection (Alt+L)",
        ("editor-find-close", _) => "Close (Escape)",
        ("editor-replace-preserve-case", true) => "Preserve Case (⌥⌘P)",
        ("editor-replace-preserve-case", false) => "Preserve Case (Alt+P)",
        ("editor-btn-replace-one", _) => "Replace (Enter)",
        ("editor-btn-replace-all", true) => "Replace All (⌘Enter)",
        ("editor-btn-replace-all", false) => "Replace All (Ctrl+Alt+Enter)",
        _ => return None,
    })
}

#[derive(Clone, Copy)]
pub(super) struct Layout {
    pub width: f32,
    pub right: f32,
    pub show_count: bool,
    pub show_controls: bool,
    max_width: f32,
}

impl Layout {
    pub(super) fn new(viewport: f32, custom: Option<f32>) -> Self {
        let max_width = (viewport - RIGHT - 15.0).max(0.0);
        let reduced = viewport <= INITIAL + RIGHT;
        let narrow = viewport <= INITIAL + RIGHT - COUNT_WIDTH;
        let collapsed = viewport <= INITIAL + RIGHT - COUNT_WIDTH - 50.0;
        let limit = if collapsed {
            170.0
        } else if narrow {
            257.0
        } else {
            max_width
        };
        Self {
            right: RIGHT,
            width: custom
                .unwrap_or(INITIAL)
                .min(limit)
                .min((viewport - RIGHT).max(0.0)),
            show_count: !reduced,
            show_controls: !collapsed,
            max_width,
        }
    }
}

pub(super) fn measure(key: String) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let Some(runtime) = cx.try_global::<CodeEditorRuntimeGlobal>() else {
                return;
            };
            if runtime
                .tabs
                .get(&key)
                .is_none_or(|binding| binding.viewport == Some(bounds.size.width))
            {
                return;
            }
            if let Some(binding) = cx
                .global_mut::<CodeEditorRuntimeGlobal>()
                .tabs
                .get_mut(&key)
            {
                binding.viewport = Some(bounds.size.width);
                window.on_next_frame(|window, _| window.refresh());
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

pub(super) fn current(key: &str, custom: Option<f32>, cx: &App) -> Layout {
    let viewport = cx
        .try_global::<CodeEditorRuntimeGlobal>()
        .and_then(|g| g.tabs.get(key)?.viewport)
        .map(|w| w.as_f32())
        .unwrap_or(INITIAL + RIGHT + 15.0);
    let map_width = cx.try_global::<CodeEditorRuntimeGlobal>().and_then(|runtime| runtime.tabs.get(key))
        .map_or(0., |binding| binding.minimap.logical_width());
    let mut layout = Layout::new(viewport - map_width, custom);
    layout.right += map_width;
    layout
}

pub(super) fn resize_handle<V: 'static>(
    key: String,
    layout: Layout,
    custom: Option<f32>,
    on_action: impl Fn(&mut V, EditorAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let owner = cx.weak_entity();
    div()
        .id("editor-find-resize")
        .debug_selector(|| "editor-find-resize".into())
        .absolute()
        .top_0()
        .bottom_0()
        .left_0()
        .w(px(4.0))
        .cursor_col_resize()
        .child(
            canvas(
                |bounds, w, _| w.insert_hitbox(bounds, HitboxBehavior::Normal),
                move |_, hitbox, window, _| {
                    let id = hitbox.id;
                    let document = key.clone();
                    let reset = on_action.clone();
                    let reset_owner = owner.clone();
                    window.on_mouse_event(move |e: &MouseDownEvent, phase, w, cx| {
                        if !phase.bubble() || e.button != MouseButton::Left || !id.is_hovered(w) {
                            return;
                        }
                        cx.stop_propagation();
                        if e.click_count == 2 && layout.width >= INITIAL {
                            let width = if custom.is_none() || layout.width == INITIAL {
                                layout.max_width
                            } else {
                                INITIAL
                            };
                            let _ = reset_owner.update(cx, |view, cx| {
                                reset(view, EditorAction::ResizeFind(width), w, cx)
                            });
                        } else if let Some(binding) = cx
                            .global_mut::<CodeEditorRuntimeGlobal>()
                            .tabs
                            .get_mut(&document)
                        {
                            binding.find_resize = Some((e.position.x, layout.width));
                            w.capture_pointer(id);
                        }
                    });
                    let document = key.clone();
                    let action = on_action.clone();
                    let move_owner = owner.clone();
                    window.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
                        if !phase.capture() || e.pressed_button != Some(MouseButton::Left) {
                            return;
                        }
                        let Some((start, initial)) = cx
                            .global::<CodeEditorRuntimeGlobal>()
                            .tabs
                            .get(&document)
                            .and_then(|b| b.find_resize)
                        else {
                            return;
                        };
                        let width = initial + (start - e.position.x).as_f32();
                        if (INITIAL..=layout.max_width).contains(&width) {
                            let _ = move_owner.update(cx, |view, cx| {
                                action(view, EditorAction::ResizeFind(width), w, cx)
                            });
                        }
                        cx.stop_propagation();
                    });
                    let document = key.clone();
                    window.on_mouse_event(move |e: &MouseUpEvent, phase, w, cx| {
                        if phase.capture() && e.button == MouseButton::Left {
                            if cx
                                .global_mut::<CodeEditorRuntimeGlobal>()
                                .tabs
                                .get_mut(&document)
                                .and_then(|b| b.find_resize.take())
                                .is_some()
                            {
                                w.release_pointer();
                                cx.stop_propagation();
                            }
                        }
                    });
                },
            )
            .size_full(),
        )
}
