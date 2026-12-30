use super::*;
use gpui_kit::component::input::InputEvent;
use std::rc::Rc;

pub(super) const MODEL_KEY: &str = "settings.ai.provider.default_model";

pub(super) fn selected_context(discovery: &ModelDiscoveryState, raw: &str) -> Option<u64> {
    if !discovery.has_fetched || raw.trim().is_empty() {
        return None;
    }
    discovery
        .models
        .iter()
        .find(|m| m.id == raw.trim())?
        .context_window
}

pub(super) fn reasoning_options(
    m: crate::chrome::i18n::Messages,
) -> [(&'static str, &'static str); 6] {
    ["", "low", "medium", "high", "xhigh", "max"].map(|value| {
        (
            value,
            if value.is_empty() {
                m.text("ai.providers.advancedParams.default")
            } else {
                reasoning_effort_label(value)
            },
        )
    })
}

pub(super) fn placeholder(input: &Entity<InputState>, text: &str, w: &mut Window, cx: &mut App) {
    if input.read(cx).presentation().placeholder().as_ref() != text {
        input.update(cx, |field, cx| {
            field.set_placeholder(text.to_owned(), w, cx)
        });
    }
}

/// One pair of subscriptions per mounted input pair. A programmatic selection
/// should close the list even on platforms that emit Change for set_value().
pub(super) struct ModelInputs {
    pub accepted: Rc<RefCell<Option<String>>>,
    pub scroll: ScrollHandle,
    _subscriptions: [Subscription; 2],
}

pub(super) fn bind(
    model: &Entity<InputState>,
    context: &Entity<InputState>,
    instance: uuid::Uuid,
    can_suggest: bool,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> Entity<ModelInputs> {
    let weak = cx.weak_entity();
    let key = SharedString::from(format!(
        "model-input-{instance}-{:?}-{:?}-{can_suggest}",
        model.entity_id(),
        context.entity_id()
    ));
    window.use_keyed_state(key, cx, |w, cx| {
        let weak_model = weak.clone();
        let accepted = Rc::new(RefCell::new(None));
        let selection = accepted.clone();
        let scroll = ScrollHandle::new();
        let reset = scroll.clone();
        let model_sub =
            cx.subscribe_in(model, w, move |_: &mut ModelInputs, field, event, w, cx| {
                let open = match event {
                    InputEvent::Focus => can_suggest,
                    InputEvent::Blur => false,
                    InputEvent::Change => {
                        let text = field.read(cx).value().to_string();
                        if selection.borrow_mut().take().as_ref() == Some(&text) {
                            return;
                        }
                        can_suggest && field.focus_handle(cx).is_focused(w)
                    }
                    _ => return,
                };
                let _ = weak_model.update(cx, |_, cx| {
                    with_ai_store(cx.entity_id(), |store| {
                        if let Some(editor) =
                            store.editor.as_mut().filter(|ed| ed.instance == instance)
                        {
                            editor.discovery.is_open = open;
                            editor.discovery.highlight = 0;
                        }
                    });
                    reset.set_offset(point(px(0.), px(0.)));
                    cx.notify();
                });
            });
        let context_sub =
            cx.subscribe_in(context, w, move |_: &mut ModelInputs, _, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let _ = weak.update(cx, |_, cx| {
                        with_ai_store(cx.entity_id(), |store| {
                            if let Some(editor) =
                                store.editor.as_mut().filter(|ed| ed.instance == instance)
                            {
                                editor.context_window_error = None;
                            }
                        });
                        cx.notify();
                    });
                }
            });
        ModelInputs {
            accepted,
            scroll,
            _subscriptions: [model_sub, context_sub],
        }
    })
}

#[cfg(test)]
#[path = "provider_model_inputs_tests.rs"]
mod tests;

/// Match the number fields in ProviderConfigForm. Stepping a manually typed
/// off-grid value moves to the next valid tick in the requested direction.
pub(super) fn step_parameter(raw: &str, up: bool, min: f64, max: f64, step: f64) -> String {
    let value = raw.trim().parse::<f64>().ok().filter(|v| v.is_finite()).unwrap_or(0.);
    let scaled = value / step;
    let tick = if up {
        (scaled + 1e-9).floor() + 1.
    } else {
        (scaled - 1e-9).ceil() - 1.
    };
    // The finest supported step is 0.05. Avoid displaying binary rounding noise.
    let next = ((tick * step).clamp(min, max) * 100.).round() / 100.;
    if next == 0. { "0".to_owned() } else { next.to_string() }
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn provider_parameter_step_respects_grid_and_bounds() {
    assert_eq!(step_parameter("0.13", true, 0., 1., 0.05), "0.15");
    assert_eq!(step_parameter("0.13", false, 0., 1., 0.05), "0.1");
    assert_eq!(step_parameter("0.3", true, 0., 2., 0.1), "0.4");
    assert_eq!(step_parameter("-2", false, -2., 2., 0.1), "-2");
    assert_eq!(step_parameter("2", true, -2., 2., 0.1), "2");
    assert_eq!(step_parameter("", true, 1., u32::MAX as f64, 1.), "1");
}
