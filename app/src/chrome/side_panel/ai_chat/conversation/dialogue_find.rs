//! Local, transient find. Never edit the Markdown or the session record.
use super::*;

const LIMIT: usize = 2000;

struct Hit {
    id: String,
    excerpt: String,
}

fn matches_in(messages: &[LiveChatMessage], query: &str, exact: bool) -> Vec<Hit> {
    let mut hits = Vec::new();
    if query.trim().is_empty() {
        return hits;
    }
    let Ok(pattern) = regex::RegexBuilder::new(&regex::escape(query))
        .case_insensitive(!exact)
        .build() else { return hits };
    for row in messages {
        if !matches!(row.role, AiMessageRole::User | AiMessageRole::Assistant) {
            continue;
        }
        let text = netcatty_domain::chat_text_file::split_offers(&row.content, true).markdown;
        for found in pattern.find_iter(&text) {
            let left = &text[..found.start()];
            let start = left.char_indices().rev().nth(17).map_or(0, |(i, _)| i);
            let matched: String = found.as_str().chars().take(36).collect();
            let right: String = text[found.end()..].chars().take(36).collect();
            let excerpt = format!("{}【{matched}】{right}", &left[start..]);
            hits.push(Hit {
                id: row.id.clone(),
                excerpt: excerpt.replace(['\r', '\n'], " "),
            });
            if hits.len() > LIMIT {
                return hits;
            }
        }
    }
    hits
}

#[derive(Default)]
pub(in crate::chrome::side_panel::ai_chat) struct Find {
    query: String,
    exact: bool,
    hits: Vec<Hit>,
    current: usize,
    revision: (usize, bool),
}

impl Find {
    pub(super) fn active_id(&self) -> Option<&str> {
        self.hits.get(self.current).map(|hit| hit.id.as_str())
    }

    fn update(&mut self, messages: &[LiveChatMessage], query: &str, streaming: bool) -> bool {
        // A retry notice may follow the assistant that is still streaming.
        // Re-index at turn completion rather than on every text delta.
        let revision = (messages.len(), streaming);
        let changed = self.query != query;
        if !changed && self.revision == revision {
            return false;
        }
        self.query = query.to_owned();
        self.revision = revision;
        self.hits = matches_in(messages, query, self.exact);
        if changed || self.current >= self.hits.len() {
            self.current = 0;
        }
        changed
    }

    fn step(&mut self, previous: bool) {
        let count = self.hits.len().min(LIMIT);
        if count != 0 {
            self.current = (self.current + if previous { count - 1 } else { 1 }) % count;
        }
    }
}

impl Transcript {
    fn reveal_hit(&mut self) {
        if let Some(id) = self.find.as_ref().and_then(Find::active_id).map(str::to_owned) {
            self.bottom.pause();
            self.pinned = Some(id);
            self.left_bottom = false;
            self.release_at = None;
            self.pending_jump = true;
            self.menu_open = false;
        }
    }
}


pub(in crate::chrome::side_panel::ai_chat) fn open(
    rt: &Arc<Mutex<LiveAiPanelRuntime>>,
    composer: &str,
    w: &mut Window,
    cx: &mut App,
) {
    let key = format!("{composer}.dialogue-find");
    let labels = netcatty_ui::i18n::Messages::current(cx);
    let input = UiInputRegistry::ensure(&key, "", labels.text("ai.chat.findDialogue"), w, cx);
    let fresh = {
        let mut panel = rt.lock();
        panel.close_popovers();
        let fresh = panel.transcript.find.is_none();
        panel.transcript.find.get_or_insert_with(Find::default);
        fresh
    };
    input.update(cx, |field, cx| {
        if fresh {
            field.set_value(String::new(), w, cx);
        }
        field.focus(w, cx);
        field.select_all(w, cx);
    });
    w.refresh();
}

#[derive(Clone, Copy)]
enum Action { Next, Previous, Case, Close }

fn perform(rt: &Mutex<LiveAiPanelRuntime>, composer: &str, action: Action, w: &mut Window, cx: &mut App) {
    let mut panel = rt.lock();
    let LiveAiPanelRuntime { transcript, reply, .. } = &mut *panel;
    let Some(find) = &mut transcript.find else { return };
    match action {
        Action::Close => {
            transcript.find = None;
            drop(panel);
            UiInputRegistry::set_value(&format!("{composer}.dialogue-find"), "", w, cx);
            UiInputRegistry::focus(composer, w, cx);
            w.refresh();
            return;
        }
        Action::Case => {
            find.exact = !find.exact;
            find.hits = matches_in(&reply.messages, &find.query, find.exact);
            find.current = 0;
        }
        Action::Next => find.step(false),
        Action::Previous => find.step(true),
    }
    transcript.reveal_hit();
    w.refresh();
}

pub(in crate::chrome::side_panel::ai_chat) fn bar(
    rt: &Arc<Mutex<LiveAiPanelRuntime>>,
    composer: &str,
    streaming: bool,
    t: &UiTokens,
    w: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let labels = netcatty_ui::i18n::Messages::current(cx);
    let key = format!("{composer}.dialogue-find");
    let (count, exact, excerpt) = {
        let mut panel = rt.lock();
        let LiveAiPanelRuntime { transcript, reply, .. } = &mut *panel;
        let find = transcript.find.as_mut()?;
        let query = UiInputRegistry::value(w.window_handle().window_id(), &key, cx);
        let changed = find.update(&reply.messages, &query, streaming);
        let count = if find.hits.is_empty() {
            "0/0".to_owned()
        } else {
            let plus = if find.hits.len() > LIMIT { "+" } else { "" };
            format!("{}/{}{plus}", find.current + 1, find.hits.len().min(LIMIT))
        };
        let exact = find.exact;
        let excerpt = find.hits.get(find.current).map(|hit| hit.excerpt.clone());
        if changed {
            transcript.reveal_hit();
        }
        (count, exact, excerpt)
    };
    let t = *t;
    let input = UiInputRegistry::ensure(&key, "", labels.text("ai.chat.findDialogue"), w, cx);
    let field = input.clone();
    let enter_input = input.clone();
    let enter_panel = rt.clone();
    let enter_target = composer.to_owned();
    let keys = rt.clone();
    let target = composer.to_owned();
    // The desktop shell binds Escape before key-down listeners. Only dismiss
    // the focused find bar, leaving the parent overlay and composer intact.
    let dismiss = {
        let panel = rt.clone();
        let composer = composer.to_owned();
        let input = input.clone();
        move |w: &mut Window, cx: &mut App| {
            if input.read(cx).is_composing() { return; }
            w.prevent_default();
            cx.stop_propagation();
            perform(&panel, &composer, Action::Close, w, cx);
        }
    };
    let input_escape = dismiss.clone();
    let button = |id: &'static str, hint: &'static str, text: &'static str, action: Action| {
        let panel = rt.clone();
        let target = composer.to_owned();
        let run = move |w: &mut Window, cx: &mut App| perform(&panel, &target, action, w, cx);
        let click = run.clone();
        div().id(id).debug_selector(move || id.to_owned())
            .role(Role::Button).aria_label(labels.text(hint))
            .focusable().tab_index(0).cursor_pointer()
            .tooltip(move |w,cx| netcatty_ui::controls::text_tooltip(labels.text(hint)).build(w,cx))
            .flex().items_center().justify_center().size(px(23.)).rounded(px(4.))
            .when(exact && matches!(action, Action::Case), |d| d.bg(t.primary.alpha(0.18)))
            .hover(move |s| s.bg(t.muted)).focus_visible(move |s| s.bg(t.accent))
            .on_click(move |_, w, cx| click(w, cx))
            .on_key_down(move |e, w, cx| {
                if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                    cx.stop_propagation();
                    run(w, cx);
                }
            }).child(text)
    };
    Some(div().id("ai-dialogue-find").debug_selector(|| "ai-dialogue-find".into())
        .w_full().flex_shrink_0().flex().flex_col().px(px(8.)).py(px(4.))
        .border_b_1().border_color(t.border).text_size(px(12.)).text_color(t.foreground)
        .capture_action(move |_: &gpui_kit::base::input::Escape, w, cx| input_escape(w, cx))
        .capture_action(move |_: &crate::shell::DismissOverlayAction, w, cx| dismiss(w, cx))
        .capture_key_down(move |event,w,cx| {
            if field.read(cx).is_composing() { return; }
            let k = &event.keystroke;
            let action = match k.key.as_str() {
                "escape" => Action::Close,
                "f3" => if k.modifiers.shift { Action::Previous } else { Action::Next },
                _ => return,
            };
            w.prevent_default();
            cx.stop_propagation();
            perform(&keys, &target, action, w, cx);
        })
        .child(div().flex().items_center().gap(px(3.)).w_full()
            .child(div().flex_1().min_w_0()
                .capture_action(move |enter: &gpui_kit::component::input::Enter, w, cx| {
                    if enter_input.read(cx).is_composing() { return; }
                    w.prevent_default();
                    cx.stop_propagation();
                    let action = if enter.shift { Action::Previous } else { Action::Next };
                    perform(&enter_panel, &enter_target, action, w, cx);
                })
                .child(Input::new(&input).text_size(px(12.))))
            .child(div().text_color(t.muted_foreground).child(count))
            .child(button("ai-find-case", "ai.chat.findCase", "Aa", Action::Case))
            .child(button("ai-find-prev", "terminal.search.prevMatch", "↑", Action::Previous))
            .child(button("ai-find-next", "terminal.search.nextMatch", "↓", Action::Next))
            .child(button("ai-find-close", "common.close", "×", Action::Close)))
        .when_some(excerpt, |d, text| d.child(div().truncate().text_color(t.muted_foreground).child(text)))
        .into_any_element())
}


#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn dialogue_find_limits_results_to_visible_dialogue() {
        let mut user = LiveChatMessage::new(AiMessageRole::User, "u".into(), "测.[试".into());
        user.thinking = Some(".[".into());
        let messages = [
            user,
            LiveChatMessage::new(AiMessageRole::Tool, "t".into(), ".[".into()),
            LiveChatMessage::new(AiMessageRole::Assistant, "a".into(),
                "答.[\n~~~netcatty-file\n{\"name\":\"report.txt\",\"content\":\".[\"}\n~~~\n".into()),
        ];
        let hits = matches_in(&messages, ".[", false);
        assert_eq!(hits.iter().map(|hit|hit.id.as_str()).collect::<Vec<_>>(), ["u","a"]);
        assert!(!hits[1].excerpt.contains("report.txt"));
        assert!(matches_in(&messages, "", false).is_empty());
    }

    #[::core::prelude::v1::test]
    fn dialogue_find_reindexes_when_a_turn_finishes_after_a_retry_notice() {
        use netcatty_transport::AiStreamChunk;
        let mut panel = LiveAiPanelRuntime::default();
        panel.reply.messages.push(LiveChatMessage::new(
            AiMessageRole::Assistant, "answer".into(), String::new(),
        ));
        assert!(panel.sync_active_session_snapshot(AiAgentKind::Catty));
        let session_id = panel.active_session_id.clone().unwrap();
        let apply = |panel: &mut LiveAiPanelRuntime, chunk| {
            panel.apply_reply_chunk(&session_id, "answer", chunk, AiAgentKind::Catty);
        };
        apply(&mut panel, AiStreamChunk::MessageError("retrying".into()));
        assert!(panel.is_streaming());
        assert!(!panel.reply.messages.last().unwrap().streaming);
        let mut find = Find::default();
        find.update(&panel.reply.messages, "later", panel.is_streaming());
        apply(&mut panel, AiStreamChunk::TextDelta("later".into()));
        find.update(&panel.reply.messages, "later", panel.is_streaming());
        assert!(find.hits.is_empty(), "avoid rescanning every delta");
        apply(&mut panel, AiStreamChunk::Done);
        find.update(&panel.reply.messages, "later", panel.is_streaming());
        assert_eq!(find.active_id(), Some("answer"));
    }

    #[::core::prelude::v1::test]
    fn dialogue_find_navigates_occurrences_including_older_pages() {
        let mut messages = vec![LiveChatMessage::new(AiMessageRole::User, "first".into(), "你好 Rust 和 RUST 汉字".into())];
        for i in 0..60 {
            messages.push(LiveChatMessage::new(AiMessageRole::Assistant, i.to_string(), "other".into()));
        }
        assert_eq!(matches_in(&messages, "Rust", true).len(), 1);
        let mut search = Find::default();
        search.update(&messages, "rust", false);
        assert_eq!(search.hits.len(), 2);
        assert_eq!(search.hits[0].id, "first");
        search.step(true);
        assert_eq!(search.current, 1);
        search.step(false);
        assert_eq!(search.current, 0);
        search.update(&messages, "missing", false);
        search.step(true);
        assert!(search.hits.is_empty());
    }
}
