use crate::chrome::settings::sidebar_search::SearchTarget as _;
use super::{
    sections::{
        render_icon_select_dropdown, render_toggle, section_block, setting_card, setting_row,
    },
    *,
};
use crate::runtime::web_search::{self as store, Edit};
use gpui_kit::component::input::{InputEvent, InputState};
use netcatty_transport::web_search::{Config, Provider};
use netcatty_forms::{NcInput, NcInputSize};

pub(super) struct Form {
    pub config: Config,
    pub key: Entity<InputState>,
    pub host: Entity<InputState>,
    pub limit: Entity<InputState>,
    error: Option<String>,
    pub editing: bool,
    key_dirty: bool,
    show_key: bool,
    _subscriptions: Vec<Subscription>,
}

fn input(
    value: &str,
    placeholder: &str,
    mask: bool,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> Entity<InputState> {
    cx.new(|cx| {
        let mut input = InputState::new(window, cx)
            .placeholder(placeholder.to_owned())
            .masked(mask);
        if !value.is_empty() {
            input.set_value(value.to_owned(), window, cx);
        }
        input
    })
}

fn art(id: &str) -> Option<&'static str> {
    Some(match Provider::from_id(id)? {
        Provider::Tavily => "ai/search/tavily.svg",
        Provider::Exa => "ai/search/exa.png",
        Provider::Bocha => "ai/search/bocha.webp",
        Provider::DeepSeek => "ai/providers/deepseek.svg",
        Provider::Zhipu => "ai/search/zhipu.png",
        Provider::Searxng => "ai/search/searxng.svg",
    })
}

impl SettingsWindowView {
    #[cfg(test)]
    pub(crate) fn web_key_masked(&self, cx: &App) -> bool {
        self.search_form.as_ref().is_none_or(|form| form.key.read(cx).presentation().is_masked())
    }

    #[cfg(test)]
    pub(crate) fn capture_web_search(&mut self, name: &str, w: &mut Window, cx: &mut Context<Self>) {
        self.open_select_id = None;
        self.load_search_form(w, cx);
        if name == "web-menu" {
            self.toggle_keyboard_select("ai-web-search-provider", Provider::ALL.len(), 0, w, cx);
        } else if name == "web-searxng" {
            assert!(self.save_search(Edit::Provider(Provider::Searxng), cx));
            self.load_search_form(w, cx);
        }
    }

    pub(super) fn edit_search_connection(&mut self, host: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.search_form.as_mut() else { return };
        form.editing = true;
        let field = if host || !form.config.provider_id.requires_key() { &form.host } else { &form.key };
        field.focus_handle(cx).focus(w, cx);
        cx.notify();
    }

    pub(super) fn load_search_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (cfg, key, error) = match (self.settings_runtime.as_mut(), self.vault_runtime.as_ref())
        {
            (Some(s), Some(v)) => match SettingsRuntime::open_in_dir(s.root_dir().to_owned())
                .and_then(|mut latest| {
                    let cfg = store::migrate(&mut latest, v)?;
                    for name in ["webSearchConfig", "webSearch"] {
                        let extras = &mut s.settings_mut().ai.extras;
                        if let Some(value) = latest.settings().ai.extras.get(name) {
                            extras.insert(name.into(), value.clone());
                        } else {
                            extras.remove(name);
                        }
                    }
                    Ok(cfg)
                }) {
                Ok(cfg) => match store::key(v, &cfg) {
                    Ok(key) => (cfg, key.unwrap_or_default(), None),
                    Err(e) => (cfg, String::new(), Some(e.to_string())),
                },
                Err(e) => (
                    store::config(s.settings()),
                    String::new(),
                    Some(e.to_string()),
                ),
            },
            _ => (Config::default(), String::new(), None),
        };
        let labels = crate::chrome::i18n::Messages::current(cx);
        let key = input(
            &key,
            labels.text("ai.webSearch.apiKey.placeholder"),
            true,
            window,
            cx,
        );
        let host = input(
            cfg.endpoint(),
            if cfg.provider_id.endpoint().is_empty() {
                "https://..."
            } else {
                cfg.provider_id.endpoint()
            },
            false,
            window,
            cx,
        );
        let limit = input(&cfg.max_results.to_string(), "5", false, window, cx);
        let subscriptions = vec![cx.subscribe(&key, |v, field, event, _| {
            if matches!(event, InputEvent::Change) {
                if let Some(form) = v.search_form.as_mut().filter(|f| f.editing && f.key == field) {
                    form.key_dirty = true;
                }
            }
        }), cx.subscribe_in(&limit, window, |v, field, event, w, cx| {
            if !matches!(event, InputEvent::Change) { return; }
            let Some(current) = v.search_form.as_ref().map(|f| f.config.max_results) else { return; };
            let value = field.read(cx).value().parse::<u8>();
            match value {
                Ok(n @ 1..=20) if n != current => { v.save_search(Edit::Limit(n), cx); }
                Ok(n) if n == current => {}
                _ => field.update(cx, |state, cx| state.set_value(current.to_string(), w, cx)),
            }
        })];
        self.search_form = Some(Form {
            config: cfg,
            key,
            host,
            limit,
            error,
            editing: false,
            key_dirty: false,
            show_key: false,
            _subscriptions: subscriptions,
        });
    }

    pub(super) fn finish_search_connection(&mut self, save: bool, w: &mut Window, cx: &mut Context<Self>) {
        if save {
            let Some(form) = self.search_form.as_ref() else { return; };
            let host = form.host.read(cx).value().trim().to_owned();
            let value = form.key.read(cx).value().trim().to_owned();
            let key = (form.key_dirty && form.config.provider_id.requires_key() && self.vault_runtime.as_ref().is_some_and(|v| {
                match store::key(v, &form.config) {
                    Ok(old) => old.as_deref().unwrap_or_default() != value,
                    Err(_) => !value.is_empty(),
                }
            })).then_some(value);
            if (key.is_some() || host != form.config.endpoint()) && !self.save_search(Edit::Connection { host, key }, cx) { return; }
        }
        self.load_search_form(w, cx);
        self.select_trigger("ai-search-edit", cx).focus(w, cx);
        cx.notify();
    }

    fn save_search(&mut self, edit: Edit, cx: &mut Context<Self>) -> bool {
        let (Some(s), Some(v), Some(form)) = (
            self.settings_runtime.as_mut(),
            self.vault_runtime.as_ref(),
            self.search_form.as_mut(),
        ) else {
            return false;
        };
        let limit_only = matches!(edit, Edit::Limit(_));
        match store::update(s, v, &form.config, edit) {
            Ok(config) => {
                // A result-limit change can merge with another window's
                // provider edits. Do not adopt credentials not shown here.
                if limit_only {
                    form.config.max_results = config.max_results;
                } else {
                    form.config = config;
                }
                form.error = None;
                cx.notify();
                true
            }
            Err(error) => {
                form.error = Some(error.to_string());
                cx.notify();
                false
            }
        }
    }
}

pub(super) fn render(
    view: &SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let Some(form) = &view.search_form else {
        return div().into_any_element();
    };
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let labels = crate::chrome::i18n::Messages::current(cx);
    let cfg = &form.config;
    let options = Provider::ALL.map(|p| (p.id(), p.label()));
    let mut rows = vec![
        setting_row(
            &tokens,
            labels.text("ai.webSearch.enable"),
            Some(labels.text("ai.webSearch.enable.description")),
            render_toggle(
                "ai-web-search-enable",
                &tokens,
                cfg.enabled,
                |v, _, cx| {
                    let enabled = !v.search_form.as_ref().unwrap().config.enabled;
                    v.save_search(Edit::Enabled(enabled), cx);
                },
                cx,
            ),
        ).at_setting("ai-web-search-enable", view, cx),
        setting_row(
            &tokens,
            labels.text("ai.webSearch.provider"),
            Some(labels.text("ai.webSearch.provider.description")),
            render_icon_select_dropdown(
                "ai-web-search-provider",
                view,
                &tokens,
                cfg.provider_id.id(),
                &options,
                192.,
                art,
                |v, id, w, cx| {
                    if let Some(provider) = Provider::from_id(&id) {
                        if v.search_form.as_ref().is_some_and(|f| f.config.provider_id != provider)
                            && v.save_search(Edit::Provider(provider), cx) {
                            v.load_search_form(w, cx);
                        }
                    }
                },
                cx,
            ),
        ).at_setting("ai-web-search-provider", view, cx),
    ];
    let status = if cfg.provider_id.requires_key() {
        labels.text(if cfg.credential_slot.is_some() || cfg.sealed_api_key.is_some() {
            "ai.providers.apiKeyConfigured"
        } else { "ai.providers.noApiKey" })
    } else { labels.text("ai.webSearch.apiHost.searxngDescription") };
    rows.push(setting_row(&tokens, cfg.provider_id.label(), Some(status),
        NcButton::new("ai-search-edit", &ui).variant(NcButtonVariant::Outline).size(NcButtonSize::Sm)
            .track_focus(&view.select_trigger("ai-search-edit", cx))
            .label(labels.text("common.edit"))
            .on_click(cx.listener(|v, _, w, cx| v.edit_search_connection(false, w, cx))))
        .into_any_element());
    let mut fields = vec![];
    if form.editing && cfg.provider_id.requires_key() {
        fields.push(setting_row(
            &tokens,
            labels.text("ai.webSearch.apiKey"),
            Some(labels.text("ai.webSearch.apiKey.description")),
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .debug_selector(|| "ai-web-search-api-key".into())
                        .w(px(256.))
                        .child(NcInput::new(&form.key, &ui).size(NcInputSize::HostField).height(px(36.))),
                )
                .child(
                    div()
                        .id("ai-web-search-key-visibility")
                        .track_focus(&view.select_trigger("ai-web-search-key-visibility", cx))
                        .debug_selector(|| "ai-web-search-key-visibility".into())
                        .size(px(26.))
                        .rounded(px(4.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .text_color(tokens.muted_foreground)
                        .hover(|el| el.bg(tokens.muted))
                        .child(
                            Icon::new(if !form.show_key {
                                IconName::Eye
                            } else {
                                IconName::EyeOff
                            })
                            .size(px(14.)),
                        )
                        .on_click(cx.listener(|v, _, w, cx| v.toggle_search_key(w, cx))),
                ),
        ).at_setting("ai-web-search-api-key", view, cx));
    }
    if form.editing { fields.push(setting_row(
        &tokens,
        labels.text("ai.webSearch.apiHost"),
        Some(labels.text(if cfg.provider_id == Provider::Searxng {
            "ai.webSearch.apiHost.searxngDescription"
        } else {
            "ai.webSearch.apiHost.description"
        })),
        div()
            .debug_selector(|| "ai-web-search-api-host".into())
            .w(px(256.))
            .child(NcInput::new(&form.host, &ui).size(NcInputSize::HostField).height(px(36.))),
    ).at_setting("ai-web-search-api-host", view, cx)); }
    rows.push(setting_row(
        &tokens,
        labels.text("ai.webSearch.maxResults"),
        Some(labels.text("ai.webSearch.maxResults.description")),
        div()
            .debug_selector(|| "ai-web-search-max-results".into())
            .capture_key_down(cx.listener(|view, event: &KeyDownEvent, w, cx| {
                let Some(form) = view.search_form.as_ref() else { return };
                if !form.limit.focus_handle(cx).is_focused(w) { return; }
                let current = form.config.max_results;
                let next = match event.keystroke.key.as_str() {
                    "up" => current.saturating_add(1).min(20),
                    "down" => current.saturating_sub(1).max(1),
                    _ => return,
                };
                w.prevent_default();
                cx.stop_propagation();
                let field = form.limit.clone();
                if current != next && view.save_search(Edit::Limit(next), cx) {
                    field.update(cx, |state, cx| state.set_value(next.to_string(), w, cx));
                }
            }))
            .w(px(80.))
            .child(NcInput::new(&form.limit, &ui).size(NcInputSize::HostField).height(px(36.)).text_right()),
    ).at_setting("ai-web-search-max-results", view, cx));
    if let Some(error) = &form.error {
        let target = if form.editing { &mut fields } else { &mut rows };
        target.push(
            div()
                .text_xs()
                .text_color(tokens.destructive)
                .child(error.clone())
                .into_any_element(),
        );
    }
    section_block(
        &tokens,
        labels.text("ai.webSearch.title"),
        setting_card(&tokens, rows),
    )
    .pt(px(3.)).gap(px(12.))
    .capture_key_down(cx.listener(|v, e: &KeyDownEvent, w, cx| {
        if !e.is_held && matches!(e.keystroke.key.as_str(), "enter" | "space") && v.select_trigger("ai-search-edit", cx).is_focused(w) {
            v.edit_search_connection(false, w, cx);
            w.prevent_default();
            cx.stop_propagation();
        }
    }))
    .when(form.editing, |root| {
        let close = view.select_trigger("ai-search-close", cx);
        let cancel = view.select_trigger("ai-search-cancel", cx);
        let save = view.select_trigger("ai-search-save", cx);
        let eye = view.select_trigger("ai-web-search-key-visibility", cx);
        let mut order = vec![close.clone()];
        if cfg.provider_id.requires_key() { order.extend([form.key.focus_handle(cx), eye.clone()]); }
        order.extend([form.host.focus_handle(cx), cancel.clone(), save.clone()]);
        root.child(NcDialog::new("ai-search-connection", cfg.provider_id.label(), &ui)
            .width(600.).scroll_within_viewport(24.)
            .confirm_keyboard(&close, cx.listener(move |v, e: &KeyDownEvent, w, cx| {
                let Some(i) = order.iter().position(|h| h.is_focused(w)) else { return; };
                let n = order.len();
                match e.keystroke.key.as_str() {
                    "tab" => order[(i + if e.keystroke.modifiers.shift { n-1 } else { 1 }) % n].focus(w, cx),
                    "enter" | "space" if !e.is_held && eye.is_focused(w) => v.toggle_search_key(w, cx),
                    "enter" | "space" if !e.is_held && (i == 0 || i >= n-2) => v.finish_search_connection(i == n-1, w, cx),
                    _ => return,
                }
                w.prevent_default();
                cx.stop_propagation();
            }))
            .on_close(cx.listener(|v, _, w, cx| v.finish_search_connection(false, w, cx)))
            .child(div().flex().flex_col().children(fields))
            .footer(div().flex().gap(px(8.))
                .child(NcButton::new("ai-search-cancel", &ui).track_focus(&cancel).variant(NcButtonVariant::Outline)
                    .label(labels.text("common.cancel")).on_click(cx.listener(|v, _, w, cx| v.finish_search_connection(false, w, cx))))
                .child(NcButton::new("ai-search-save", &ui).track_focus(&save)
                    .label(labels.text("common.save")).on_click(cx.listener(|v, _, w, cx| v.finish_search_connection(true, w, cx))))))
    })
    .into_any_element()
}

impl SettingsWindowView {
    fn toggle_search_key(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(f) = self.search_form.as_mut() {
            f.show_key = !f.show_key;
            f.key.update(cx, |key, cx| key.set_masked(!f.show_key, w, cx));
            cx.notify();
        }
    }
}
