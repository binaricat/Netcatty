//! AI > Tool access > Chat history model selection.
use crate::chrome::settings::sidebar_search::SearchTarget as _;
use super::*;
use crate::chrome::settings::tab_ai::stored_provider_configs;
use crate::chrome::side_panel::ai_chat::{model_catalog, model_prefs, parse_configured_providers};
use parking_lot::Mutex;

const INHERIT: &str = "__netcatty_inherit_catty__";

#[derive(Default)]
pub(super) struct Picker {
    pending: Option<(String, Value)>,
    catalog: Arc<Mutex<model_catalog::Catalog>>,
}

fn save(view: &mut SettingsWindowView, value: Value, cx: &mut Context<SettingsWindowView>) {
    let Some(settings) = view.settings_runtime.as_mut() else {
        return;
    };
    if let Err(e) = settings.save_title_model(value) {
        if matches!(e, netcatty_domain::DomainError::Validation(_)) {
            if settings.reload_provider_list().is_ok() {
                tab_ai::invalidate_providers(cx.entity_id());
            }
        }
        crate::chrome::overlays::toast_error(e.to_string(), None);
    }
    view.title_picker.pending = None;
    cx.notify();
}

fn select(
    id: &'static str,
    view: &SettingsWindowView,
    t: &NetcattyTokens,
    selected: &str,
    options: Vec<NcSelectOption>,
    placeholder: &'static str,
    disabled: bool,
    on_select: impl Fn(&mut SettingsWindowView, &str, &mut Context<SettingsWindowView>) + 'static,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let label = options
        .iter()
        .find(|o| o.value.as_ref() == selected)
        .map(|o| o.label.clone())
        .unwrap_or_else(|| placeholder.into());
    sections::render_settings_select(
        id, view, t, selected.to_owned().into(), label, options,
        sections::SelectLayout::Fixed { width: 192., disabled },
        None,
        move |view, value, _, cx| on_select(view, &value, cx),
        cx,
    ).into_any_element()
}

fn picker(
    view: &SettingsWindowView,
    t: &NetcattyTokens,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let labels = netcatty_ui::i18n::Messages::current(cx);
    let Some(settings) = view.settings_runtime.as_ref() else {
        return div().into_any_element();
    };
    let ai = &settings.settings().ai;
    let saved = ai.extras.get("titleModel").cloned().unwrap_or_default();
    let pending = view
        .title_picker
        .pending
        .as_ref()
        .filter(|(_, previous)| previous == &saved)
        .map(|(id, _)| id.as_str());
    let target = pending.or_else(|| saved["providerId"].as_str());
    let providers = parse_configured_providers(stored_provider_configs(ai));
    let enabled: Vec<_> = providers.iter().filter(|p| p.enabled).collect();
    if target.is_none() && enabled.is_empty() {
        return div()
            .text_size(px(12.))
            .text_color(t.muted_foreground)
            .child(labels.text("ai.chatHistory.titleModel.none"))
            .into_any_element();
    }
    let selected = enabled
        .iter()
        .find(|p| Some(p.id.as_str()) == target)
        .copied();
    let mut options = vec![NcSelectOption::new(
        INHERIT,
        labels.text("ai.chatHistory.titleModel.useCurrentCatty"),
    )];
    options.extend(
        enabled
            .iter()
            .map(|p| NcSelectOption::new(p.id.clone(), p.name.clone())),
    );
    if let Some(id) = target.filter(|_| selected.is_none()) {
        let name = providers
            .iter()
            .find(|p| p.id == id)
            .map_or(id, |p| &p.name);
        options.push(
            NcSelectOption::new(
                id.to_owned(),
                format!(
                    "{name} ({})",
                    labels.text("ai.chatHistory.titleModel.unavailable")
                ),
            )
            .disabled(true),
        );
    }
    let mut row = div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap(px(8.))
        .min_w_0()
        .child(select(
            "ai-title-provider",
            view,
            t,
            target.unwrap_or(INHERIT),
            options,
            labels.text("ai.chatHistory.titleModel.providerPlaceholder"),
            false,
            |view, id, cx| {
                if id == INHERIT {
                    save(view, Value::Null, cx);
                    return;
                }
                let Some(settings) = view.settings_runtime.as_ref() else {
                    return;
                };
                let current = &settings.settings().ai;
                let candidates = parse_configured_providers(stored_provider_configs(current));
                let Some(provider) = candidates.iter().find(|p| p.enabled && p.id == id) else {
                    return;
                };
                let seed = provider.model_list().into_iter().next().or_else(|| {
                    tab_ai::provider_preset(provider.config.provider_id)
                        .default_models
                        .first()
                        .map(|s| s.to_string())
                });
                if let Some(model) = seed.filter(|_| settings.local_ui::<bool>("cattyTitleReselect") != Some(true)) {
                    save(view, json!({"providerId":id,"modelId":model}), cx);
                } else {
                    view.title_picker.pending = Some((
                        id.to_owned(),
                        current
                            .extras
                            .get("titleModel")
                            .cloned()
                            .unwrap_or_default(),
                    ));
                    cx.notify();
                }
            },
            cx,
        ));
    if target.is_none() {
        let (provider, model) = model_prefs::effective_catty(settings, &providers);
        if let Some(provider) = provider.filter(|p| p.enabled && !model.is_empty()) {
            let text = format!("{} · {model}", provider.name);
            row = row.child(
                div()
                    .id("ai-title-inherited")
                    .debug_selector(|| "ai-title-inherited".into())
                    .max_w(px(192.))
                    .truncate()
                    .text_size(px(12.))
                    .text_color(t.muted_foreground)
                    .child(text.clone())
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(text.clone()).build(w, cx)
                    }),
            );
        }
    } else {
        let model = if pending.is_some() {
            ""
        } else {
            saved["modelId"].as_str().unwrap_or_default().trim()
        };
        let rows = selected
            .map(|p| {
                model_catalog::models(p, Some(settings.root_dir()), &view.title_picker.catalog, cx)
            })
            .unwrap_or_default();
        let mut options: Vec<_> = rows
            .into_iter()
            .map(|m| NcSelectOption::new(m.id.clone(), m.name.unwrap_or(m.id)))
            .collect();
        if !model.is_empty() && !options.iter().any(|o| o.value.as_ref() == model) {
            options.insert(0, NcSelectOption::new(model.to_owned(), model.to_owned()));
        }
        let provider_id = selected.map(|p| p.id.clone());
        let disabled = provider_id.is_none() || view.title_picker.catalog.lock().loading;
        row = row.child(select(
            "ai-title-model",
            view,
            t,
            model,
            options,
            labels.text("ai.chatHistory.titleModel.modelPlaceholder"),
            disabled,
            move |view, chosen, cx| {
                if let Some(id) = &provider_id {
                    if !chosen.is_empty() {
                        save(view, json!({"providerId":id,"modelId":chosen}), cx);
                    }
                }
            },
            cx,
        ));
    }
    row.into_any_element()
}

pub(super) fn section(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let t = view.tokens(cx);
    let labels = netcatty_ui::i18n::Messages::current(cx);
    sections::section_block(
        &t,
        labels.text("ai.chatHistory.title"),
        sections::setting_card(&t, vec![
            div().w_full().flex().flex_col().children([
                sections::setting_row(
                    &t, labels.text("ai.chatHistory.messageCap"),
                    Some(labels.text("ai.chatHistory.messageCap.description")),
                    super::tab_ai::history_message_cap(view, window, cx),
                ).at_setting("ai-chat-history-message-cap", view, cx),
                super::chat_storage::row(view, cx).at_setting("ai-chat-history-storage-usage", view, cx),
                sections::setting_row(
                    &t,
                    labels.text("ai.chatHistory.autoLlmTitle"),
                    Some(labels.text("ai.chatHistory.autoLlmTitle.description")),
                    sections::render_toggle(
                        "ai-auto-title",
                        &t,
                        view.state.ai_auto_llm_title,
                        |view, _, cx| {
                            view.state.ai_auto_llm_title = !view.state.ai_auto_llm_title;
                            view.persist_settings(cx);
                            cx.notify();
                        },
                        cx,
                    ),
                ).at_setting("ai-chat-history-auto-llm-title", view, cx),
                sections::setting_row(
                    &t,
                    labels.text("ai.chatHistory.titleModel"),
                    Some(labels.text("ai.chatHistory.titleModel.description")),
                    picker(view, &t, cx),
                ).at_setting("ai-chat-history-title-model", view, cx),
                super::title_naming::render(view, window, cx),
            ]).into_any_element(),
        ]),
    )
    .mt(px(12.))
    .at_setting("ai-chat-history", view, cx)
}
