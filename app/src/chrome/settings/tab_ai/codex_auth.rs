use super::*;
use netcatty_domain::cli_runtime::{CodexAction, CodexIntegration, CodexLogin};

mod driver;

/// These tasks belong to this window and resolved executable. Dropping them
/// aborts the Tokio operation; the subprocess guard also terminates the CLI.
#[derive(Default)]
pub(crate) struct CodexAuth {
    path: Option<String>,
    custom: Option<driver::Custom>,
    verified: Option<driver::Verified>,
    probe: Option<Task<()>>,
    session: Option<Task<()>>,
    // OAuth query strings must never enter persisted settings, logs or a
    // debug-printable SettingsState. Only expose their availability there.
    link: Option<String>,
    error: Option<&'static str>,
}

pub(super) fn reset(view: &mut SettingsWindowView) {
    view.codex_auth = CodexAuth::default();
    let card = &mut view.state.cli_codex;
    card.login = CodexLogin::Idle;
    card.login_url = None;
    card.integration = CodexIntegration::Unknown;
    card.connected = false;
    card.loading = false;
}

pub(super) fn detected(
    view: &mut SettingsWindowView,
    path: String,
    cx: &mut Context<SettingsWindowView>,
) {
    // Rechecking the same executable must keep its in-flight authentication tasks.
    if has_path(view, &path) {
        return;
    }
    reset(view);
    if std::path::Path::new(&path).is_absolute() {
        view.codex_auth.path = Some(path);
        refresh(view, Refresh::Local, cx);
    }
}

pub(super) fn has_path(view: &SettingsWindowView, path: &str) -> bool {
    view.codex_auth.path.as_deref() == Some(path)
}

fn client(view: &SettingsWindowView) -> Option<driver::Client> {
    let path = view.codex_auth.path.as_ref()?;
    let source = view
        .state
        .ai_external_agents
        .iter()
        .find(|a| a.managed_key() == "codex")?
        .source
        .as_ref()?;
    if source["command"].as_str() != Some(path.as_str()) {
        return None;
    }
    let extra = source["env"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(key, val)| Some((key.clone(), val.as_str()?.to_owned())))
        .collect();
    Some(driver::Client {
        path: path.into(),
        extra,
    })
}

enum Refresh {
    Local,
    Validate,
    Logout,
}

fn refresh(view: &mut SettingsWindowView, mode: Refresh, cx: &mut Context<SettingsWindowView>) {
    let Some(cli) = client(view) else {
        return;
    };
    view.state.cli_codex.loading = true;
    let cached = view.codex_auth.verified.take();
    let task = TokioRuntime::spawn(cx, async move {
        if matches!(mode, Refresh::Validate) {
            return cli.validate(cached).await.map(|(s, verified, failed)| {
                (s, verified, failed.then_some("ai.codex.refreshStatus"))
            });
        }
        let logout_failed = matches!(mode, Refresh::Logout) && cli.logout().await.is_err();
        cli.status()
            .await
            .map(|s| (s, None, logout_failed.then_some("ai.codex.logout")))
    });
    view.codex_auth.probe = Some(cx.spawn(async move |this, cx| {
        let result = task.await;
        let _ = this.update(cx, |view, cx| {
            let card = &mut view.state.cli_codex;
            card.loading = false;
            let auth = &mut view.codex_auth;
            match result {
                Ok(Ok((result, verified, error))) => {
                    auth.verified = verified;
                    auth.custom = result.custom;
                    card.integration = result.state;
                    card.connected = matches!(
                        result.state,
                        CodexIntegration::ApiKey
                            | CodexIntegration::ChatGpt
                            | CodexIntegration::CustomConfig { .. }
                    );
                    if error.is_some() {
                        auth.error = error;
                    }
                }
                _ => {
                    auth.custom = None;
                    card.integration = CodexIntegration::Unknown;
                    card.connected = false;
                    auth.error = Some("ai.codex.refreshStatus");
                }
            }
            cx.notify();
        });
    }));
    cx.notify();
}

fn connect(view: &mut SettingsWindowView, cx: &mut Context<SettingsWindowView>) {
    let Some(cli) = client(view) else {
        return;
    };
    let (tx, rx) = async_channel::bounded(1);
    view.codex_auth.link = None;
    view.state.cli_codex.login = CodexLogin::Running;
    let task = TokioRuntime::spawn(cx, async move { cli.login(tx).await });
    view.codex_auth.session = Some(cx.spawn(async move |this, cx| {
        if let Ok(link) = rx.recv().await {
            let _ = this.update(cx, |v, cx| {
                v.codex_auth.link = Some(link);
                cx.notify();
            });
        }
        let ok = matches!(task.await, Ok(Ok(())));
        let _ = this.update(cx, |v, cx| {
            v.codex_auth.link = None;
            v.state.cli_codex.login = if ok {
                CodexLogin::Idle
            } else {
                CodexLogin::Failed
            };
            if !ok {
                v.codex_auth.error = Some("ai.codex.connectChatGPT");
            }
            refresh(
                v,
                if ok {
                    Refresh::Validate
                } else {
                    Refresh::Local
                },
                cx,
            );
        });
    }));
    cx.notify();
}

fn actions(view: &SettingsWindowView, pending: bool) -> Vec<CodexAction> {
    let mut card = view.state.cli_codex.clone();
    card.pending_custom_path = pending || view.codex_auth.path.is_none();
    if view.codex_auth.link.is_some() {
        card.login_url = Some("https://auth.openai.com".into());
    }
    card.actions()
        .into_iter()
        .map(|a| match a {
            CodexAction::Connect { enabled } => CodexAction::Connect {
                enabled: enabled && !card.loading,
            },
            CodexAction::Logout { enabled } => CodexAction::Logout {
                enabled: enabled && !card.loading,
            },
            CodexAction::OpenLogin { enabled } => CodexAction::OpenLogin {
                enabled: enabled && !pending,
            },
            other => other,
        })
        .collect()
}

fn dispatch(
    view: &mut SettingsWindowView,
    action: CodexAction,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    let Some(agent) = view
        .state
        .ai_external_agents
        .iter()
        .find(|a| a.managed_key() == "codex")
    else {
        return;
    };
    let pending = UiInputRegistry::value(
        window.window_handle().window_id(),
        "settings.ai.agent.codex.path",
        cx,
    )
    .trim()
        != agent.custom_path().trim();
    if !actions(view, pending).contains(&action) {
        return;
    }
    view.codex_auth.error = None;
    match action {
        CodexAction::Refresh { enabled: true } => refresh(view, Refresh::Validate, cx),
        CodexAction::Logout { enabled: true } => refresh(view, Refresh::Logout, cx),
        CodexAction::Connect { enabled: true } => connect(view, cx),
        CodexAction::Cancel => {
            view.codex_auth.session = None;
            view.codex_auth.link = None;
            view.state.cli_codex.login = CodexLogin::Idle;
            refresh(view, Refresh::Local, cx);
        }
        CodexAction::OpenLogin { enabled: true } => {
            if let Some(link) = view.codex_auth.link.as_deref() {
                cx.open_url(link);
            }
        }
        _ => {}
    }
}

pub(super) fn status(
    view: &SettingsWindowView,
    cx: &Context<SettingsWindowView>,
) -> (&'static str, Hsla) {
    let card = &view.state.cli_codex;
    let m = crate::chrome::i18n::Messages::current(cx);
    let green = rgb(0x10b981).into();
    let amber = rgb(0xf59e0b).into();
    let muted = view.tokens(cx).muted_foreground;
    if card.login == CodexLogin::Running {
        return (m.text("ai.codex.awaitingLogin"), amber);
    }
    match card.integration {
        CodexIntegration::ApiKey => (m.text("ai.codex.connectedApiKey"), green),
        CodexIntegration::ChatGpt => (m.text("ai.codex.connectedChatGPT"), green),
        CodexIntegration::CustomConfig { incomplete: true } => {
            (m.text("ai.codex.customConfigIncomplete"), amber)
        }
        CodexIntegration::CustomConfig { incomplete: false } => {
            (m.text("ai.codex.connectedCustomConfig"), green)
        }
        CodexIntegration::NotLoggedIn => (m.text("ai.codex.notConnected"), muted),
        CodexIntegration::Unknown => (m.text("ai.codex.statusUnknown"), muted),
    }
}

pub(super) fn controls(
    view: &SettingsWindowView,
    pending: bool,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let ui = to_ui_tokens(&view.tokens(cx));
    let m = crate::chrome::i18n::Messages::current(cx);
    let mut buttons = div().w_full().flex().flex_wrap().gap(px(8.));
    for action in actions(view, pending) {
        let (id, key, icon, enabled, primary) = match action {
            CodexAction::Refresh { enabled } => (
                "codex-auth-refresh",
                "ai.codex.refreshStatus",
                IconName::RefreshCw,
                enabled,
                false,
            ),
            CodexAction::Connect { enabled } => (
                "codex-auth-connect",
                "ai.codex.connectChatGPT",
                IconName::LogIn,
                enabled,
                true,
            ),
            CodexAction::Logout { enabled } => (
                "codex-auth-logout",
                "ai.codex.logout",
                IconName::LogOut,
                enabled,
                false,
            ),
            CodexAction::OpenLogin { enabled } => (
                "codex-auth-open",
                "ai.codex.openLogin",
                IconName::ExternalLink,
                enabled,
                true,
            ),
            CodexAction::Cancel => (
                "codex-auth-cancel",
                "common.cancel",
                IconName::X,
                true,
                false,
            ),
        };
        buttons = buttons.child(
            NcButton::new(id, &ui)
                .variant(if primary {
                    NcButtonVariant::Default
                } else {
                    NcButtonVariant::Outline
                })
                .size(NcButtonSize::Sm)
                .icon(icon)
                .icon_size(px(14.))
                .gap_px(px(6.))
                .label(m.text(key))
                .disabled(!enabled)
                .on_click(cx.listener(move |v, _, w, cx| dispatch(v, action, w, cx))),
        );
    }
    let mut content = div()
        .w_full()
        .pt(px(12.))
        .border_t_1()
        .border_color(ui.border.alpha(0.4))
        .flex()
        .flex_col()
        .gap(px(8.))
        .text_size(px(12.))
        .child(buttons);
    if let Some(custom) = &view.codex_auth.custom {
        content = content.child(div().text_color(rgb(0x10b981)).child(m.format(
            "ai.codex.customConfigHint",
            &[("provider", custom.provider.as_str())],
        )));
        if let Some(name) = &custom.missing {
            content = content.child(div().text_color(rgb(0xf59e0b)).child(m.format(
                "ai.codex.customConfigMissingEnvKey",
                &[("envKey", name.as_str())],
            )));
        }
    }
    if let Some(operation) = view.codex_auth.error {
        content = content.child(div().text_color(ui.destructive).child(format!(
            "{} · {}",
            m.text(operation),
            m.text("ai.chat.activity.status.failed")
        )));
    }
    content.into_any_element()
}

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(super) fn capture(view: &mut SettingsWindowView, questions: bool) {
    let path="/opt/fixture/codex";
    let card=&mut view.state.cli_codex;
    view.codex_auth.path=Some(path.into());
    card.found=true;
    card.resolving=false;
    card.integration=CodexIntegration::NotLoggedIn;
    card.loading=false;
    card.app_server_available=true;
    card.app_server_checking=false;
    card.runtime=if questions {netcatty_domain::cli_runtime::CodexRuntime::AppServer} else {netcatty_domain::cli_runtime::CodexRuntime::Sdk};
    let agent=view.state.ai_external_agents.iter_mut().find(|a|a.managed_key()=="codex").unwrap();
    agent.cli_version="codex-cli 0.144.3".into();
    agent.detected_status=format!("Detected · {path}");
    agent.cli_path=path.into();
    agent.source=Some(json!({"id":"discovered_codex","commandSource":"auto","command":path,"sdkBackend":"codex","enabled":true}));
}
