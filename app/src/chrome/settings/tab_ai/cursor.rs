use super::*;
use netcatty_domain::storage::SecretStore;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const SLOT: &str = "agent-api-key";
const ERR: &str = "ai.providers.headers.saveError";
const MISSING: &str = "ai.cursor.notFoundHint";
const ID: &str = "discovered_cursor";

#[derive(Default, Clone, Serialize, Deserialize, PartialEq)]
struct Credential {
    revision: uuid::Uuid,
    command: PathBuf,
    key: String,
}
fn store(root: &Path) -> Arc<dyn SecretStore> {
    super::managed_store::open(root, "managed-cursor")
}

fn read(root: &Path) -> Result<Credential, &'static str> {
    store(root)
        .get_secret(SLOT)
        .map_err(|_| ERR)?
        .map(|s| serde_json::from_str(&s).map_err(|_| ERR))
        .transpose()
        .map(Option::unwrap_or_default)
}

fn from_env() -> Option<String> {
    if cfg!(any(test, feature = "ui-tests")) {
        return None;
    }
    std::env::var("CURSOR_API_KEY")
        .ok()
        .filter(|s| !s.trim().is_empty())
}

pub(crate) struct Launch {
    pub(crate) command: String,
    pub(crate) key: String,
    pub(crate) revision: Option<uuid::Uuid>,
}

pub(crate) fn for_launch(
    root: Option<&Path>,
    id: &str,
    command: &str,
    args: &[String],
) -> Result<Launch, &'static str> {
    if id != ID || args != ["acp"] {
        return Err(MISSING);
    }
    let credential = read(root.ok_or(ERR)?)?;
    let path = std::fs::canonicalize(command).map_err(|_| MISSING)?;
    if !credential.key.is_empty() {
        if path != credential.command {
            return Err(MISSING);
        }
        return Ok(Launch {
            command: path.to_str().ok_or(MISSING)?.to_owned(),
            key: credential.key,
            revision: Some(credential.revision),
        });
    }
    let dirs = std::env::var_os("PATH").unwrap_or_default();
    let bin = format!("cursor-agent{}", std::env::consts::EXE_SUFFIX);
    if !std::env::split_paths(&dirs)
        .filter(|d| d.is_absolute())
        .any(|d| std::fs::canonicalize(d.join(&bin)).ok().as_ref() == Some(&path))
    {
        return Err(MISSING);
    }
    Ok(Launch {
        command: path.to_str().ok_or(MISSING)?.to_owned(),
        key: from_env().ok_or(MISSING)?,
        revision: None,
    })
}

use gpui_kit::component::input::{InputEvent, InputState};
use netcatty_ui::i18n::Messages;

pub(in crate::chrome::settings) struct Form {
    field: Entity<InputState>,
    _watch: Subscription,
    saved: Credential,
    login: bool,
    executable: Option<String>,
    just_saved: bool,
    unread: bool,
}

impl SettingsWindowView {
    pub(in crate::chrome::settings) fn load_cursor_form(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let saved = self
            .settings_runtime
            .as_ref()
            .map(|r| read(r.root_dir()))
            .unwrap_or(Ok(Credential::default()));
        let unread = saved.is_err();
        let saved = saved.unwrap_or_default();
        let hint = Messages::current(cx).text(if from_env().is_some() && saved.key.is_empty() {
            "ai.cursor.apiKeyPlaceholder.env"
        } else {
            "ai.cursor.apiKeyPlaceholder"
        });
        let field = cx.new(|cx| {
            let mut f = InputState::new(w, cx).masked(true).placeholder(hint);
            f.set_value(saved.key.clone(), w, cx);
            f
        });
        let watch = cx.subscribe(&field, |v, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                if let Some(form) = v.cursor_form.as_mut() {
                    form.just_saved = false;
                }
                cx.notify();
            }
        });
        // Only a local PATH probe may authorize a new credential binding.
        // Never derive it from a synchronized agent row or display label.
        let (executable, login) = self.cursor_probe.clone().unwrap_or_default();
        self.cursor_form = Some(Form {
            field,
            _watch: watch,
            saved,
            unread,
            login,
            executable,
            just_saved: false,
        });
    }

    fn cursor_commit(&mut self, mode: Option<bool>, cx: &mut Context<Self>) -> Result<(), String> {
        let Some(form) = self.cursor_form.as_ref() else {
            return Ok(());
        };
        let Some(agent) = self
            .state
            .ai_external_agents
            .iter_mut()
            .find(|a| a.managed_key() == "cursor")
        else {
            return Ok(());
        };
        let mut row=agent.source.clone().unwrap_or_else(||json!({
            "id":ID,"name":"Cursor","icon":"cursor","sdkBackend":"cursor","enabled":true,"args":[]
        }));
        if row["id"] != ID {
            return Err("Cursor agent identity changed".into());
        }
        let cli = mode.unwrap_or_else(|| {
            row["cursorAuthMode"].as_str().map_or(
                form.login && form.saved.key.is_empty() && from_env().is_none(),
                |m| m == "cli-login",
            )
        });
        let found = form.executable.is_some();
        let path = form.executable.as_deref().unwrap_or("cursor");
        row["cursorAuthMode"] = json!(if cli { "cli-login" } else { "api-key" });
        row["available"] = json!(
            found
                && if cli {
                    form.login
                } else {
                    self.settings_runtime.as_ref().is_some_and(|s| {
                        for_launch(Some(s.root_dir()), ID, path, &["acp".into()]).is_ok()
                    })
                }
        );
        row["command"] = json!(path);
        row["commandSource"] = json!("auto");
        row["cliVersion"] = json!(if found { "Cursor Agent CLI" } else { "" });
        if agent.source.as_ref() != Some(&row) {
            if let Some(sr) = self.settings_runtime.as_mut() {
                row = sr
                    .update_cursor_agent(agent.source.as_ref(), &row)
                    .map_err(|e| e.to_string())?;
                netcatty_domain::FileVaultStore::record_agent_probe(
                    sr.root_dir(), ID, "auto", Some(path).filter(|_| row["available"] == true),
                );
            }
            agent.enabled = row["enabled"] == true;
            agent.cli_path = path.to_string();
            agent.cli_version = row["cliVersion"].as_str().unwrap_or_default().into();
            agent.source = Some(row);
        }
        cx.notify();
        Ok(())
    }

    fn save_cursor(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let Some(root) = self
            .settings_runtime
            .as_ref()
            .map(|r| r.root_dir().to_owned())
        else {
            return Err(ERR.into());
        };
        let Some(form) = self.cursor_form.as_mut() else {
            return Ok(());
        };
        let message = Messages::current(cx).text(ERR);
        let mut next = Credential {
            revision: uuid::Uuid::new_v4(),
            command: form
                .executable
                .as_ref()
                .and_then(|p| std::fs::canonicalize(p).ok())
                .unwrap_or_default(),
            key: form.field.read(cx).value().trim().to_string(),
        };
        if !next.key.is_empty() && next.command.as_os_str().is_empty() {
            return Err(Messages::current(cx)
                .text("ai.cursor.notInstalledHint")
                .into());
        }
        if next.key.is_empty() {
            next = Credential::default();
        }
        if next.key == form.saved.key && next.command == form.saved.command {
            next.revision = form.saved.revision;
        }
        let previous = form.saved.clone();
        if form.unread || read(&root).ok() != Some(previous.clone()) {
            return Err(message.into());
        }
        let write = |value: &Credential| -> Result<(), String> {
            if value.key.is_empty() {
                store(&root).delete_secret(SLOT)
            } else {
                store(&root).set_secret(SLOT, &serde_json::to_string(value).map_err(|_| message)?)
            }
            .map_err(|_| message.to_owned())
        };
        write(&next)?;
        form.saved = next;
        if let Err(error) = self.cursor_commit(Some(false), cx) {
            let form = self.cursor_form.as_mut().unwrap();
            form.saved = previous;
            write(&form.saved)?;
            return Err(error);
        }
        self.cursor_form.as_mut().unwrap().just_saved = true;
        Ok(())
    }
}

pub(super) fn detected(
    view: &mut SettingsWindowView,
    result: Option<(String, String)>,
    login: bool,
    cx: &mut Context<SettingsWindowView>,
) {
    let Some(agent) = view
        .state
        .ai_external_agents
        .iter_mut()
        .find(|a| a.managed_key() == "cursor")
    else {
        return;
    };
    agent.detected_status = result.as_ref().map_or_else(
        || "Not found".into(),
        |(path, _)| format!("Detected · {path}"),
    );
    cx.notify();
    view.cursor_probe = Some((result.as_ref().map(|r| r.0.clone()), login));
    let Some(form) = view.cursor_form.as_mut() else {
        return;
    };
    form.login = login;
    form.executable = result.map(|r| r.0);
    if form.executable.is_none() && agent.source.is_none() {
        return;
    }
    if let Err(error) = view.cursor_commit(None, cx) {
        crate::chrome::overlays::toast_error(error, None);
    }
}

pub(super) fn render(
    view: &SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let Some(form) = &view.cursor_form else {
        return div().into_any_element();
    };
    let Some(agent) = view
        .state
        .ai_external_agents
        .iter()
        .find(|a| a.managed_key() == "cursor")
    else {
        return div().into_any_element();
    };
    let id = agent.id.clone();
    let labels = Messages::current(cx);
    let t = view.tokens(cx);
    let ui = to_ui_tokens(&t);
    let cli = agent
        .source
        .as_ref()
        .is_some_and(|r| r["cursorAuthMode"] == "cli-login");
    let installed = form.executable.is_some();
    let env = from_env().is_some();
    let saved = !form.saved.key.is_empty();
    let detecting = matches!(
        agent.detected_status.as_str(),
        "Detecting..." | "Not checked"
    );
    let check =
        NcButton::new("ai-agent-check-cursor", &ui)
            .variant(NcButtonVariant::Outline)
            .size(NcButtonSize::Sm)
            .disabled(detecting)
            .label(labels.text("ai.cursor.check"))
            .icon(IconName::RefreshCw)
            .icon_size(px(14.))
            .on_click(cx.listener(move |v, _, _, cx| {
                super::probe_agent_command(v, &id, String::new(), 0, cx)
            }));
    let mut modes = div()
        .w_full()
        .h(px(34.))
        .rounded(px(8.))
        .bg(t.muted.alpha(0.36))
        .border_1()
        .border_color(t.border)
        .p(px(2.))
        .flex()
        .items_center();
    for (login, key, id) in [
        (true, "ai.cursor.modeCli", "ai-cursor-cli"),
        (false, "ai.cursor.modeApiKey", "ai-cursor-api"),
    ] {
        modes = modes.child(
            div()
                .id(id)
                .debug_selector(move || id.into())
                .flex_1()
                .h(px(28.))
                .rounded(px(5.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.muted_foreground)
                .when(login == cli, |s| {
                    s.bg(ui.background).text_color(t.foreground).shadow_sm()
                })
                .child(labels.text(key))
                .on_click(cx.listener(move |v, _, w, cx| {
                    if let Some(form) = &v.cursor_form {
                        form.field.update(cx, |f, cx| f.set_masked(true, w, cx));
                    }
                    if let Err(e) = v.cursor_commit(Some(login), cx) {
                        crate::chrome::overlays::toast_error(e, None);
                    }
                })),
        );
    }
    let status = |label, text, ok| {
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_color(t.muted_foreground)
                    .child(labels.text(label)),
            )
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if ok { rgb(0x10b981) } else { rgb(0xf59e0b) })
                    .child(labels.text(text)),
            )
    };
    let mut body = div()
        .debug_selector(|| "ai-agent-card-cursor".into())
        .w_full()
        .flex()
        .flex_col()
        .gap(px(12.))
        .py(px(16.))
        .text_size(px(12.))
        .line_height(px(16.))
        .child(modes)
        .child(
            div()
                .text_size(px(11.))
                .text_color(t.muted_foreground)
                .child(labels.text(if cli {
                    "ai.cursor.modeCliHint"
                } else {
                    "ai.cursor.modeApiKeyHint"
                })),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(status(
                    "ai.cursor.installStatus",
                    if detecting {
                        "ai.cursor.detecting"
                    } else if installed {
                        "ai.cursor.installed"
                    } else {
                        "ai.cursor.notInstalled"
                    },
                    installed,
                ))
                .child(if cli {
                    status(
                        "ai.cursor.cliLoginStatus",
                        if form.login {
                            "ai.cursor.cliLoginOk"
                        } else {
                            "ai.cursor.cliLoginMissing"
                        },
                        form.login,
                    )
                } else {
                    status(
                        "ai.cursor.apiKeyStatus",
                        if saved {
                            "ai.cursor.apiKeyConfigured"
                        } else if env {
                            "ai.cursor.apiKeyFromEnv"
                        } else {
                            "ai.cursor.apiKeyMissing"
                        },
                        saved || env,
                    )
                }),
        );
    let bound = agent
        .source
        .as_ref()
        .is_some_and(|row| row["available"] == true);
    if !installed || if cli { !form.login } else { !bound } {
        body = body.child(div().text_color(rgb(0xf59e0b)).child(labels.text(if cli {
            "ai.cursor.cliLoginHint"
        } else if installed {
            MISSING
        } else {
            "ai.cursor.notInstalledHint"
        })));
    }
    if cli {
        body = body.child(div().flex().justify_end().child(check));
    } else {
        let save = NcButton::new("ai-cursor-save", &ui)
            .variant(NcButtonVariant::Outline)
            .size(NcButtonSize::Sm)
            .disabled(
                form.unread
                    || detecting
                    || (!saved && form.field.read(cx).value().trim().is_empty()),
            )
            .when(form.just_saved, |b| b.icon(IconName::Check))
            .label(labels.text(if form.just_saved {
                "ai.cursor.saved"
            } else {
                "ai.cursor.saveApiKey"
            }))
            .on_click(cx.listener(|v, _, _, cx| {
                if let Err(e) = v.save_cursor(cx) {
                    crate::chrome::overlays::toast_error(e, None);
                }
            }));
        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .text_color(t.muted_foreground)
                        .child(labels.text("ai.cursor.apiKey")),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .debug_selector(|| "ai-cursor-key".into())
                                .min_w_0()
                                .flex_1()
                                .child(
                                    NcInput::new(&form.field, &ui)
                                        .size(NcInputSize::Compact)
                                        .font_size(px(14.))
                                        .padding_x(px(2.))
                                        .mask_toggle(true)
                                        .disabled(form.unread),
                                ),
                        )
                        .child(save)
                        .child(check),
                )
                .when(env || form.unread, |s| {
                    s.child(
                        div()
                            .text_size(px(11.))
                            .text_color(t.muted_foreground)
                            .child(labels.text(if form.unread {
                                ERR
                            } else if saved {
                                "ai.cursor.apiKeyOverrideHint"
                            } else {
                                "ai.cursor.apiKeyEnvHint"
                            })),
                    )
                }),
        );
    }
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .min_h(px(32.))
                .child(netcatty_ui::agent_icon::plain(
                    netcatty_domain::agent_icon::resolve("cursor", "Cursor", "", "", false),
                    20.,
                    t.muted_foreground,
                ))
                .child(section_header(&t, labels.text("ai.cursor.title"))),
        )
        .child(setting_card(&t, vec![body.into_any_element()]))
        .into_any_element()
}
