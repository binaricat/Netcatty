use super::*;
use crate::chrome::settings::sidebar_search::SearchTarget as _;
use gpui_kit::component::input::{InputEvent, InputState, Textarea, TextareaState};
use netcatty_settings_core::official_default_keyword_highlight_rules as defaults;
use netcatty_ui::i18n::Messages;

pub(in crate::chrome::settings) struct Editor {
    id: Option<String>,
    label: Entity<InputState>,
    color: Entity<InputState>,
    patterns: Entity<TextareaState>,
    error: bool,
    _watch: [Subscription; 3],
}

fn open(
    v: &mut SettingsWindowView,
    index: Option<usize>,
    w: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    let m = Messages::current(cx);
    let rule = index.and_then(|i| v.state.terminal_keyword_rules.get(i));
    let mut input = |value: String, placeholder: &'static str| {
        cx.new(|cx| {
            let mut field = InputState::new(w, cx).placeholder(placeholder);
            field.set_value(value, w, cx);
            field
        })
    };
    let label = input(
        rule.map(|r| r.label.clone()).unwrap_or_default(),
        m.text("settings.terminal.keywordHighlight.labelPlaceholder"),
    );
    let color = input(
        rule.map(|r| r.color.clone())
            .unwrap_or_else(|| "#F87171".into()),
        "#F87171",
    );
    let patterns = cx.new(|cx| {
        TextareaState::new(w, cx)
            .rows(4)
            .soft_wrap(true)
            .placeholder(m.text("settings.terminal.keywordHighlight.patternPlaceholder"))
            .default_value(rule.map(|r| r.patterns.join("\n")).unwrap_or_default())
    });
    let watch = |_: &mut SettingsWindowView,
                 _: Entity<InputState>,
                 event: &InputEvent,
                 cx: &mut Context<SettingsWindowView>| {
        if matches!(event, InputEvent::Change) {
            cx.notify();
        }
    };
    let subscriptions = [
        cx.subscribe(&label, watch),
        cx.subscribe(&color, watch),
        cx.subscribe(&patterns, |v, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                if let Some(e) = &mut v.state.keyword_editor {
                    e.error = false;
                }
                cx.notify();
            }
        }),
    ];
    label.focus_handle(cx).focus(w, cx);
    v.state.keyword_editor = Some(Editor {
        id: rule.map(|r| r.id.clone()),
        label,
        color,
        patterns,
        error: false,
        _watch: subscriptions,
    });
    cx.notify();
}

fn submit(v: &mut SettingsWindowView, cx: &mut Context<SettingsWindowView>) {
    let Some(e) = v.state.keyword_editor.as_mut() else {
        return;
    };
    let label = e.label.read(cx).value().trim().to_owned();
    let color = e.color.read(cx).value().trim().to_owned();
    let patterns: Vec<_> = e
        .patterns
        .read(cx)
        .value()
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    if label.is_empty() || patterns.is_empty() || !valid_color(&color) {
        return;
    }
    if patterns.iter().any(|p| fancy_regex::Regex::new(p).is_err()) {
        e.error = true;
        cx.notify();
        return;
    }
    let rules = &mut v.state.terminal_keyword_rules;
    if let Some(id) = &e.id {
        let Some(rule) = rules.iter_mut().find(|r| r.id == *id) else {
            return;
        };
        // Saving the editor freezes a built-in's patterns across upgrades.
        // Changing the inline swatch alone leaves the rule eligible for updates.
        if defaults().iter().any(|r| r.id == *id) {
            rule.customized = Some(true);
        }
        rule.label = label;
        rule.patterns = patterns;
        rule.color = color;
    } else {
        rules.push(KeywordHighlightRule {
            id: uuid::Uuid::new_v4().to_string(),
            label,
            patterns,
            color,
            enabled: true,
            customized: None,
        });
    }
    v.state.keyword_editor = None;
    v.persist_settings(cx);
    cx.notify();
}

fn valid_color(value: &str) -> bool {
    value
        .strip_prefix('#')
        .is_some_and(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
}

pub(super) fn card(
    v: &SettingsWindowView,
    t: &NetcattyTokens,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> NcSettingCard {
    let m = Messages::current(cx);
    let ui = to_ui_tokens(t);
    let active = v.state.terminal_keyword_highlight_enabled;
    let mut rows = vec![setting_row(
        t,
        m.text("settings.terminal.keywordHighlight.title"),
        None,
        render_toggle(
            "term-kw-enabled",
            t,
            active,
            |v, _, cx| {
                v.state.terminal_keyword_highlight_enabled =
                    !v.state.terminal_keyword_highlight_enabled;
                v.persist_settings(cx);
                cx.notify();
            },
            cx,
        ),
    )
    .at_setting("terminal-keyword-highlight", v, cx)];
    if !active {
        return setting_card(t, rows);
    }
    let builtin = defaults();
    for (i, rule) in v.state.terminal_keyword_rules.iter().enumerate() {
        let def = builtin.iter().find(|r| r.id == rule.id);
        let color = parse_hex_or_hsl_to_token(&rule.color)
            .map(|tok| hsl_from_token(&tok))
            .unwrap_or(t.primary);
        let mut row = div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(8.))
            .py(px(4.))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_size(px(14.))
                    .text_color(color)
                    .when(!rule.enabled, |el| {
                        el.text_color(t.muted_foreground).line_through()
                    })
                    .child(rule.label.clone()),
            )
            .child(
                NcButton::new(SharedString::from(format!("term-kw-edit-{i}")), &ui)
                    .variant(NcButtonVariant::Ghost)
                    .size(NcButtonSize::IconXs)
                    .icon(IconName::Pencil)
                    .accessibility_label(m.text("common.edit"))
                    .on_click(cx.listener(move |v, _, w, cx| open(v, Some(i), w, cx))),
            );
        if def.is_none() || rule.customized == Some(true) {
            let reset = def.cloned();
            let (action, icon, label) = if reset.is_some() {
                (
                    "restore",
                    IconName::RotateCcw,
                    "settings.terminal.keywordHighlight.resetBuiltIn",
                )
            } else {
                ("rm", IconName::Trash, "common.delete")
            };
            row = row.child(
                NcButton::new(SharedString::from(format!("term-kw-{action}-{i}")), &ui)
                    .variant(NcButtonVariant::Ghost)
                    .size(NcButtonSize::IconXs)
                    .icon(icon)
                    .accessibility_label(m.text(label))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        let rules = &mut v.state.terminal_keyword_rules;
                        let Some(r) = rules.get_mut(i) else { return };
                        if let Some(def) = &reset {
                            r.label.clone_from(&def.label);
                            r.patterns.clone_from(&def.patterns);
                            r.customized = Some(false);
                        } else {
                            rules.remove(i);
                        }
                        v.persist_settings(cx);
                        cx.notify();
                    })),
            );
        }
        let switch_focus = window
            .use_keyed_state(
                SharedString::from(format!("settings-kw-switch-{}", rule.id)),
                cx,
                |_, cx| cx.focus_handle().tab_stop(true),
            )
            .read(cx)
            .clone();
        let status = m.text(if rule.enabled {
            "common.enabled"
        } else {
            "common.disabled"
        });
        let settings = cx.weak_entity();
        let id = rule.id.clone();
        let swatch = netcatty_terminal::chrome::render_keyword_color_picker(
            format!("settings-kw-color-{id}").into(),
            color,
            rule.label.clone(),
            move |hex, _, cx| {
                let _ = settings.update(cx, |view, cx| {
                    let rules = &mut view.state.terminal_keyword_rules;
                    let Some(rule) = rules.iter_mut().find(|r| r.id == id) else {
                        return;
                    };
                    rule.color = hex;
                    view.persist_settings(cx);
                    cx.notify();
                });
            },
            window,
            cx,
        );
        rows.push(
            row.child(
                div()
                    .debug_selector(|| format!("term-kw-swatch-{i}"))
                    .child(swatch),
            )
            .child(
                render_toggle(
                    SharedString::from(format!("term-kw-toggle-{i}")),
                    t,
                    rule.enabled,
                    move |v, _, cx| {
                        if let Some(rule) = v.state.terminal_keyword_rules.get_mut(i) {
                            rule.enabled = !rule.enabled;
                            v.persist_settings(cx);
                            cx.notify();
                        }
                    },
                    cx,
                )
                .labelled_focus(switch_focus, format!("{}, {status}", rule.label)),
            )
            .into_any_element(),
        );
    }
    rows.push(
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                NcButton::new("term-kw-add-btn", &ui)
                    .variant(NcButtonVariant::Ghost)
                    .size(NcButtonSize::Sm)
                    .icon(IconName::Plus)
                    .label(m.text("settings.terminal.keywordHighlight.addCustom"))
                    .on_click(cx.listener(|v, _, w, cx| open(v, None, w, cx))),
            )
            .child(
                NcButton::new("term-kw-reset", &ui)
                    .variant(NcButtonVariant::Ghost)
                    .size(NcButtonSize::Sm)
                    .icon(IconName::RotateCcw)
                    .label(m.text("settings.terminal.keywordHighlight.resetDefaults"))
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.state.terminal_keyword_rules =
                            reset_builtin_keyword_highlight_rules(&v.state.terminal_keyword_rules);
                        v.persist_settings(cx);
                        cx.notify();
                    })),
            )
            .into_any_element(),
    );
    setting_card(t, rows)
}

pub(in crate::chrome::settings) fn dialog(
    v: &SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) -> Option<AnyElement> {
    let e = v.state.keyword_editor.as_ref()?;
    let t = v.tokens(cx);
    let ui = to_ui_tokens(&t);
    let m = Messages::current(cx);
    let title = match &e.id {
        None => "settings.terminal.keywordHighlight.addCustom",
        Some(id) if defaults().iter().any(|r| r.id == *id) => {
            "settings.terminal.keywordHighlight.editBuiltIn"
        }
        _ => "settings.terminal.keywordHighlight.editCustom",
    };
    let entity = cx.entity();
    let colors = KEYWORD_HIGHLIGHT_SWATCHES.iter().map(|&(name, hex)| {
        let color = parse_hex_or_hsl_to_token(hex)
            .map(|tok| hsl_from_token(&tok))
            .unwrap_or(t.primary);
        div()
            .id(SharedString::from(format!("term-kw-color-{name}")))
            .size(px(18.))
            .bg(color)
            .rounded(px(4.))
            .cursor_pointer()
            .on_click(cx.listener(move |v, _, w, cx| {
                if let Some(e) = &v.state.keyword_editor {
                    e.color.update(cx, |input, cx| input.set_value(hex, w, cx));
                    cx.notify();
                }
            }))
    });
    let color = e.color.read(cx).value();
    let name = e.label.read(cx).value();
    let ready = valid_color(color.trim())
        && !name.trim().is_empty()
        && !e.patterns.read(cx).value().trim().is_empty();
    let footer = div()
        .flex()
        .justify_end()
        .gap(px(8.))
        .child(
            NcButton::new("term-kw-cancel", &ui)
                .variant(NcButtonVariant::Outline)
                .label(m.text("common.cancel"))
                .on_click(cx.listener(|v, _, _, cx| {
                    v.state.keyword_editor = None;
                    cx.notify();
                })),
        )
        .child(
            NcButton::new("term-kw-save", &ui)
                .disabled(!ready)
                .label(m.text(if e.id.is_some() {
                    "common.save"
                } else {
                    "common.add"
                }))
                .on_click(cx.listener(|v, _, _, cx| submit(v, cx))),
        );
    Some(
        NcDialog::new("term-kw-editor", m.text(title), &ui)
            .shadcn_layout()
            .width(440.)
            .title_font_size(18.)
            .close_button(16., 16., 24.)
            .on_dismiss(move |_, cx| {
                entity.update(cx, |v, cx| {
                    v.state.keyword_editor = None;
                    cx.notify();
                })
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .text_size(px(13.))
                    .child(m.text("settings.terminal.keywordHighlight.labelField"))
                    .child(
                        div()
                            .flex()
                            .gap(px(6.))
                            .child(
                                div()
                                    .debug_selector(|| "term-kw-label".into())
                                    .flex_1()
                                    .min_w_0()
                                    .child(NcInput::new(&e.label, &ui)),
                            )
                            .child(
                                div()
                                    .debug_selector(|| "term-kw-color".into())
                                    .w(px(110.))
                                    .child(NcInput::new(&e.color, &ui)),
                            ),
                    )
                    .child(div().flex().gap(px(6.)).children(colors))
                    .child(m.text("settings.terminal.keywordHighlight.patternField"))
                    .child(
                        div()
                            .debug_selector(|| "term-kw-patterns".into())
                            .child(Textarea::new(&e.patterns).h(px(100.))),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(t.muted_foreground)
                            .child(m.text("settings.terminal.keywordHighlight.patternHint")),
                    )
                    .when(ready && !e.error, |d| {
                        let color = parse_hex_or_hsl_to_token(color.trim())
                            .map(|tok| hsl_from_token(&tok))
                            .unwrap_or(t.primary);
                        d.child(
                            div()
                                .debug_selector(|| "term-kw-preview".into())
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .p(px(8.))
                                .rounded(px(6.))
                                .bg(t.secondary.opacity(0.5))
                                .child(m.text("settings.terminal.keywordHighlight.preview"))
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_color(color)
                                        .child(name.to_string()),
                                ),
                        )
                    })
                    .when(e.error, |d| {
                        d.child(
                            div()
                                .debug_selector(|| "term-kw-invalid".into())
                                .text_color(t.destructive)
                                .child(m.text("settings.terminal.keywordHighlight.invalidPattern")),
                        )
                    }),
            )
            .footer(footer)
            .into_any_element(),
    )
}
