use super::*;
use crate::theme::plugin_packs::ThemeRef;

impl SettingsWindowView {
    pub(super) fn apply_theme_pack(
        &mut self,
        choice: Option<ThemeRef>,
        cx: &mut Context<Self>,
    ) -> bool {
        let store = self.appearance.read(cx);
        let mode = store.resolved_mode();
        self.theme_pack_error = None;
        if choice.is_none() && store.plugin_packs.selected(mode).is_none() {
            return true;
        }
        let revision = store.plugin_packs.revision();
        let result = self.appearance.update(cx, |store, cx| {
            store.apply_plugin_choice(choice, revision, cx)
        });
        self.theme_pack_error = result.err().map(|error| (mode, error));
        cx.notify();
        self.theme_pack_error.is_none()
    }

    pub(super) fn choose_builtin(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.apply_theme_pack(None, cx) {
            self.appearance
                .update(cx, |s, cx| s.set_palette_for_active_mode(id, cx));
            self.persist_settings(cx);
            cx.notify();
        }
    }
}

pub(super) fn feedback(
    view: &SettingsWindowView,
    tokens: &NetcattyTokens,
    cx: &mut Context<SettingsWindowView>,
) -> Option<AnyElement> {
    let store = view.appearance.read(cx);
    let mode = store.resolved_mode();
    let packs = &store.plugin_packs;
    let unavailable = packs
        .selected(mode)
        .filter(|r| packs.find(r, mode).is_none());
    let error = view
        .theme_pack_error
        .as_ref()
        .filter(|(m, _)| *m == mode)
        .map(|(_, error)| error)
        .or(packs.load_error.as_ref());
    if unavailable.is_none() && error.is_none() && !packs.invalid {
        return None;
    }
    let m = super::super::i18n::Messages::for_locale(store.ui_language);
    let mut row = div()
        .id("plugin-theme-feedback")
        .debug_selector(|| "plugin-theme-feedback".into())
        .flex()
        .flex_col()
        .items_start()
        .gap(px(8.))
        .py(px(12.))
        .text_size(px(12.))
        .text_color(tokens.muted_foreground);
    if let Some(applied) = unavailable {
        row = row
            .child(format!(
                "{}: {} · {}",
                m.text("settings.plugins.themes.unavailable"),
                applied.theme_id,
                applied.version
            ))
            .child(
                NcButton::new("plugin-theme-restore", &to_ui_tokens(tokens))
                    .size(NcButtonSize::Sm)
                    .variant(NcButtonVariant::Outline)
                    .label(m.text("settings.plugins.themes.restore"))
                    .on_click(cx.listener(|v, _, _, cx| {
                        if v.apply_theme_pack(None, cx) {
                            v.appearance
                                .update(cx, |s, cx| s.restore_default_palette_for_active_mode(cx));
                            v.persist_settings(cx)
                        }
                    })),
            );
    }
    if packs.invalid {
        row = row.child(m.text("settings.plugins.themes.invalid"));
    }
    if let Some(error) = error {
        row = row.child(div().text_color(tokens.destructive).child(error.clone()));
    }
    Some(row.into_any_element())
}
