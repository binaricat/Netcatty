use super::*;
use crate::chrome::settings::sidebar_search::SearchTarget as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use netcatty_transport::ai::safety::is_safe_regex;
use netcatty_ui::i18n::Messages;

pub(in crate::chrome::settings) struct Editor {
    expected: Vec<String>,
    rows: Vec<Row>,
}
struct Row {
    input: Entity<InputState>,
    saved: Option<String>,
    error: Option<RuleError>,
    _watch: Subscription,
}

enum RuleError {
    Pattern(&'static str),
    Save(String),
}

impl RuleError {
    fn label(&self, messages: Messages) -> String {
        match self {
            Self::Pattern(key) => messages.text(key).to_owned(),
            Self::Save(error) => error.clone(),
        }
    }
}

fn validate(pattern: &str) -> Option<RuleError> {
    // The built-in lookahead is implemented by a dedicated matcher in transport.
    if pattern.is_empty() || netcatty_transport::ai::safety::COMMON_PATTERNS[0] == pattern {
        return None;
    }
    if !is_safe_regex(pattern) {
        return Some(RuleError::Pattern("ai.safety.blocklist.nested"));
    }
    regex::RegexBuilder::new(pattern)
        .case_insensitive(true)
        .build()
        .err()
        .map(|e| RuleError::Pattern(if e.to_string().contains("unclosed character class") {
            "ai.safety.blocklist.unclosedClass"
        } else {
            "settings.terminal.keywordHighlight.invalidPattern"
        }))
}

impl SettingsWindowView {
    pub(in crate::chrome::settings) fn load_blocklist(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let expected = self
            .settings_runtime
            .as_ref()
            .map(|r| r.settings().ai.command_blocklist.clone())
            .unwrap_or_default();
        if self.settings_runtime.is_some() {
            self.state.ai_command_blocklist = if expected.is_empty() {
                official_default_command_blocklist()
            } else {
                crate::chrome::settings::migrate_legacy_command_blocklist(&expected)
            };
        }
        let rows = self
            .state
            .ai_command_blocklist
            .iter()
            .map(|s| Self::rule_row(Some(s.clone()), w, cx))
            .collect();
        self.blocklist = Some(Editor { expected, rows });
    }
    fn rule_row(saved: Option<String>, w: &mut Window, cx: &mut Context<Self>) -> Row {
        let hint = Messages::current(cx).text("ai.safety.blocklist.placeholder");
        let input = cx.new(|cx| {
            let mut field = InputState::new(w, cx).placeholder(hint);
            field.set_value(saved.clone().unwrap_or_default(), w, cx);
            field
        });
        let error = saved.as_deref().and_then(validate);
        let watch = cx.subscribe_in(&input, w, |this, input, event, _, cx| {
            if !matches!(event, InputEvent::Change) {
                return;
            }
            let Some(editor) = this.blocklist.as_mut() else {
                return;
            };
            let Some(index) = editor.rows.iter().position(|r| r.input == *input) else {
                return;
            };
            let value = input.read(cx).value().to_string();
            let row = &mut editor.rows[index];
            row.error = validate(&value);
            if row.error.is_none() && !value.trim().is_empty() && row.saved.as_ref() != Some(&value)
            {
                let old = row.saved.replace(value);
                let next = editor.rows.iter().filter_map(|r| r.saved.clone()).collect();
                if let Err(error) = this.save_rules(next) {
                    let row = &mut this.blocklist.as_mut().unwrap().rows[index];
                    row.saved = old;
                    row.error = Some(RuleError::Save(error));
                }
            }
            cx.notify();
        });
        Row {
            input,
            saved,
            error,
            _watch: watch,
        }
    }
    fn save_rules(&mut self, next: Vec<String>) -> Result<(), String> {
        let editor = self.blocklist.as_mut().unwrap();
        if let Some(runtime) = self.settings_runtime.as_mut() {
            runtime
                .replace_ai_rules(&editor.expected, &next)
                .map_err(|e| e.to_string())?;
        }
        editor.expected = next.clone();
        self.state.ai_command_blocklist = next;
        Ok(())
    }
    fn remove_rule(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.blocklist.as_mut() else {
            return;
        };
        if index >= editor.rows.len() {
            return;
        }
        if editor.rows[index].saved.is_none() {
            editor.rows.remove(index);
        } else {
            let next: Vec<_> = editor
                .rows
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != index)
                .filter_map(|(_, r)| r.saved.clone())
                .collect();
            if next.is_empty() {
                self.reset_rules(w, cx);
                return;
            }
            match self.save_rules(next) {
                Ok(()) => {
                    self.blocklist.as_mut().unwrap().rows.remove(index);
                }
                Err(e) => {
                    crate::chrome::overlays::toast_error(e, None);
                }
            }
        }
        cx.notify();
    }
    fn reset_rules(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        match self.save_rules(official_default_command_blocklist()) {
            Ok(()) => self.load_blocklist(w, cx),
            Err(e) => {
                crate::chrome::overlays::toast_error(e, None);
            }
        }
        cx.notify();
    }
}

pub(super) fn render(
    view: &SettingsWindowView,
    w: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let labels = Messages::current(cx);
    let mono = if cfg!(target_os = "macos") { "Menlo" } else { MONO_FONT_FAMILY };
    let rows = view
        .blocklist
        .iter()
        .flat_map(|e| e.rows.iter())
        .enumerate()
        .map(|(idx, row)| {
            let input = row.input.clone();
            let focused = input.read(cx).focus_handle(cx).is_focused(w);
            let color = if row.error.is_some() {
                tokens.destructive
            } else if focused {
                ui.ring
            } else {
                ui.input
            };
            let field = div()
                .id(("ai-rule", idx))
                .debug_selector(move || format!("ai-rule-{idx}"))
                .flex_1()
                .min_w_0()
                .h(px(32.))
                .rounded(px(8.))
                .px(px(12.))
                .border_1()
                .border_color(color)
                .bg(ui.background)
                .font_family(mono)
                .flex()
                .items_center()
                .child(
                    Input::new(&input)
                        .appearance(false)
                        .p_0()
                        .font_family(mono)
                        .text_size(px(12.)),
                );
            let remove = div()
                .id(("ai-blocklist-rm", idx))
                .role(Role::Button)
                .aria_label(labels.text("common.delete"))
                .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(labels.text("common.delete")).build(w, cx))
                .debug_selector(move || format!("ai-blocklist-rm-{idx}"))
                .cursor_pointer()
                .size(px(22.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .text_color(tokens.muted_foreground)
                .hover(move |s| {
                    s.text_color(tokens.destructive)
                        .bg(tokens.destructive.alpha(0.1))
                })
                .on_click(cx.listener(move |v, _, w, cx| v.remove_rule(idx, w, cx)))
                .child(Icon::new(IconName::X).size(px(14.)));
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(field)
                        .child(remove),
                )
                .when_some(row.error.as_ref(), |s, error| {
                    s.child(
                        div()
                            .debug_selector(move || format!("ai-rule-error-{idx}"))
                            .pl(px(4.))
                            .text_size(px(11.))
                            .line_height(px(16.5))
                            .text_color(tokens.destructive)
                            .child(error.label(labels)),
                    )
                })
        })
        .collect::<Vec<_>>();
    let header = div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(labels.text("ai.safety.blocklist")),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .text_color(tokens.muted_foreground)
                        .child(labels.text("ai.safety.blocklist.description")),
                ),
        )
        .child(
            NcButton::new("ai-blocklist-reset", &ui)
                .size(NcButtonSize::Sm)
                .font_size(px(12.))
                .variant(NcButtonVariant::Ghost)
                .label(labels.text("ai.safety.blocklist.reset"))
                .on_click(cx.listener(|v, _, w, cx| v.reset_rules(w, cx))),
        );
    let add = NcButton::new("ai-blocklist-add", &ui)
        .variant(NcButtonVariant::Outline)
        .size(NcButtonSize::Sm)
        .font_size(px(12.))
        .icon(IconName::Plus)
        .icon_size(px(14.))
        .label(labels.text("ai.safety.blocklist.add"))
        .on_click(cx.listener(|v, _, w, cx| {
            if let Some(editor) = v.blocklist.as_mut() {
                editor.rows.push(SettingsWindowView::rule_row(None, w, cx));
                cx.notify();
            }
        }));
    let content = div()
        .w_full()
        .py(px(16.))
        .flex()
        .flex_col()
        .gap(px(12.))
        .items_start()
        .child(header)
        .child(div().w_full().flex().flex_col().gap(px(6.)).children(rows))
        .child(add);
    setting_card(&tokens, vec![content.into_any_element()]).at_setting(
        "ai-safety-blocklist",
        view,
        cx,
    )
}

#[cfg(test)]
impl SettingsWindowView {
    pub(crate) fn capture_safety(&mut self, name: &str, w: &mut Window, cx: &mut Context<Self>) {
        self.load_blocklist(w, cx);
        if name == "safety-invalid" {
            let field = self.blocklist.as_ref().unwrap().rows[0].input.clone();
            field.update(cx, |f, cx| {
                f.set_value("[", w, cx);
                cx.emit(InputEvent::Change);
            });
            field.read(cx).focus_handle(cx).focus(w, cx);
        }
        self.settings_focus.scroll.set_offset(point(
            px(0.),
            px(match name {
                "safety" => 0.,
                "safety-end" => -9999.,
                _ => -413.,
            }),
        ));
    }
}
