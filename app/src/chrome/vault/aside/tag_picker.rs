use super::*;
use gpui_kit::component::input::InputEvent;

struct TagSearch {
    input: Entity<InputState>,
    open: bool,
    has_tags: bool,
    _changes: Subscription,
}

#[derive(IntoElement)]
pub(super) struct TagPicker {
    pub id: &'static str,
    pub placeholder: &'static str,
    pub create_text: &'static str,
    pub tags: Vec<String>,
    pub known_tags: Vec<String>,
    pub ui: UiTokens,
}

impl RenderOnce for TagPicker {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let input_owner = w.window_handle().window_id();
        let has_tags = !self.tags.is_empty();
        let placeholder = if has_tags { "" } else { self.placeholder };
        let state = w.use_keyed_state((ElementId::from(self.id), "tag-search"), cx, |w, cx| {
            let input = cx.new(|cx| InputState::new(w, cx).placeholder(placeholder));
            let changes = cx.subscribe(&input, |s: &mut TagSearch, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    s.open = true;
                    cx.notify();
                }
            });
            TagSearch {
                input,
                open: false,
                has_tags,
                _changes: changes,
            }
        });
        if has_tags != state.read(cx).has_tags {
            state.update(cx, |s, cx| {
                s.has_tags = has_tags;
                s.input
                    .update(cx, |i, cx| i.set_placeholder(placeholder, w, cx));
            });
        }
        let input = state.read(cx).input.clone();
        let text = input.read(cx).value().to_string();
        let mut tags = self.known_tags;
        for tag in &self.tags {
            if !tags.contains(tag) {
                tags.push(tag.clone());
            }
        }
        let options: Vec<_> = tags
            .into_iter()
            .map(|tag| NcComboboxOption::new(tag.clone(), tag))
            .collect();
        let candidate =
            netcatty_ui::controls::should_show_combobox_create_option(&options, &text, true, true)
                .then(|| SharedString::from(text.trim().to_owned()));
        let matching = netcatty_ui::controls::filter_combobox_options(&options, &text, true)
            .into_iter()
            .cloned()
            .collect();
        let toggle_input = input.clone();
        let create_input = input.clone();
        let toggle_open = state.clone();
        NcMultiCombobox::new(
            self.id,
            self.tags.into_iter().map(Into::into).collect(),
            &self.ui,
        )
        .open(state.read(cx).open)
        .options(matching)
        .create_text(self.create_text)
        .create_candidate(candidate)
        .input_state(&input)
        .on_click_trigger(move |_, w, cx| {
            toggle_open.update(cx, |s, cx| {
                s.open = !s.open;
                s.input.read(cx).focus_handle(cx).focus(w, cx);
                cx.notify();
            })
        })
        .on_toggle_option(move |tag, w, cx| {
            toggle_input.update(cx, |i, cx| i.set_value("", w, cx));
            HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |s| {
                if s.tags.iter().any(|t| t == tag.as_str()) {
                    s.tags.retain(|t| t != tag.as_str());
                } else {
                    s.tags.push(tag.to_string());
                }
            });
        })
        .on_create_tag(move |tag, w, cx| {
            create_input.update(cx, |i, cx| i.set_value("", w, cx));
            HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |s| {
                if !s.tags.iter().any(|t| t == tag.as_str()) {
                    s.tags.push(tag.to_string());
                }
            });
        })
        .on_remove_tag(move |tag, _, cx| {
            HostAsideInteractiveState::update(input_owner, cx, |s| s.tags.retain(|t| t != tag.as_str()))
        })
        .on_close(move |_, cx| {
            state.update(cx, |s, cx| {
                s.open = false;
                cx.notify();
            })
        })
    }
}
