use crate::chrome::settings::sidebar_search::SearchTarget as _;
use std::cell::RefCell;
use std::sync::Arc;

use super::*;
use gpui_kit::component::input::{InputEvent, InputState};

const ID: &str = "term-cjk-font";

pub(super) fn references_deferred_bundled_font(name: &str) -> bool {
    let trimmed = name.trim();
    trimmed.eq_ignore_ascii_case("Sarasa Mono SC")
        || trimmed.eq_ignore_ascii_case("sarasa-mono-sc")
        || trimmed.eq_ignore_ascii_case("Symbols Nerd Font Mono")
        || trimmed.eq_ignore_ascii_case("local-Symbols Nerd Font Mono")
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Field {
    Interface,
    Notes,
    Primary,
    Fallback,
}

impl Field {
    fn id(self) -> &'static str {
        match self {
            Self::Interface => "appearance-ui-font",
            Self::Notes => "appearance-notes-font",
            Self::Primary => "term-font-family",
            Self::Fallback => ID,
        }
    }
    fn picker(self, view: &SettingsWindowView) -> &Picker {
        match self {
            Self::Interface => &view.interface_font_picker,
            Self::Notes => &view.notes_font_picker,
            Self::Primary => &view.primary_font_picker,
            Self::Fallback => &view.cjk_picker,
        }
    }
    fn picker_mut(self, view: &mut SettingsWindowView) -> &mut Picker {
        match self {
            Self::Interface => &mut view.interface_font_picker,
            Self::Notes => &mut view.notes_font_picker,
            Self::Primary => &mut view.primary_font_picker,
            Self::Fallback => &mut view.cjk_picker,
        }
    }
    fn label(self, state: &SettingsState, cx: &gpui_kit::App) -> String {
        match self {
            Self::Interface => state.interface_font_family.clone(),
            Self::Notes => {
                let Some(raw) = state.notes_font.as_deref().filter(|v| !v.is_empty()) else {
                    return netcatty_ui::i18n::Messages::current(cx).text("settings.vault.notesFontDefault").to_owned();
                };
                let family = raw.trim_end_matches(", monospace").trim_matches('"');
                crate::theme::terminal_appearance::try_system_font_snapshot(cx)
                    .and_then(|snapshot| snapshot.terminal_fonts.iter()
                        .find(|f| f.id == raw || f.family == family || f.name == raw)
                        .map(|f| f.name.clone()))
                    .unwrap_or_else(|| family.to_owned())
            }
            Self::Primary => {
                crate::theme::terminal_appearance::terminal_font_family_name(&state.terminal_font)
            }
            Self::Fallback => state.terminal_cjk_font.clone(),
        }
    }
    fn commit(
        self,
        view: &mut SettingsWindowView,
        value: SharedString,
        win: &mut Window,
        cx: &mut Context<SettingsWindowView>,
    ) {
        let value = value.trim().to_owned();
        match self {
            Self::Notes => {
                view.state.notes_font = (!value.is_empty()).then_some(value);
            }
            Self::Interface => {
                view.appearance
                    .update(cx, |store, cx| store.set_ui_font_family(&value, cx));
                view.state.interface_font_family =
                    view.appearance.read(cx).ui_font_family.to_string();
            }
            Self::Fallback => {
                if references_deferred_bundled_font(&value) {
                    crate::assets::ensure_terminal_fonts_registered(cx);
                }
                view.state.terminal_cjk_font = value;
                view.publish_terminal_text_options(cx);
            }
            Self::Primary => {
                if references_deferred_bundled_font(&value) {
                    crate::assets::ensure_terminal_fonts_registered(cx);
                }
                view.state.terminal_font = value.clone();
                view.appearance
                    .update(cx, |store, cx| store.set_terminal_font_family(value, cx));
            }
        }
        view.persist_settings(cx);
        self.dismiss(view, win, cx);
    }
    fn dismiss(
        self,
        view: &mut SettingsWindowView,
        win: &mut Window,
        cx: &mut Context<SettingsWindowView>,
    ) {
        view.open_select_id = None;
        let label = self.label(&view.state, cx);
        let picker = self.picker_mut(view);
        picker.reset_list();
        picker.input.update(cx, |input, cx| {
            if input.value().as_str() != label {
                input.set_value(label, win, cx);
            }
            if self != Self::Fallback && input.focus_handle(cx).is_focused(win) {
                input.select_all(win, cx);
            }
        });
        cx.notify();
    }
}

pub(super) fn sync_closed_fields(
    view: &SettingsWindowView,
    win: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    for kind in [Field::Interface, Field::Notes, Field::Primary, Field::Fallback] {
        if view.open_select_id.as_deref() == Some(kind.id()) {
            continue;
        }
        let input = &kind.picker(view).input;
        let value = kind.label(&view.state, cx);
        if value != input.read(cx).value().as_str() {
            input.update(cx, |f, cx| f.set_value(value, win, cx));
        }
    }
}

#[derive(PartialEq, Eq)]
struct PickerCacheKey {
    font_revision: u64,
    loaded: bool,
    locale: &'static str,
    selected: String,
}

struct CachedPickerOptions {
    key: PickerCacheKey,
    options: Arc<[NcComboboxOption]>,
}

pub(super) struct Picker {
    input: Entity<InputState>,
    active: isize,
    scanning: bool,
    synced_font_revision: u64,
    cached_options: RefCell<Option<CachedPickerOptions>>,
    _events: Subscription,
}

impl Picker {
    pub(super) fn synced_font_revision(&self) -> u64 {
        self.synced_font_revision
    }

    pub(super) fn set_synced_font_revision(&mut self, revision: u64) {
        self.synced_font_revision = revision;
    }

    fn reset_list(&mut self) {
        self.active = -1;
    }

    fn cached_or_build(
        &self,
        open: bool,
        key: PickerCacheKey,
        build: impl FnOnce() -> Vec<NcComboboxOption>,
    ) -> Arc<[NcComboboxOption]> {
        let mut slot = self.cached_options.borrow_mut();
        if let Some(entry) = slot.as_ref() {
            if entry.key == key {
                return entry.options.clone();
            }
        }
        if !open {
            // Avoid building, sorting, or allocating 400-600 combobox options while closed.
            return Arc::from([]);
        }
        let options: Arc<[NcComboboxOption]> = Arc::from(build());
        *slot = Some(CachedPickerOptions {
            key,
            options: options.clone(),
        });
        options
    }

    pub fn new(
        kind: Field,
        state: &SettingsState,
        window: &mut Window,
        cx: &mut Context<SettingsWindowView>,
    ) -> Self {
        let m = netcatty_ui::i18n::Messages::current(cx);
        let placeholder = if kind != Field::Fallback {
            "common.searchPlaceholder"
        } else {
            "settings.terminal.font.cjk.option.auto"
        };
        let input = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder(m.text(placeholder));
            input.set_value(kind.label(state, cx), window, cx);
            input
        });
        let events = cx.subscribe_in(&input, window, move |view, input, event, win, cx| {
            match event {
                InputEvent::Focus => {
                    view.open_select_id = Some(kind.id().into());
                    if kind != Field::Fallback {
                        input.update(cx, |input, cx| input.select_all(win, cx));
                    }
                }
                InputEvent::Change
                    if input.read(cx).value().as_str() != kind.label(&view.state, cx) =>
                {
                    if kind == Field::Fallback
                        && references_deferred_bundled_font(input.read(cx).value().as_str())
                    {
                        crate::assets::ensure_terminal_fonts_registered(cx);
                    }
                    view.open_select_id = Some(kind.id().into());
                    kind.picker_mut(view).reset_list();
                }
                _ => return,
            }
            cx.notify();
        });
        Self {
            input,
            active: -1,
            scanning: false,
            synced_font_revision: 0,
            cached_options: RefCell::new(None),
            _events: events,
        }
    }
}

fn combobox(
    kind: Field,
    view: &SettingsWindowView,
    options: Arc<[NcComboboxOption]>,
    selected: String,
    ui: &netcatty_ui::tokens::UiTokens,
    cx: &Context<SettingsWindowView>,
) -> NcCombobox {
    let m = netcatty_ui::i18n::Messages::current(cx);
    let open = view.open_select_id.as_deref() == Some(kind.id());
    let label = kind.label(&view.state, cx);
    let picker = kind.picker(view);
    let text = if open {
        picker.input.read(cx).value().to_string()
    } else {
        label.clone()
    };
    NcCombobox::new_shared(kind.id(), &picker.input, options, ui)
        .open(open)
        .selected(selected)
        .searching(text != label)
        .input_text(if kind == Field::Fallback && !open && text.is_empty() {
            m.text("settings.terminal.font.cjk.option.auto").to_owned()
        } else {
            text
        })
        .active_index(picker.active)
        .clearable(kind == Field::Fallback)
        .on_clear(cx.listener(move |view, _, win, cx| {
            kind.commit(view, SharedString::default(), win, cx);
        }))
        .empty_text(m.text(if kind != Field::Fallback {
            "common.noResultsFound"
        } else {
            "settings.terminal.font.cjk.empty"
        }))
        .on_active_change(sections::view_value_cb(cx, move |view, i, _, cx| {
            kind.picker_mut(view).active = i;
            cx.notify();
        }))
        .on_open_change(sections::view_value_cb(
            cx,
            move |view, open: bool, win, cx| {
                if open {
                    view.open_select_id = Some(kind.id().into());
                    kind.picker_mut(view).reset_list();
                    let field = kind.picker(view).input.clone();
                    let focus = field.read(cx).focus_handle(cx);
                    win.focus(&focus, cx);
                    if kind != Field::Fallback {
                        field.update(cx, |input, cx| input.select_all(win, cx));
                    }
                    cx.notify();
                } else {
                    kind.dismiss(view, win, cx);
                }
            },
        ))
        .on_select(sections::view_value_cb(cx, move |view, value, win, cx| {
            kind.commit(view, value, win, cx)
        }))
}
pub(super) fn interface(
    view: &SettingsWindowView,
    tokens: &NetcattyTokens,
    cx: &Context<SettingsWindowView>,
) -> AnyElement {
    let m = netcatty_ui::i18n::Messages::current(cx);
    let store = view.appearance.read(cx);
    let open = view.open_select_id.as_deref() == Some(Field::Interface.id());
    let snapshot = crate::theme::terminal_appearance::try_system_font_snapshot(cx);
    let (font_revision, loaded) = snapshot
        .as_ref()
        .map_or((0, false), |s| (s.revision, s.loaded));
    let options = view.interface_font_picker.cached_or_build(
        open,
        PickerCacheKey {
            font_revision,
            loaded,
            locale: m.locale(),
            selected: String::new(),
        },
        || {
            let families: &[String] = snapshot
                .as_ref()
                .map_or(view.installed_font_families.as_slice(), |s| s.families.as_slice());
            crate::theme::ui_fonts::choices(families)
                .into_iter()
                .map(|f| {
                    let mut opt = NcComboboxOption::new(f.id, f.name.clone());
                    opt.font_family = Some(f.name.into());
                    opt
                })
                .collect()
        },
    );
    let family = store.effective_ui_font_family();
    let control = combobox(
        Field::Interface,
        view,
        options,
        store.ui_font_family_id.clone(),
        &to_ui_tokens(tokens),
        cx,
    );
    sections::setting_row(
        tokens,
        m.text("settings.appearance.uiFont"),
        Some(m.text("settings.appearance.uiFont.desc")),
        div().w(px(192.)).font_family(family).child(control),
    ).at_setting("appearance-ui-font", view, cx)
}

pub(super) fn notes(
    view: &SettingsWindowView,
    tokens: &NetcattyTokens,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    let m = netcatty_ui::i18n::Messages::current(cx);
    let snapshot = crate::theme::terminal_appearance::system_font_snapshot(cx);
    let label = Field::Notes.label(&view.state, cx);
    let open = view.open_select_id.as_deref() == Some(Field::Notes.id());
    let options = view.notes_font_picker.cached_or_build(
        open,
        PickerCacheKey {
            font_revision: snapshot.revision,
            loaded: snapshot.loaded,
            locale: m.locale(),
            selected: label.clone(),
        },
        || {
            let mut options = vec![NcComboboxOption::new("", m.text("settings.vault.notesFontDefault"))];
            for font in snapshot.terminal_fonts.iter() {
                let family = &font.family;
                if family.is_empty() {
                    continue;
                }
                // Match the notes toolbar's persisted CSS font stack.
                let css = if family.contains(char::is_whitespace) {
                    format!("\"{family}\", monospace")
                } else {
                    format!("{family}, monospace")
                };
                let mut option = NcComboboxOption::new(css, font.name.clone());
                option.font_family = Some(family.clone().into());
                options.push(option);
            }
            options
        },
    );
    let selected = options.iter().find(|opt| opt.label.as_str() == label)
        .map(|opt| opt.value.to_string()).unwrap_or_default();
    div().w(px(192.)).child(combobox(
        Field::Notes, view, options, selected, &to_ui_tokens(tokens), cx,
    ))
}

pub(super) fn primary(
    view: &SettingsWindowView,
    tokens: &NetcattyTokens,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let m = netcatty_ui::i18n::Messages::current(cx);
    let open = view.open_select_id.as_deref() == Some(Field::Primary.id());
    let snapshot = crate::theme::terminal_appearance::system_font_snapshot(cx);
    let id = netcatty_domain::appearance::resolve_terminal_font_family_id(
        Some(&view.state.terminal_font),
        std::env::consts::OS,
    );
    let id = netcatty_domain::appearance::find_terminal_font(&id)
        .map_or(id.clone(), |font| font.id.to_owned());
    let family = Field::Primary.label(&view.state, cx);
    let options = view.primary_font_picker.cached_or_build(
        open,
        PickerCacheKey {
            font_revision: snapshot.revision,
            loaded: snapshot.loaded,
            locale: m.locale(),
            selected: id.clone(),
        },
        || {
            let mut options = Vec::with_capacity(snapshot.terminal_fonts.len() + 1);
            for f in snapshot.terminal_fonts.iter() {
                if snapshot.loaded
                    && f.id != id
                    && !f.id.is_empty()
                    && !snapshot
                        .families_lower
                        .contains(&f.name.to_ascii_lowercase())
                {
                    continue;
                }
                let mut opt = NcComboboxOption::new(f.id.clone(), f.name.clone());
                opt.font_family = Some(f.name.clone().into());
                options.push(opt);
            }
            if !options.iter().any(|f| f.value.as_str() == id) {
                let mut opt = NcComboboxOption::new(id.clone(), family.clone());
                opt.font_family = Some(family.clone().into());
                options.push(opt);
            }
            options
        },
    );
    let control = combobox(Field::Primary, view, options, id, &to_ui_tokens(tokens), cx);
    sections::setting_row(
        tokens,
        m.text("settings.terminal.font.family"),
        Some(m.text("settings.terminal.font.family.desc")),
        div().w(px(192.)).font_family(family).child(control),
    ).at_setting("terminal-font-family", view, cx)
}
pub(super) fn render(
    view: &SettingsWindowView,
    tokens: &NetcattyTokens,
    cx: &Context<SettingsWindowView>,
) -> AnyElement {
    let m = netcatty_ui::i18n::Messages::current(cx);
    let ui = to_ui_tokens(tokens);
    let open = view.open_select_id.as_deref() == Some(ID);
    let selected = &view.state.terminal_cjk_font;
    let text = if open {
        view.cjk_picker.input.read(cx).value().to_string()
    } else {
        selected.clone()
    };
    let snapshot = crate::theme::terminal_appearance::try_system_font_snapshot(cx);
    let (font_revision, loaded) = snapshot
        .as_ref()
        .map_or((0, false), |s| (s.revision, s.loaded));
    let options = view.cjk_picker.cached_or_build(
        open,
        PickerCacheKey {
            font_revision,
            loaded,
            locale: m.locale(),
            selected: selected.clone(),
        },
        || {
            let installed_vec: Option<Vec<&str>> = if loaded {
                let slice: &[String] = snapshot
                    .as_ref()
                    .map_or(view.installed_font_families.as_slice(), |s| {
                        s.families.as_slice()
                    });
                Some(slice.iter().map(String::as_str).collect())
            } else {
                None
            };
            let available =
                build_terminal_cjk_font_options(installed_vec.as_deref(), selected, &[]);
            let mut options = Vec::with_capacity(available.len());
            for entry in available {
                let mut option = NcComboboxOption::new(entry.value.clone(), entry.value.clone());
                if entry.kind == TerminalCjkFontOptionKind::Auto {
                    option.label = m.text("settings.terminal.font.cjk.option.auto").into();
                } else {
                    let key = match entry.kind {
                        TerminalCjkFontOptionKind::Recommended => {
                            "settings.terminal.font.cjk.option.recommended"
                        }
                        TerminalCjkFontOptionKind::Installed => {
                            "settings.terminal.font.cjk.option.installed"
                        }
                        TerminalCjkFontOptionKind::Unverified => {
                            "settings.terminal.font.cjk.option.unverified"
                        }
                        _ => "settings.terminal.font.cjk.option.unavailable",
                    };
                    option.font_family = Some(entry.value.into());
                    option = option.sublabel(m.text(key));
                }
                options.push(option);
            }
            options
        },
    );
    let combo = combobox(Field::Fallback, view, options, selected.clone(), &ui, cx)
        .height(36.)
        .allow_create(true)
        .create_text(m.text("settings.terminal.font.cjk.useCustom"))
        .on_create(sections::view_value_cb(cx, |view, value, win, cx| {
            Field::Fallback.commit(view, value, win, cx)
        }));
    let refresh = div()
        .id("term-cjk-refresh")
        .debug_selector(|| "term-cjk-refresh".into())
        .flex()
        .items_center()
        .justify_center()
        .size(px(36.))
        .flex_shrink_0()
        .rounded(px(6.))
        .border_1()
        .border_color(tokens.border)
        .when(view.cjk_picker.scanning, |el| el.opacity(0.5))
        .when(!view.cjk_picker.scanning, |el| el.cursor_pointer())
        .tooltip(move |w, cx| {
            gpui_kit::component::tooltip::Tooltip::new(m.text("settings.terminal.font.cjk.refresh"))
                .build(w, cx)
        })
        .when(!view.cjk_picker.scanning, |el| {
            el.on_click(cx.listener(|view, _, _, cx| {
                view.cjk_picker.scanning = true;
                let system = cx.text_system().clone();
                let prepare = crate::assets::prepare_font_access(cx);
                let scan = cx.background_executor().spawn(async move {
                    prepare();
                    system.all_font_names()
                });
                cx.spawn(async move |view, cx| {
                    let families = scan.await;
                    let _ = view.update(cx, |view, cx| {
                        crate::theme::terminal_appearance::replace_available_fonts(
                            families.clone(),
                            cx,
                        );
                        let rev = crate::theme::terminal_appearance::system_font_snapshot(cx)
                            .revision;
                        view.installed_font_families = families;
                        view.cjk_picker.set_synced_font_revision(rev);
                        view.cjk_picker.scanning = false;
                        cx.refresh_windows();
                        cx.notify();
                    });
                })
                .detach();
                cx.notify();
            }))
        })
        .child(if view.cjk_picker.scanning {
            NcSpinner::new().size(14.).into_any_element()
        } else {
            Icon::new(IconName::RefreshCw)
                .size(px(14.))
                .into_any_element()
        });
    let controls = div()
        .w(px(288.))
        .flex_shrink_0()
        .flex()
        .gap(px(8.))
        .items_center()
        .child(
            div()
                .min_w_0()
                .flex_1()
                .when(!text.trim().is_empty(), |el| {
                    el.font_family(text.trim().to_owned())
                })
                .child(combo),
        )
        .child(refresh);
    let mut row = div()
        .w_full()
        .py(px(12.))
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(16.))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(px(14.))
                                .line_height(px(20.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(tokens.foreground)
                                .child(m.text("settings.terminal.font.cjk")),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .text_color(tokens.muted_foreground)
                                .child(m.text("settings.terminal.font.cjk.desc")),
                        ),
                )
                .child(controls),
        );
    let family = text.trim();
    if !family.is_empty() {
        let family_lower = family.to_ascii_lowercase();
        let present = snapshot.as_ref().map_or_else(
            || {
                view.installed_font_families
                    .iter()
                    .any(|f| f.eq_ignore_ascii_case(family))
            },
            |s| s.families_lower.contains(&family_lower),
        );
        let recommended = RECOMMENDED_CJK_FONT_FAMILIES
            .iter()
            .any(|f| f.eq_ignore_ascii_case(family));
        let mut preview = div()
            .id("term-cjk-preview")
            .debug_selector(|| "term-cjk-preview".into())
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .font_family(family.to_owned())
                    .py(px(8.))
                    .text_size(px(16.))
                    .line_height(px(28.))
                    .text_color(tokens.foreground)
                    .child("你好 │ ABC  │ 123\n123  │ 测试 │ ABC"),
            );
        if !present || !recommended {
            let (id, key, color) = if present {
                (
                    "term-cjk-alignment",
                    "settings.terminal.font.cjk.alignmentWarning",
                    if tokens.resolved_mode == crate::theme::ResolvedThemeMode::Dark {
                        rgb(0xfbbf24).into()
                    } else {
                        rgb(0xd97706).into()
                    },
                )
            } else {
                (
                    "term-cjk-missing",
                    "settings.terminal.font.cjk.unavailableWarning",
                    tokens.muted_foreground,
                )
            };
            preview = preview.child(
                div()
                    .id(id)
                    .debug_selector(move || id.to_string())
                    .text_size(px(12.))
                    .text_color(color)
                    .child(m.text(key)),
            );
        }
        row = row.child(preview);
    }
    row.into_any_element()
}
