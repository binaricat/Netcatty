use super::*;
use crate::theme::plugin_packs::ThemeRef;

#[derive(Default)]
pub(super) struct Picker {
    selected: String,
    preview: Option<(ThemeRef, u64)>,
    error: Option<String>,
}
impl Picker {
    pub fn drop_stale_preview(&mut self, store: &AppearanceStore) {
        if self.preview(store).is_none() {
            self.preview = None
        }
    }
    pub fn preview<'a>(&'a self, store: &AppearanceStore) -> Option<&'a ThemeRef> {
        self.preview.as_ref().and_then(|(r, revision)| {
            (*revision == store.plugin_packs.revision()
                && store.plugin_packs.find(r, store.resolved_mode()).is_some())
            .then_some(r)
        })
    }
}
impl SettingsWindowView {
    pub(super) fn apply_theme_pack(&mut self, r: Option<ThemeRef>, cx: &mut Context<Self>) -> bool {
        let store = self.appearance.read(cx);
        if r.is_none()
            && store.plugin_packs.selected(store.resolved_mode()).is_none()
            && self.theme_pack_picker.preview(store).is_none()
        {
            return true;
        }
        let revision = store.plugin_packs.revision();
        match self
            .appearance
            .update(cx, |store, cx| store.apply_plugin_choice(r, revision, cx))
        {
            Ok(()) => {
                self.theme_pack_picker.preview = None;
                self.theme_pack_picker.error = None;
                cx.notify();
                true
            }
            Err(error) => {
                self.theme_pack_picker.error = Some(error);
                cx.notify();
                false
            }
        }
    }
    pub(super) fn choose_builtin(&mut self, id: &str, cx: &mut Context<Self>) {
        let store = self.appearance.read(cx);
        if (store.plugin_packs.selected(store.resolved_mode()).is_some()
            || self.theme_pack_picker.preview(store).is_some())
            && !self.apply_theme_pack(None, cx)
        {
            return;
        }
        self.theme_pack_picker = Picker::default();
        self.appearance
            .update(cx, |s, cx| s.set_palette_for_active_mode(id, cx));
        self.persist_settings(cx);
        cx.notify()
    }
}
pub(super) fn render(
    view: &SettingsWindowView,
    tokens: &NetcattyTokens,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let store = view.appearance.read(cx);
    let mode = store.resolved_mode();
    let packs = &store.plugin_packs;
    let m = super::super::i18n::Messages::for_locale(store.ui_language);
    let ui = to_ui_tokens(tokens);
    let entries: Vec<_> = packs
        .entries
        .iter()
        .filter(|e| e.palette.dark == (mode == crate::theme::ResolvedThemeMode::Dark))
        .collect();
    let selected = entries
        .iter()
        .find(|e| e.key() == view.theme_pack_picker.selected);
    let selected_ref = selected.map(|e| e.reference.clone());
    let mut options = vec![(
        String::new(),
        m.text("settings.plugins.themes.choose").to_owned(),
    )];
    options.extend(entries.iter().map(|e| (e.key(), e.name())));
    let choice = selected.map(|e| e.key()).unwrap_or_default();
    let tip = |s: String| {
        div()
            .text_size(px(12.))
            .text_color(tokens.muted_foreground)
            .child(s)
    };
    let mut pane = div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .py(px(12.))
        .child(
            div()
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .child(m.text("settings.plugins.themes.title")),
        )
        .child(tip(m.text("settings.plugins.themes.description").into()));
    if let Some(applied) = packs.selected(mode) {
        let key = if packs.find(applied, mode).is_some() {
            "settings.plugins.themes.applied"
        } else {
            "settings.plugins.themes.unavailable"
        };
        pane = pane.child(tip(format!(
            "{}: {} · {}",
            m.text(key),
            applied.theme_id,
            applied.version
        )))
    }
    if packs.invalid {
        pane = pane.child(tip(m.text("settings.plugins.themes.invalid").into()))
    }
    if let Some(e) = view
        .theme_pack_picker
        .error
        .as_ref()
        .or(packs.load_error.as_ref())
    {
        pane = pane.child(
            div()
                .text_size(px(12.))
                .text_color(tokens.destructive)
                .child(e.clone()),
        )
    }
    if entries.is_empty() {
        pane = pane.child(tip(m.text("settings.plugins.themes.empty").into()))
    } else {
        pane = pane.child(sections::render_select_owned_dropdown(
            "plugin-theme-select",
            view,
            tokens,
            choice,
            options,
            260.,
            |view, choice, _, cx| {
                view.theme_pack_picker = Picker {
                    selected: choice.to_string(),
                    ..Default::default()
                };
                cx.notify()
            },
            cx,
        ))
    }
    let preview = selected_ref.clone();
    let buttons = div()
        .flex()
        .flex_wrap()
        .gap(px(8.))
        .child(
            NcButton::new("plugin-theme-preview", &ui)
                .size(NcButtonSize::Sm)
                .variant(NcButtonVariant::Outline)
                .label(m.text("settings.plugins.themes.preview"))
                .disabled(preview.is_none())
                .on_click(cx.listener(move |v, _, _, cx| {
                    if let Some(r) = &preview {
                        v.theme_pack_picker.preview =
                            Some((r.clone(), v.appearance.read(cx).plugin_packs.revision()));
                        cx.notify()
                    }
                })),
        )
        .child(
            NcButton::new("plugin-theme-apply", &ui)
                .size(NcButtonSize::Sm)
                .label(m.text("settings.plugins.themes.apply"))
                .disabled(selected_ref.is_none())
                .on_click(cx.listener(move |v, _, _, cx| {
                    if let Some(r) = &selected_ref {
                        v.apply_theme_pack(Some(r.clone()), cx);
                    }
                })),
        )
        .child(
            NcButton::new("plugin-theme-cancel", &ui)
                .size(NcButtonSize::Sm)
                .variant(NcButtonVariant::Ghost)
                .label(m.text("settings.plugins.themes.cancel"))
                .on_click(cx.listener(|v, _, _, cx| {
                    v.theme_pack_picker.preview = None;
                    cx.notify()
                })),
        )
        .child(
            NcButton::new("plugin-theme-restore", &ui)
                .size(NcButtonSize::Sm)
                .variant(NcButtonVariant::Outline)
                .label(m.text("settings.plugins.themes.restore"))
                .on_click(cx.listener(|v, _, _, cx| {
                    if v.apply_theme_pack(None, cx) {
                        v.theme_pack_picker = Picker::default();
                        v.appearance
                            .update(cx, |s, cx| s.restore_default_palette_for_active_mode(cx));
                        v.persist_settings(cx)
                    }
                })),
        );
    pane.child(buttons).into_any_element()
}
