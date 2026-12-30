//! CodeBuddy CLI runs via ACP. SDK-only API key, sandbox and budget options
//! are deliberately not offered here.
use super::*;
use gpui_kit::component::input::InputEvent;
use netcatty_transport::external_agent::CodebuddyOptions;
use netcatty_ui::i18n::Messages;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const SLOT: &str = "configuration-v1";
const NAMESPACE: &str = "managed-codebuddy";
const FIELD: &str = "settings.ai.codebuddy.env";
const STORAGE: &str = "ai.providers.headers.saveError";
const INVALID: &str = "ai.codebuddy.invalid";

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    path: PathBuf,
    network: String,
    draft: String,
    revision: uuid::Uuid,
}
impl Saved {
    fn active(&self) -> bool {
        !self.network.is_empty() || !self.draft.trim().is_empty()
    }
    fn read(root: &Path) -> Result<Self, &'static str> {
        managed_store::open(root, NAMESPACE)
            .get_secret(SLOT)
            .map_err(|_| STORAGE)?
            .map(|s| serde_json::from_str(&s).map_err(|_| STORAGE))
            .transpose()
            .map(Option::unwrap_or_default)
    }
    fn validate(&self) -> Result<CodebuddyOptions, &'static str> {
        CodebuddyOptions::local(&self.path, &self.network, &self.draft)
    }
    fn write(&self, root: &Path) -> Result<(), &'static str> {
        let store = managed_store::open(root, NAMESPACE);
        if !self.active() {
            return store.delete_secret(SLOT).map_err(|_| STORAGE);
        }
        store
            .set_secret(SLOT, &serde_json::to_string(self).map_err(|_| STORAGE)?)
            .map_err(|_| STORAGE)?;
        self.validate().map(|_| ())
    }
}
pub(crate) fn for_launch(
    root: Option<&Path>,
    id: &str,
    command: &str,
    args: &[String],
) -> Result<(Option<CodebuddyOptions>, Option<uuid::Uuid>), &'static str> {
    let Some(root) = root.filter(|_| matches!(id, "discovered_codebuddy" | "codebuddy")) else {
        return Ok(Default::default());
    };
    let saved = Saved::read(root)?;
    if !saved.active() {
        return Ok(Default::default());
    }
    if args != ["--acp"]
        || !Path::new(command).is_absolute()
        || std::fs::canonicalize(command).ok().as_ref() != Some(&saved.path)
    {
        return Err(INVALID);
    }
    Ok((Some(saved.validate()?), Some(saved.revision)))
}

pub(in crate::chrome::settings) struct Editor {
    saved: Saved,
    error: Option<&'static str>,
    open: bool,
    unread: bool,
    watch: Option<Subscription>,
}
impl Editor {
    fn new(view: &SettingsWindowView) -> Self {
        let read = view
            .settings_runtime
            .as_ref()
            .map(|sr| Saved::read(sr.root_dir()))
            .transpose();
        let unread = read.is_err();
        let saved = read.unwrap_or_default().unwrap_or_default();
        let open = unread || saved.active();
        let error = if unread {
            Some(STORAGE)
        } else if open {
            saved.validate().err()
        } else {
            None
        };
        Self {
            saved,
            error,
            open,
            unread,
            watch: None,
        }
    }
}
impl SettingsWindowView {
    fn edit_codebuddy(&self, editing_token: bool, edit: impl FnOnce(&mut Saved)) {
        let mut state = self.codebuddy_editor.borrow_mut();
        let Some(editor) = state.as_mut().filter(|e| !e.unread) else {
            return;
        };
        let Some(root) = self.settings_runtime.as_ref().map(|sr| sr.root_dir()) else {
            return;
        };
        edit(&mut editor.saved);
        editor.saved.revision = uuid::Uuid::new_v4();
        let detected = self
            .state
            .ai_external_agents
            .iter()
            .find(|a| {
                a.managed_key() == "codebuddy"
                    && cli_status_found(&a.detected_status)
                    && Path::new(&a.cli_path).is_absolute()
            })
            .and_then(|a| std::fs::canonicalize(&a.cli_path).ok())
            .filter(|p| p.is_file())
            .unwrap_or_default();
        // Changing a network preference must not grant an already stored
        // credential to a different executable discovered since the edit.
        if editing_token || editor.saved.draft.trim().is_empty() {
            editor.saved.path = detected.clone();
        }
        editor.error = editor.saved.write(root).err().or_else(|| {
            (editor.saved.active() && editor.saved.path != detected).then_some(INVALID)
        });
    }
}

pub(super) fn render(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let mut state = view.codebuddy_editor.borrow_mut();
    let editor = state.get_or_insert_with(|| Editor::new(view));
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let labels = Messages::current(cx);
    let open = editor.open;
    let line = |key| {
        div()
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(tokens.muted_foreground)
            .child(labels.text(key))
    };
    let hint = |key| {
        div()
            .text_size(px(11.))
            .line_height(px(16.))
            .text_color(tokens.muted_foreground)
            .child(labels.text(key))
    };
    let mut section = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(12.))
        .border_t_1()
        .border_color(tokens.border)
        .pt(px(12.))
        .child(super::agent_fields::disclosure(
            "ai-codebuddy-config-toggle",
            labels.text("ai.codebuddy.configSection"),
            open,
            tokens.muted_foreground,
            |this, next| {
                if let Some(editor) = this.codebuddy_editor.borrow_mut().as_mut() {
                    editor.open = next;
                }
            },
            cx,
        ));
    if open && !editor.unread {
        let field = UiInputRegistry::ensure_textarea(
            FIELD,
            &editor.saved.draft,
            labels.text("ai.codebuddy.envVars.placeholder"),
            window,
            cx,
        );
        if editor.watch.is_none() {
            editor.watch = Some(cx.subscribe(&field, |this, field, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.edit_codebuddy(true, |s| s.draft = field.read(cx).value().to_string());
                    cx.notify();
                }
            }));
        }
        let options = [
            ("", labels.text("ai.codebuddy.internetEnv.default")),
            ("internal", labels.text("ai.codebuddy.internetEnv.internal")),
            ("ioa", labels.text("ai.codebuddy.internetEnv.ioa")),
        ];
        section = section
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .w_full()
                    .child(line("ai.codebuddy.internetEnv"))
                    .child(render_select_dropdown(
                        "ai-codebuddy-network",
                        view,
                        &tokens,
                        editor.saved.network.clone(),
                        &options,
                        256.,
                        |view, value, _, cx| {
                            view.edit_codebuddy(false, |s| s.network = value.to_string());
                            cx.notify();
                        },
                        cx,
                    ))
                    .child(hint("ai.codebuddy.internetEnv.hint")),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .w_full()
                    .child(super::agent_fields::label(
                        FIELD,
                        labels.text("ai.codebuddy.envVars"),
                        tokens.muted_foreground,
                    ))
                    .child(div().debug_selector(|| FIELD.to_string()).w_full().child(
                        super::agent_fields::environment(
                            FIELD,
                            &field,
                            labels.text("ai.codebuddy.envVars"),
                            &ui,
                            window,
                            cx,
                        ),
                    ))
                    .child(hint("ai.codebuddy.envVars.hint").mt(px(6.))),
            );
    }
    if let Some(key) = editor.error.filter(|_| open) {
        section = section.child(hint(key).text_color(tokens.destructive));
    }
    section.into_any_element()
}
