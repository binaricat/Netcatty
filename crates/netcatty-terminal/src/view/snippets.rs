use super::*;
use crate::{
    ComposeSnippet, ComposeState,
    compose_snippets::{Library, RunOptions, Values},
    themes::TerminalChromeColors,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, input::Input};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{AnyElement, App, BoxShadow, FontWeight, StatefulInteractiveElement, hsla, point};
use netcatty_domain::snippet_parameters::Template;
use netcatty_ui::i18n::Messages;
use netcatty_ui::overlay::window_dialog_overlay;
use netcatty_ui::tokens::{MONO_FONT_FAMILY, RADIUS_LG, RADIUS_MD};
use std::time::Duration;

pub(super) enum SnippetAction {
    Insert,
    Shortcut,
    Completion { line: String, label: String, attempt: u64, version: u64 },
    Focused { attempt: u64, sensitive: bool },
    Workspace(Vec<Entity<TerminalSessionEntity>>),
}

pub(super) struct ParameterForm {
    snippet: ComposeSnippet,
    template: Template,
    options: RunOptions,
    action: SnippetAction,
    blur_on_cancel: bool,
    inputs: Vec<Entity<InputState>>,
    _listeners: Vec<Subscription>,
    _key_capture: Subscription,
}
impl ParameterForm {
    fn values(&self, cx: &App) -> Values {
        self.template
            .parameters
            .iter()
            .zip(&self.inputs)
            .map(|(def, input)| (def.name.clone(), input.read(cx).value().to_string()))
            .collect()
    }
}
impl TerminalView {
    pub(super) fn snippet_for_shortcut(&self, chord: &gpui_kit::Keystroke, cx: &App) -> Option<String> {
        if self.session.read(cx).status != crate::SessionStatus::Connected {
            return None;
        }
        use netcatty_ui::prelude::NcHotkeyScheme;
        let mac = match cx.try_global::<crate::input::font_zoom::Bindings>().map(|bindings| bindings.menu_scheme) {
            Some(NcHotkeyScheme::Mac) => true,
            Some(NcHotkeyScheme::Pc) => false,
            Some(NcHotkeyScheme::Disabled) | None => cfg!(target_os = "macos"),
        };
        cx.try_global::<Library>()?.snippet_id_for_shortcut(chord, mac).map(str::to_owned)
    }

    pub(super) fn activate_snippet_shortcut(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.activate_snippet(id, true, window, cx);
        if let Some(form) = self.snippet_form.as_mut().filter(|form| form.snippet.id == id) {
            form.blur_on_cancel = true;
        }
    }

    pub(super) fn observe_snippets(
        session: &Entity<TerminalSessionEntity>,
        cx: &mut Context<Self>,
    ) {
        let update = |session: &Entity<TerminalSessionEntity>, cx: &mut Context<Self>| {
            session.update(cx, |s, cx| {
                if let Some(lib) = cx.try_global::<Library>() {
                    lib.populate(&mut s.compose);
                    cx.notify();
                }
            });
        };
        update(session, cx);
        cx.observe_global::<Library>(move |this, cx| update(&this.session, cx))
            .detach();
    }
    pub(super) fn seed_snippets(&mut self, cx: &mut Context<Self>) {
        if self.snippet_seed_pending
            || !self.session.read(cx).compose.open
            || !cx.try_global::<Library>().is_some_and(|g| g.pins.is_none())
        {
            return;
        }
        self.snippet_seed_pending = true;
        let delay = cx.global::<Library>().snippets.is_empty();
        cx.spawn(async move |this, cx| {
            if delay {
                cx.background_executor()
                    .timer(Duration::from_millis(300))
                    .await;
            }
            let _ = this.update(cx, |v, cx| {
                v.snippet_seed_pending = false;
                if v.session.read(cx).compose.open {
                    if let Err(e) = cx.global_mut::<Library>().seed() {
                        v.snippet_seed_pending = true;
                        v.snippet_error(e, cx);
                    }
                }
            });
        })
        .detach();
    }
    fn snippet_error(&self, error: String, cx: &mut Context<Self>) {
        self.session.update(cx, |s, cx| {
            s.compose.context_notice = Some(error);
            cx.notify();
        });
    }
    pub(super) fn change_snippet_pins(
        &mut self,
        f: impl FnOnce(&mut ComposeState),
        cx: &mut Context<Self>,
    ) {
        if cx.has_global::<Library>() {
            let mut state = ComposeState::default();
            cx.global::<Library>().populate(&mut state);
            f(&mut state);
            if let Err(e) = cx
                .global_mut::<Library>()
                .store_pins(state.effective_pinned_ids())
            {
                self.snippet_error(e, cx);
            }
        } else {
            self.session.update(cx, |s, cx| {
                f(&mut s.compose);
                cx.notify()
            });
        }
    }
    pub(super) fn activate_snippet(
        &mut self,
        id: &str,
        send: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let compose=&self.session.read(cx).compose;
        let Some(snippet)=compose.available_snippets.iter().find(|s|s.id==id).cloned().or_else(||compose.resolved_pinned_snippets().into_iter().find(|s|s.id==id)) else {
            return;
        };
        let lib = cx.try_global::<Library>();
        if send
            && lib
                .and_then(|g| g.options.get(id))
                .is_some_and(|o| o.automation)
        {
            if let Some(run) = self.callbacks.run_automation.clone() {
                let sid = self.session.read(cx).session_id.clone();
                if let Err(e) = run(&sid, id, cx) {
                    self.snippet_error(e, cx);
                }
            }
            return;
        }
        let action = if send { SnippetAction::Shortcut } else { SnippetAction::Insert };
        self.prepare_snippet(snippet, action, window, cx);
    }

    /// A row click belongs to this pane, even when broadcast is enabled.
    pub fn send_focused_command(&mut self, snippet: ComposeSnippet, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        let action = SnippetAction::Focused {
            attempt: session.connection_attempt,
            sensitive: session.engine.is_sensitive_input(),
        };
        self.prepare_snippet(snippet, action, window, cx);
    }

    /// Resolve the template once, then deliver the result to the selected live panes.
    pub fn send_library_command(&mut self, snippet: ComposeSnippet, recipients: Vec<Entity<TerminalSessionEntity>>, window: &mut Window, cx: &mut Context<Self>) {
        self.prepare_snippet(snippet, SnippetAction::Workspace(recipients), window, cx);
    }

    pub(super) fn prepare_snippet(&mut self, snippet: ComposeSnippet, action: SnippetAction, window: &mut Window, cx: &mut Context<Self>) {
        let id = snippet.id.as_str();
        let lib = cx.try_global::<Library>();
        // Keep execution flags tied to the same revision as the visible
        // command. A catalog refresh during parameter entry must not turn
        // a type-only snippet into an automatic submit.
        let options = lib.and_then(|g| g.options.get(id)).cloned().unwrap_or_default();
        let template = Template::parse(&snippet.command);
        if template.parameters.is_empty() {
            self.apply_snippet(options, snippet.command, action, window, cx);
            return;
        }
        let cached = lib
            .and_then(|g| g.variables.get(id))
            .cloned()
            .unwrap_or_default();
        let messages = Messages::current(cx);
        let mut inputs = Vec::new();
        let mut listeners = Vec::new();
        for p in &template.parameters {
            let initial = cached
                .get(&p.name)
                .or(p.default.as_ref())
                .cloned()
                .unwrap_or_default();
            let placeholder = p
                .default
                .as_ref()
                .map(|v| messages.format("snippets.variables.placeholderDefault", &[("value", v)]))
                .unwrap_or_else(|| messages.text("snippets.variables.placeholder").into());
            let input = cx.new(|cx| {
                let mut s = InputState::new(window, cx).placeholder(placeholder);
                s.set_value(initial, window, cx);
                s
            });
            listeners.push(cx.subscribe(&input, |_, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify()
                }
            }));
            inputs.push(input);
        }
        inputs[0].read(cx).focus_handle(cx).focus(window, cx);
        let owner = cx.weak_entity();
        let key_capture = cx.intercept_keystrokes(move |event, window, cx| {
            let key = &event.keystroke;
            let cancel = key.key == "escape";
            let confirm = key.key == "enter" && !key.modifiers.shift;
            if !cancel && !confirm {
                return;
            }
            let Some(view) = owner.upgrade() else { return };
            let Some(form) = view.read(cx).snippet_form.as_ref() else { return };
            let input = form.inputs.iter().map(|input| input.read(cx))
                .find(|input| input.focus_handle(cx).is_focused(window));
            if !input.is_some_and(|input| cancel || !input.is_composing()) {
                return;
            }
            view.update(cx, |view, cx| {
                if cancel {
                    view.cancel_snippet(window, cx);
                } else {
                    view.confirm_snippet(window, cx);
                }
            });
            window.prevent_default();
            cx.stop_propagation();
        });
        self.snippet_form = Some(ParameterForm {
            snippet,
            template,
            options,
            action,
            blur_on_cancel: false,
            inputs,
            _listeners: listeners,
            _key_capture: key_capture,
        });
        cx.notify();
    }
    fn apply_snippet(
        &mut self,
        options: RunOptions,
        command: String,
        action: SnippetAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            SnippetAction::Workspace(recipients) => {
                for session in recipients {
                    session.update(cx, |s, cx| {
                        if s.accepts_script_input() {
                            s.send_library_command(&command, options.clone(), false, cx);
                        }
                    });
                }
            }
            SnippetAction::Focused { attempt, sensitive } => self.session.update(cx, |s, cx| {
                // Parameter entry can outlive the connection or the original prompt.
                if s.connection_attempt == attempt && s.active_prompt.is_none()
                    && s.engine.is_sensitive_input() == sensitive {
                    s.send_library_command(&command, options, false, cx);
                }
            }),
            SnippetAction::Shortcut => self.session.update(cx, |s, cx| {
                s.send_library_command(&command, options, true, cx);
            }),
            SnippetAction::Completion { line, label, attempt, version } => self.session.update(cx, |s, cx| {
                if s.connection_attempt == attempt && s.sink.input_version() == version {
                    s.send_completed_snippet(&line, &label, &command, options, cx);
                }
            }),
            SnippetAction::Insert => {
                if self.session.read(cx).compose.staged_branch.is_some() {
                    return;
                }
                let inp = self.ensure_compose_input(window, cx);
                let current = inp.read(cx).value().to_string();
                let separator = if current.is_empty() || current.ends_with('\n') { "" } else { "\n" };
                let next = format!("{current}{separator}{command}");
                self.session.update(cx, |s, cx| {
                    s.compose.edit_draft(next.clone());
                    cx.notify()
                });
                inp.update(cx, |s, cx| s.set_value(next, window, cx));
                inp.read(cx).focus_handle(cx).focus(window, cx);
                return;
            }
        }
        self.focus_handle.focus(window, cx);
    }
    fn confirm_snippet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.snippet_form.as_ref() else {
            return;
        };
        let values = form.values(cx);
        let (cmd, valid) = form.template.preview(&values);
        if !valid {
            return;
        }
        let id = form.snippet.id.clone();
        let private = match form.action {
            SnippetAction::Focused { sensitive, attempt } => {
                let s = self.session.read(cx);
                sensitive || attempt != s.connection_attempt || !s.accepts_script_input()
            }
            SnippetAction::Completion { attempt, version, .. } => {
                let s = self.session.read(cx);
                attempt != s.connection_attempt || version != s.sink.input_version() || !s.accepts_script_input()
            }
            _ => false,
        };
        if !private && cx.has_global::<Library>() {
            if let Err(e) = cx.global_mut::<Library>().remember(&id, values) {
                self.snippet_error(e, cx);
                return;
            }
        }
        let Some(form) = self.snippet_form.take() else { return };
        self.apply_snippet(form.options, cmd, form.action, window, cx);
        cx.notify();
    }
    pub(super) fn cancel_snippet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.snippet_form.take() else { return };
        if form.blur_on_cancel {
            window.blur(cx);
        } else if matches!(form.action, SnippetAction::Focused { .. } | SnippetAction::Workspace(_) | SnippetAction::Completion { .. }) {
            self.focus_handle.focus(window,cx);
        } else {
            self.ensure_compose_input(window, cx).read(cx).focus_handle(cx).focus(window,cx);
        }
        cx.notify();
    }
    pub(super) fn parameter_dialog(
        &self,
        _colors: &TerminalChromeColors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let form = self.snippet_form.as_ref()?;
        let m = Messages::current(cx);
        let values = form.values(cx);
        let (preview, valid) = form.template.preview(&values);
        let theme = cx.theme().clone();
        let is_dark = theme.is_dark();
        let subtle_hover = if is_dark {
            hsla(0.0, 0.0, 1.0, 0.06)
        } else {
            theme.accent.alpha(0.65)
        };
        let primary_hover = theme.primary.alpha(0.90);
        let scrim_alpha = if is_dark { 0.62 } else { 0.42 };
        let dialog_shadow = vec![
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, if is_dark { 0.50 } else { 0.22 }),
                offset: point(px(0.0), px(20.0)),
                blur_radius: px(40.0),
                spread_radius: px(-12.0),
                inset: false,
            },
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, if is_dark { 0.30 } else { 0.12 }),
                offset: point(px(0.0), px(8.0)),
                blur_radius: px(20.0),
                spread_radius: px(-8.0),
                inset: false,
            },
        ];
        let viewport = window.viewport_size();

        // Span the full dialog width for the scroll viewport and apply 24px horizontal
        // + 6px vertical inset padding inside it so the 4px outer focus ring (3px ring
        // + 1px border) is never clipped on any edge while keeping inputs flush with
        // the dialog's 24px content grid.
        let mut fields_inner = div()
            .w_full()
            .px(px(24.0))
            .py(px(6.0))
            .flex()
            .flex_col()
            .gap(px(12.0));
        for (p, input) in form.template.parameters.iter().zip(&form.inputs) {
            let invalid = values[&p.name].trim().is_empty() && p.default.is_none();
            let field_name = p.name.clone();
            let input_el = Input::new(input)
                .h(px(36.0))
                .px(px(12.0))
                .py(px(0.0))
                .text_size(px(13.0))
                .rounded(px(RADIUS_MD))
                .when(invalid, |el| el.border_color(theme.danger));
            let mut field_group = div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .line_height(px(18.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.foreground)
                        .child(p.name.clone()),
                )
                .child(
                    div()
                        .w_full()
                        .debug_selector(move || format!("quick-variable-{field_name}"))
                        .child(input_el),
                );
            if invalid {
                field_group = field_group.child(
                    div()
                        .text_size(px(12.0))
                        .line_height(px(16.0))
                        .text_color(theme.danger)
                        .child(m.text("snippets.variables.required")),
                );
            }
            fields_inner = fields_inner.child(field_group);
        }
        let fields = div()
            .id("quick-snippet-fields")
            .debug_selector(|| "quick-snippet-fields".into())
            .w_full()
            .max_h(px(300.0))
            .overflow_y_scroll()
            .child(fields_inner);

        let fg = theme.foreground;
        let close_btn = div()
            .id("quick-close")
            .debug_selector(|| "quick-close".into())
            .absolute()
            .top(px(16.0))
            .right(px(16.0))
            .w(px(24.0))
            .h(px(24.0))
            .rounded(px(RADIUS_MD))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .text_color(theme.muted_foreground)
            .hover(move |s| s.bg(subtle_hover).text_color(fg))
            .on_click(cx.listener(|this, _, w, cx| {
                cx.stop_propagation();
                this.cancel_snippet(w, cx);
            }))
            .child(Icon::new(IconName::X).size(px(16.0)));

        let card = div()
            .id("quick-snippet-dialog")
            .debug_selector(|| "quick-snippet-dialog".into())
            .role(gpui_kit::Role::Dialog)
            .aria_label(m.text("snippets.variables.dialogTitle"))
            .relative()
            .w(px(520.0).min((viewport.width - px(32.0)).max(px(1.0))))
            .max_h((viewport.height - px(32.0)).max(px(1.0)))
            .max_w_full()
            .py(px(24.0))
            .rounded(px(RADIUS_LG))
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .text_color(theme.foreground)
            .shadow(dialog_shadow)
            .flex()
            .flex_col()
            .gap(px(14.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(close_btn)
            .child(
                div()
                    .w_full()
                    .pl(px(24.0))
                    .pr(px(48.0))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(18.0))
                            .line_height(px(22.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.foreground)
                            .child(m.text("snippets.variables.dialogTitle")),
                    )
                    .child(
                        div()
                            .text_size(px(14.0))
                            .line_height(px(20.0))
                            .text_color(theme.muted_foreground)
                            .child(m.format(
                                "snippets.variables.dialogDesc",
                                &[("label", &form.snippet.label)],
                            )),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .px(px(24.0))
                    .text_size(px(12.0))
                    .line_height(px(16.0))
                    .text_color(theme.muted_foreground)
                    .child(m.text("snippets.variables.hint")),
            )
            .child(fields)
            .child(
                div()
                    .w_full()
                    .px(px(24.0))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.muted_foreground)
                            .child(m.text("snippets.variables.preview")),
                    )
                    .child(
                        div()
                            .id("quick-preview")
                            .debug_selector(|| "quick-preview".into())
                            .w_full()
                            .max_h(px(128.0))
                            .overflow_y_scroll()
                            .rounded(px(RADIUS_MD))
                            .border_1()
                            .border_color(theme.border.alpha(0.70))
                            .bg(theme.muted.alpha(0.35))
                            .p(px(12.0))
                            .font_family(MONO_FONT_FAMILY)
                            .text_size(px(12.0))
                            .line_height(px(18.0))
                            .text_color(theme.foreground)
                            .child(preview),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .px(px(24.0))
                    .pt(px(2.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_end()
                    .gap(px(8.0))
                    .child(
                        div()
                            .id("quick-cancel")
                            .debug_selector(|| "quick-cancel".into())
                            .h(px(34.0))
                            .px(px(14.0))
                            .rounded(px(RADIUS_MD))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.foreground)
                            .hover(move |s| s.bg(subtle_hover))
                            .on_click(cx.listener(|this, _, w, cx| this.cancel_snippet(w, cx)))
                            .child(m.text("common.cancel")),
                    )
                    .child(
                        div()
                            .id("quick-confirm")
                            .debug_selector(|| "quick-confirm".into())
                            .h(px(34.0))
                            .px(px(16.0))
                            .rounded(px(RADIUS_MD))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .bg(theme.primary)
                            .text_color(theme.primary_foreground)
                            .when(!valid, |d| d.opacity(0.45))
                            .when(valid, |d| {
                                d.cursor_pointer()
                                    .hover(move |s| s.bg(primary_hover))
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.confirm_snippet(w, cx)
                                    }))
                            })
                            .child(m.text("snippets.variables.run")),
                    ),
            );

        let backdrop = div()
            .id("quick-snippet-backdrop")
            .absolute()
            .inset_0()
            .bg(hsla(0.0, 0.0, 0.0, scrim_alpha))
            .flex()
            .items_center()
            .justify_center()
            .px(px(16.0))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, w, cx| {
                    cx.stop_propagation();
                    this.cancel_snippet(w, cx);
                }),
            )
            .child(card);

        Some(window_dialog_overlay(backdrop, window).into_any_element())
    }
}

#[cfg(all(test,feature = "ui-tests"))]
#[path = "snippet_tests.rs"]
mod tests;
