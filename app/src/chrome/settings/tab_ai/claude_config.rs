use super::*;
mod local;
use gpui_kit::component::input::InputEvent;
pub(crate) use local::for_launch;
use local::Saved;
pub(in crate::chrome::settings) struct Editor {
    saved: Saved,
    error: Option<&'static str>,
    watch: Option<Subscription>,
    unread: bool,
}

impl SettingsWindowView {
    fn save_claude(&self, window: WindowId, edited: &str, cx: &App) {
        let Some(root) = self.settings_runtime.as_ref().map(|r| r.root_dir()) else {
            return;
        };
        let mut editor = self.claude_editor.borrow_mut();
        let Some(editor) = editor.as_mut().filter(|editor| !editor.unread) else {
            return;
        };
        let value = |key| UiInputRegistry::value(window, key, cx).trim().to_owned();
        let executable = self
            .state
            .ai_external_agents
            .iter()
            .find(|a| a.managed_key() == "claude")
            .filter(|a| cli_status_found(&a.detected_status))
            .and_then(|a| local::canonical(&a.cli_path))
            .unwrap_or_default();
        // Editing the config directory or JSON must not transfer an existing
        // environment (which can contain a token) to a newly detected binary.
        let keep_binding = edited != ENV && !editor.saved.env.is_empty();
        let mismatch = keep_binding && editor.saved.executable != executable;
        let saved = Saved {
            config: value(CONFIG),
            settings: value(SETTINGS),
            env: value(ENV),
            executable: if keep_binding {
                editor.saved.executable.clone()
            } else {
                executable
            },
            revision: uuid::Uuid::new_v4(),
        };
        editor.error = saved
            .write(local::store(root).as_ref())
            .err()
            .or(mismatch.then_some(local::ERROR));
        editor.saved = saved;
    }
}

use netcatty_ui::i18n::Messages;

const CONFIG: &str = "settings.ai.claude.config";
const SETTINGS: &str = "settings.ai.claude.settings";
const ENV: &str = "settings.ai.claude.env";

#[cfg(test)]
impl SettingsWindowView {
    pub(crate) fn capture_claude(&mut self) {
        self.claude_open.set(Some(true));
    }
}

pub(super) fn render(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let labels = Messages::current(cx);
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let owner = window.window_handle().window_id();
    let mut state = view.claude_editor.borrow_mut();
    let editor = state.get_or_insert_with(|| {
        let result = view
            .settings_runtime
            .as_ref()
            .map(|r| Saved::read(local::store(r.root_dir()).as_ref()))
            .transpose();
        let unread = result.is_err();
        let saved = result.unwrap_or_default().unwrap_or_default();
        let error = if unread {
            Some(local::ERROR)
        } else {
            saved.validate().err()
        };
        Editor {
            saved,
            error,
            watch: None,
            unread,
        }
    });
    let open = view
        .claude_open
        .get()
        .unwrap_or_else(|| editor.saved.active() || editor.unread);
    let mut section = div()
        .flex()
        .flex_col()
        .w_full()
        .border_t_1()
        .border_color(tokens.border)
        .pt(px(12.))
        .gap(px(12.))
        .child(super::agent_fields::disclosure(
            "ai-claude-config-toggle",
            labels.text("ai.claude.configSection"),
            open,
            tokens.muted_foreground,
            |this, next| this.claude_open.set(Some(next)),
            cx,
        ));
    if open && !editor.unread {
        let install = editor.watch.is_none();
        for (key, name, hint) in [
            (CONFIG, "configDir", "ai.claude.configDir.hint"),
            (SETTINGS, "settings", "ai.claude.settings.hint"),
            (ENV, "envVars", "ai.claude.envVars.hint"),
        ] {
            let title = labels.lookup(&format!("ai.claude.{name}")).unwrap_or("");
            let placeholder = labels
                .lookup(&format!("ai.claude.{name}.placeholder"))
                .unwrap_or("");
            let initial = match key {
                CONFIG => &editor.saved.config,
                SETTINGS => &editor.saved.settings,
                _ => &editor.saved.env,
            };
            let control = if key == ENV {
                let field = UiInputRegistry::ensure_textarea(key, initial, placeholder, window, cx);
                if install {
                    editor.watch = Some(cx.subscribe(
                        &field,
                        move |this, _, event: &InputEvent, cx| {
                            if matches!(event, InputEvent::Change) {
                                this.save_claude(owner, ENV, cx);
                                cx.notify();
                            }
                        },
                    ));
                }
                super::agent_fields::environment(key, &field, title, &ui, window, cx)
            } else {
                let field = UiInputRegistry::ensure(key, initial, placeholder, window, cx);
                if install {
                    let view = cx.weak_entity();
                    UiInputRegistry::on_input_change(key, window, cx, move |_, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.save_claude(owner, key, cx);
                            cx.notify();
                        });
                    });
                }
                NcInput::new(&field, &ui)
                    .size(NcInputSize::Compact)
                    .font_size(px(14.))
                    .padding_x(px(2.))
                    .monospace(true)
                    .into_any_element()
            };
            section = section.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .w_full()
                    .child(super::agent_fields::label(
                        key,
                        title,
                        tokens.muted_foreground,
                    ))
                    .child(
                        div()
                            .debug_selector(move || key.to_string())
                            .w_full()
                            .child(control),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .line_height(px(16.))
                            .text_color(tokens.muted_foreground)
                            .when(key == ENV, |d| d.mt(px(6.)))
                            .child(labels.text(hint)),
                    ),
            );
        }
    }
    if let Some(error) = editor.error.filter(|_| open) {
        section = section.child(
            div()
                .text_size(px(11.))
                .line_height(px(16.))
                .text_color(tokens.destructive)
                .child(labels.text(error)),
        );
    }
    section.into_any_element()
}

#[cfg(test)]
mod tests;
