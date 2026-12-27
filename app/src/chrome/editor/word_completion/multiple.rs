//! GPUI insert_completion accepts an explicit single range, dropping other
//! cursors. Reuse its validated responses but own selection and acceptance
//! when there are multiple ranges, including pointer-triggered acceptance.
use super::*;

#[derive(Default)]
pub(super) struct Popup {
    items: Rc<Vec<String>>,
    index: usize,
    revision: u64,
    ranges: Vec<std::ops::Range<usize>>,
    scroll: UniformListScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl Popup {
    fn close(&mut self, cx: &mut Context<Self>) {
        if !self.items.is_empty() {
            self.items = Rc::default();
            self.ranges.clear();
            cx.notify();
        }
    }
    fn sync(
        &mut self,
        document: &str,
        editor: &Entity<EditorState>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = editor.read(cx);
        let menu = state.completion_menu_state();
        if !state.is_editable() || !state.focus_handle(cx).is_focused(w) {
            self.close(cx);
            return;
        }
        if !menu.open && self.items.is_empty() {
            return;
        }
        let Some(tab) = cx.global::<CodeEditorRuntimeGlobal>().tabs.get(document) else {
            return;
        };
        let ranges = tab.selections.borrow().current(state.selected_range());
        if ranges.len() < 2 || tab.entity != *editor {
            self.close(cx);
            return;
        }
        if !menu.open {
            if ranges != self.ranges {
                self.close(cx)
            }
            return;
        }
        self.ranges = ranges;
        self.revision = menu.revision();
        self.items = Rc::new(menu.items.iter().map(|item| item.label.clone()).collect());
        self.index = 0;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        editor.update(cx, |state, cx| state.dismiss_completion_overlay(cx));
        cx.notify();
    }

    fn accept(&mut self, document: &str, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(label) = self.items.get(index).cloned() else {
            return;
        };
        if let Some(tab) = cx.global::<CodeEditorRuntimeGlobal>().tabs.get(document) {
            let state = tab.entity.read(cx);
            let ranges = tab.selections.borrow().current(state.selected_range());
            if ranges == self.ranges && self.revision == state.completion_menu_state().revision() {
                line_operations::complete(document, label, w, cx);
            }
        }
        self.close(cx);
    }
    pub(super) fn key(
        &mut self,
        document: &str,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let n = self.items.len();
        if n == 0 {
            return false;
        }
        match key {
            "escape" => self.close(cx),
            "enter" | "tab" => self.accept(document, self.index, w, cx),
            "up" | "down" => {
                self.index = if key == "up" {
                    (self.index + n - 1) % n
                } else {
                    (self.index + 1) % n
                };
                self.scroll
                    .scroll_to_item(self.index, ScrollStrategy::Nearest);
                cx.notify();
            }
            _ => return false,
        }
        true
    }

    pub(super) fn new(
        document: &str,
        editor: &Entity<EditorState>,
        w: &mut Window,
        cx: &mut Context<Self>,
        keys: Subscription,
    ) -> Self {
        let document = document.to_owned();
        let changes = cx.subscribe(editor, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.close(cx)
            }
        });
        let watch = cx.observe_in(editor, w, move |this, editor, w, cx| {
            this.sync(&document, &editor, w, cx)
        });
        Self {
            _subscriptions: vec![keys, watch, changes],
            scroll: UniformListScrollHandle::new(),
            ..Default::default()
        }
    }
}

pub(super) fn render(
    menu: Entity<Popup>,
    document: &str,
    editor: &Entity<EditorState>,
    tokens: UiTokens,
    w: &mut Window,
    cx: &App,
) -> Option<AnyElement> {
    let data = menu.read(cx);
    if data.items.is_empty() {
        return None;
    }
    let caret = editor.read(cx).prepaint_caret_geometry()?.cursor_bounds();
    let items = data.items.clone();
    let selected = data.index;
    let revision = data.revision;
    let click = menu.clone();
    let scroll = data.scroll.clone();
    let height = px(26. * items.len().min(8) as f32);
    let (anchor, at) = if caret.bottom() + height + px(16.) > w.bounds().size.height {
        (Anchor::BottomLeft, caret.origin)
    } else {
        (Anchor::TopLeft, point(caret.left(), caret.bottom()))
    };
    let document = document.to_owned();
    let list = uniform_list("multi-completions", items.len(), move |range, _, _| {
        range
            .map(|i| {
                let click = click.clone();
                let document = document.clone();
                div()
                    .id(("multi-completion", i))
                    .debug_selector(move || format!("multi-completion-{i}").into())
                    .h(px(26.))
                    .w_full()
                    .px_2()
                    .rounded_sm()
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .when(i == selected, |row| row.bg(tokens.secondary))
                    .hover(|row| row.bg(tokens.secondary))
                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                        w.prevent_default();
                        cx.stop_propagation();
                        click.update(cx, |this, cx| {
                            if this.revision == revision {
                                this.accept(&document, i, w, cx)
                            }
                        });
                    })
                    .child(items[i].clone())
            })
            .collect::<Vec<_>>()
    })
    .track_scroll(&scroll)
    .h(height)
    .w_full();
    Some(
        deferred(
            anchored()
                .anchor(anchor)
                .position(at)
                .snap_to_window_with_margin(px(8.))
                .child(
                    div()
                        .id("file-multi-completion-popup")
                        .occlude()
                        .p_1()
                        .w(px(260.))
                        .rounded_md()
                        .bg(tokens.background)
                        .border_1()
                        .border_color(tokens.border)
                        .text_color(tokens.foreground)
                        .shadow_md()
                        .text_sm()
                        .on_mouse_down_out(move |_, _, cx| {
                            menu.update(cx, |this, cx| this.close(cx))
                        })
                        .child(list),
                ),
        )
        .with_priority(Z_DIALOG_POPOVER)
        .into_any_element(),
    )
}
