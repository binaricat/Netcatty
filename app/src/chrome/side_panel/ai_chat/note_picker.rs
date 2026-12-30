use super::*;
use gpui_kit::component::input::Input;
use serde_json::json;

struct Entry {
    id: String,
    title: String,
    group: String,
    fields: Vec<String>,
    width: Pixels,
}
pub(super) struct NotePicker {
    entries: Arc<Vec<Entry>>,
    visible: Arc<Vec<usize>>,
    query: Option<String>,
    selected: usize,
    scroll: ListState,
    width: Pixels,
    list_height: Pixels,
}
impl Default for NotePicker {
    fn default() -> Self {
        Self {
            entries: Default::default(),
            visible: Default::default(),
            query: None,
            selected: 0,
            scroll: ListState::new(0, ListAlignment::Top, px(52.)),
            width: px(240.),
            list_height: px(0.),
        }
    }
}
impl NotePicker {
    fn filter(&mut self, query: String) {
        if self.query.as_ref() == Some(&query) {
            return;
        }
        let mut visible = Vec::new();
        let mut width = px(240.);
        let mut height = px(0.);
        for (i, item) in self.entries.iter().enumerate() {
            if query.is_empty() || item.fields.iter().any(|field| field.contains(&query)) {
                visible.push(i);
                width = width.max(item.width);
                height += px(if item.group.is_empty() { 36. } else { 52. });
            }
        }
        self.query = Some(query);
        self.scroll.reset(visible.len());
        self.selected = 0;
        if !visible.is_empty() {
            self.scroll.scroll_to_reveal_item(0);
        }
        self.visible = Arc::new(visible);
        self.width = width;
        self.list_height = height.min(px(272.));
    }
}

#[cfg(all(test, feature = "ui-tests"))]
pub(crate) fn navigation(input_owner: gpui_kit::WindowId, rt: &super::AiChatPanelState, cx: &mut App) -> (usize, usize, usize) {
    let (view, _) = super::ensure_ai_runtime(input_owner, rt, cx);
    let lock = view.lock();
    let picker = &lock.note_picker;
    (
        picker.visible.len(),
        picker.selected,
        picker.scroll.logical_scroll_top().item_ix,
    )
}

pub(super) fn open(
    key: &str,
    rt: &Arc<Mutex<LiveAiPanelRuntime>>,
    window: &mut Window,
    cx: &mut App,
) {
    let labels = netcatty_ui::i18n::Messages::current(cx);
    let mut view = rt.lock();
    let notes = match view
        .history_store
        .as_ref()
        .map(|store| store.mentionable_notes())
        .transpose()
    {
        Ok(notes) => notes.unwrap_or_default(),
        Err(e) => {
            view.panel_command_note = Some(e.to_string());
            view.close_popovers();
            cx.refresh_windows();
            return;
        }
    };
    let measure = |text: &str, size: f32| {
        window
            .text_system()
            .shape_line(
                text.to_owned().into(),
                px(size),
                &[window.text_style().to_run(text.len())],
                None,
            )
            .width
    };
    let entries = notes
        .into_iter()
        .map(|n| {
            let group = n.group.unwrap_or_default();
            let fields = std::iter::once(&n.title)
                .chain([&n.content, &group])
                .chain(n.tags.iter().flatten())
                .map(|s| s.to_lowercase())
                .collect();
            let width = measure(&n.title, 12.).max(measure(&group, 10.)) + px(45.);
            Entry {
                width,
                id: n.id,
                title: n.title,
                group,
                fields,
            }
        })
        .collect();
    view.note_picker = NotePicker {
        entries: Arc::new(entries),
        ..Default::default()
    };
    view.active_popover = Some(ActivePopover::Notes);
    drop(view);
    UiInputRegistry::ensure(
        key,
        "",
        labels.text("ai.chat.mentionNoteSearch"),
        window,
        cx,
    );
    UiInputRegistry::set_value(key, "", window, cx);
    UiInputRegistry::focus(key, window, cx);
    cx.refresh_windows();
}

fn select(
    rt: &Arc<Mutex<LiveAiPanelRuntime>>,
    id: &str,
    title: &str,
    key: &str,
    w: &mut Window,
    cx: &mut App,
) {
    let labels = netcatty_ui::i18n::Messages::current(cx);
    let mut panel = rt.lock();
    let title = if title.trim().is_empty() {
        "Untitled note".to_string()
    } else {
        title.trim().chars().take(120).collect()
    };
    if id.trim().is_empty() || id.encode_utf16().count() > 200 {
        crate::chrome::overlays::toast_warning(
            labels.format("ai.chat.mentionNoteInvalid", &[("title", &title)]),
            None,
        );
    } else {
        let mut files = panel
            .draft_files
            .iter()
            .filter(|f| f.note_id.as_deref() != Some(id))
            .cloned()
            .collect::<Vec<_>>();
        let file=ChatFile::from_record(&json!({"mediaType":"text/markdown","filename":title,"base64Data":"","vaultNoteId":id,"vaultNoteTitle":title})).unwrap();
        files.push(file);
        if attachments::note_references(&files).is_some_and(|s| s.encode_utf16().count() > 1000) {
            crate::chrome::overlays::toast_warning(labels.text("ai.chat.mentionNoteTooMany"), None);
        } else {
            panel.draft_files = files;
        }
    }
    panel.close_popovers();
    drop(panel);
    UiInputRegistry::focus(key, w, cx);
    cx.refresh_windows();
}

pub(super) fn allow_send(
    files: &[ChatFile],
    agent: AiAgentKind,
    labels: netcatty_ui::i18n::Messages,
) -> bool {
    let Some(refs) = attachments::note_references(files) else {
        return true;
    };
    let error = if agent != AiAgentKind::Catty {
        Some("ai.chat.mentionNoteUnavailable")
    } else if refs.encode_utf16().count() > 1000 {
        Some("ai.chat.mentionNoteTooMany")
    } else {
        None
    };
    if let Some(key) = error {
        crate::chrome::overlays::toast_warning(labels.text(key), None);
        false
    } else {
        true
    }
}

pub(super) fn render(
    key: &str,
    rt: Arc<Mutex<LiveAiPanelRuntime>>,
    t: &UiTokens,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
        let input_owner = w.window_handle().window_id();
    let labels = netcatty_ui::i18n::Messages::current(cx);
    let search = format!("{key}.note-search");
    let input =
        UiInputRegistry::ensure(&search, "", labels.text("ai.chat.mentionNoteSearch"), w, cx);
    let query = UiInputRegistry::value(input_owner, &search, cx).trim().to_lowercase();
    let (entries, rows, index, scroll, width, height, bounds) = {
        let mut panel = rt.lock();
        let bounds = panel.slash.bounds;
        let picker = &mut panel.note_picker;
        picker.filter(query);
        (
            picker.entries.clone(),
            picker.visible.clone(),
            picker.selected,
            picker.scroll.clone(),
            picker.width,
            picker.list_height,
            bounds,
        )
    };
    let count = rows.len();
    let active = rows
        .get(index)
        .map(|i| (entries[*i].id.clone(), entries[*i].title.clone()));
    let keys = rt.clone();
    let composer = key.to_owned();
    let scroll_key = scroll.clone();
    let item_view = rt.clone();
    let item_key = key.to_owned();
    let t = *t;
    let list_rows = gpui_kit::list(scroll, move |i, _, _| {
        let note = &entries[rows[i]];
        let view = item_view.clone();
        let hover_view = item_view.clone();
        let key = item_key.clone();
        let id = note.id.clone();
        let title = note.title.clone();
        let label = if title.is_empty() {
            labels.text("ai.chat.untitledNote").to_owned()
        } else {
            title.clone()
        };
        div()
            .id(SharedString::from(format!("ai-note-choice-{id}")))
            .debug_selector(move || format!("ai-note-choice-{i}"))
            .role(Role::ListBoxOption)
            .aria_selected(i == index)
            .when(i == index, |item| item.aria_active_descendant())
            .aria_label(label.clone())
            .h(px(if note.group.is_empty() { 36. } else { 52. }))
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .justify_center()
            .px(px(8.))
            .py(px(4.))
            .rounded(px(6.))
            .cursor_pointer()
            .when(i == index, |r| r.bg(t.list_item_active_bg()))
            .when(i != index, |r| r.hover(move |s| s.bg(t.list_item_hover_bg())))
            .on_hover(move |inside, _, cx| {
                if *inside && hover_view.lock().note_picker.selected != i {
                    hover_view.lock().note_picker.selected = i;
                    cx.refresh_windows();
                }
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(t.foreground.alpha(0.9))
                    .child(
                        Icon::new(IconName::BookOpen)
                            .size(px(11.))
                            .text_color(t.muted_foreground.alpha(0.5)),
                    )
                    .child(div().min_w_0().truncate().child(label)),
            )
            .when(!note.group.is_empty(), |r| {
                r.child(
                    div()
                        .pl(px(20.))
                        .truncate()
                        .text_size(px(10.))
                        .line_height(px(15.))
                        .text_color(t.muted_foreground.alpha(0.6))
                        .child(note.group.clone()),
                )
            })
            .on_click(move |_, w, cx| select(&view, &id, &title, &key, w, cx))
            .into_any_element()
    })
    .h(height)
    .w_full();
    let mut list = div().id("ai-note-list").role(Role::ListBox).aria_label(labels.text("ai.chat.menuMentionNote")).w_full();
    if count > 0 {
        list = list.p(px(4.)).child(list_rows);
    }
    if count == 0 {
        list = list.child(
            div()
                .px(px(12.))
                .py(px(8.))
                .text_size(px(11.))
                .text_color(t.muted_foreground)
                .child(labels.text("ai.chat.mentionNoteEmpty")),
        );
    }
    let room = (w.viewport_size().width - bounds.left() - px(12.))
        .min(bounds.size.width)
        .max(px(1.));
    let search_input = input.clone();
    let handle = Rc::new(move |action: &str, w: &mut Window, cx: &mut App| {
        if search_input.read(cx).is_composing() {
            return false;
        }
        match action {
            "escape" => {
                keys.lock().close_popovers();
                UiInputRegistry::focus(&composer, w, cx);
            }
            "enter" => {
                if let Some((id, title)) = &active {
                    select(&keys, id, title, &composer, w, cx);
                }
            }
            "up" | "down" if count > 0 => {
                let mut panel = keys.lock();
                let next = if action == "down" {
                    (index + 1) % count
                } else {
                    (index + count - 1) % count
                };
                panel.note_picker.selected = next;
                if next == count - 1 {
                    scroll_key.scroll_to_end();
                } else {
                    scroll_key.scroll_to_reveal_item(next);
                }
            }
            _ => return false,
        }
        w.prevent_default();
        cx.stop_propagation();
        cx.refresh_windows();
        true
    });
    let menu = div()
        .id("ai-note-menu")
        .debug_selector(|| "ai-note-menu".into())
        .w(width.min(room))
        .shadow_lg()
        .flex()
        .flex_col()
        .rounded(px(8.))
        .overflow_hidden()
        .border_1()
        .border_color(t.border.alpha(0.5))
        .bg(t.popover)
        .capture_key_down({
            let key = handle.clone();
            move |e, w, cx| {
                key(&e.keystroke.key, w, cx);
            }
        })
        .capture_action({
            let key = handle.clone();
            move |_: &gpui_kit::component::input::MoveUp, w, cx| {
                if !key("up", w, cx) {
                    cx.propagate();
                }
            }
        })
        .capture_action({
            let key = handle.clone();
            move |_: &gpui_kit::component::input::MoveDown, w, cx| {
                if !key("down", w, cx) {
                    cx.propagate();
                }
            }
        })
        .capture_action({
            let key = handle.clone();
            move |_: &gpui_kit::component::input::Enter, w, cx| {
                if !key("enter", w, cx) {
                    cx.propagate();
                }
            }
        })
        .capture_action(move |_: &gpui_kit::component::input::Escape, w, cx| {
            if !handle("escape", w, cx) {
                cx.propagate();
            }
        })
        .child(
            div()
                .p(px(6.))
                .border_b_1()
                .border_color(t.border.alpha(0.4))
                .child(
                    div()
                        .id("ai-note-search-field")
                        .role(Role::ComboBox)
                        .aria_expanded(true)
                        .aria_label(labels.text("ai.chat.menuMentionNote"))
                        .h(px(24.))
                        .rounded(px(6.))
                        .bg(t.muted.alpha(0.4))
                        .child(Input::new(&input).appearance(false)),
                ),
        )
        .occlude()
        .child(list);
    deferred(
        anchored()
            .anchor(Anchor::BottomLeft)
            .position(point(bounds.left(), bounds.top() - px(8.)))
            .snap_to_window_with_margin(px(8.))
            .child(menu),
    )
    .with_priority(netcatty_ui::overlay::Z_POPOVER)
    .into_any_element()
}
