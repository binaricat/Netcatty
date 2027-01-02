use super::*;
use gpui_kit::component::input::{Input, InputEvent};

pub(super) fn begin(
    rt: &Arc<Mutex<LiveAiPanelRuntime>>,
    composer: &str,
    id: &str,
    w: &mut Window,
    cx: &mut App,
) {
    let key = format!("{composer}.rename");
    let mut panel = rt.lock();
    let Some(title) = panel
        .sessions
        .iter()
        .find(|v| v.id == id)
        .map(|v| v.title.clone())
    else {
        return;
    };
    panel.renaming = Some(id.to_owned());
    drop(panel);
    UiInputRegistry::ensure(
        &key,
        "",
        netcatty_ui::i18n::Messages::current(cx).text("ai.chat.renameChat"),
        w,
        cx,
    );
    UiInputRegistry::set_value(&key, &title, w, cx);
    UiInputRegistry::focus(&key, w, cx);
    cx.refresh_windows();
}

struct Listener {
    _subscription: Subscription,
}

fn commit(rt: &Arc<Mutex<LiveAiPanelRuntime>>, text: &str, cx: &mut App) {
    let mut panel = rt.lock();
    let Some(id) = panel.renaming.take() else {
        return;
    };
    if !text.trim().is_empty() {
        let title = text.trim();
        if let Some(store) = panel.history_store.as_ref() {
            if let Err(error) = store.rename(&id, title) {
                panel.panel_command_note = Some(error.to_string());
            }
            panel.hydrate();
        } else if let Some(row) = Arc::make_mut(&mut panel.sessions).iter_mut().find(|s| s.id == id) {
            row.title = title.to_owned();
        }
    }
    drop(panel);
    cx.refresh_windows();
}

pub(super) fn editor(
    rt: Arc<Mutex<LiveAiPanelRuntime>>,
    composer: &str,
    search: FocusHandle,
    tokens: &UiTokens,
    w: &mut Window,
    cx: &mut App,
) -> Option<(SharedString, AnyElement)> {
    let id = rt.lock().renaming.clone()?;
    let key = format!("{composer}.rename");
    let input = UiInputRegistry::ensure(
        &key,
        "",
        netcatty_ui::i18n::Messages::current(cx).text("ai.chat.renameChat"),
        w,
        cx,
    );
    let view = rt.clone();
    let _listener = w.use_keyed_state(SharedString::from(format!("{key}.events")), cx, |w, cx| {
        let sub = cx.subscribe_in(&input, w, move |_: &mut Listener, field, event, _, cx| {
            if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                let text = field.read(cx).value().to_string();
                commit(&view, &text, cx);
            }
        });
        Listener { _subscription: sub }
    });
    let outside = rt.clone();
    let outside_id = id.clone();
    let outside_input = input.clone();
    let field = input.clone();
    let cancel = move |w: &mut Window, cx: &mut App| {
        if field.read(cx).is_composing() {
            return;
        }
        w.prevent_default();
        cx.stop_propagation();
        // Clear the edit before moving focus: blur otherwise saves the discarded title.
        rt.lock().renaming = None;
        w.focus(&search, cx);
        cx.refresh_windows();
    };
    let dismiss = cancel.clone();
    let escape = cancel.clone();
    Some((
        id.into(),
        div()
            .id("ai-history-edit")
            .debug_selector(|| "ai-history-edit".into())
            .w_full()
            .h(px(24.))
            .min_w_0()
            .flex()
            .items_center()
            .rounded(px(RADIUS_MD))
            .border_1()
            .border_color(tokens.input)
            .bg(tokens.background)
            .px(px(12.))
            .text_size(px(12.))
            .aria_label(netcatty_ui::i18n::Messages::current(cx).text("ai.chat.renameChat"))
            .on_mouse_down_out(move |_, _, cx| {
                if outside.lock().renaming.as_ref() == Some(&outside_id) {
                    let text = outside_input.read(cx).value().to_string();
                    commit(&outside, &text, cx);
                }
            })
            .on_click(|_, _, cx| cx.stop_propagation())
            .capture_action(move |_: &crate::shell::DismissOverlayAction, w, cx| dismiss(w, cx))
            .capture_action(move |_: &gpui_kit::base::input::Escape, w, cx| escape(w, cx))
            .capture_key_down(move |e, w, cx| {
                if e.keystroke.key == "escape" {
                    cancel(w, cx);
                }
            })
            .child(Input::new(&input).appearance(false).h_full().p_0().text_size(px(12.)))
            .into_any_element(),
    ))
}
