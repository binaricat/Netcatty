//! Settings and the external editor launcher share one OpenSSH config writer.
use super::*;
use netcatty_transport::ssh::external_editor::{
    get_ssh_bridge_config_status, install_ssh_bridge_config, remove_ssh_bridge_config,
    SshBridgeConfigOptions, SshBridgeConfigStatus,
};

#[derive(Default)]
pub(super) struct Rule {
    status: Option<SshBridgeConfigStatus>,
    busy: bool,
    error: Option<String>,
}

#[derive(Clone, Copy)]
enum Action {
    Inspect,
    Install,
    Remove,
}

fn options(_view: &SettingsWindowView) -> SshBridgeConfigOptions {
    #[cfg(test)]
    {
        let root = _view
            .vault_runtime
            .as_ref()
            .expect("isolated test vault")
            .root_dir();
        SshBridgeConfigOptions {
            homedir: Some(root.to_owned()),
            state_dir: Some(root.join("test-bridge")),
            ..Default::default()
        }
    }
    #[cfg(not(test))]
    SshBridgeConfigOptions::default()
}

fn start(
    state: Entity<Rule>,
    action: Action,
    view: &SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) {
    if state.read(cx).busy {
        return;
    }
    state.update(cx, |rule, _| {
        rule.busy = true;
        rule.error = None;
    });
    cx.notify();
    let opts = options(view);
    let task = cx.background_executor().spawn(async move {
        match action {
            Action::Inspect => Ok(get_ssh_bridge_config_status(&opts)),
            Action::Install => install_ssh_bridge_config(&opts),
            Action::Remove => remove_ssh_bridge_config(&opts),
        }
    });
    cx.spawn(async move |view, cx| {
        let result = task.await;
        let _ = view.update(cx, |_, cx| {
            state.update(cx, |rule, _| {
                rule.busy = false;
                match result {
                    Ok(status) => rule.status = Some(status),
                    Err(error) => rule.error = Some(error.to_string()),
                }
            });
            cx.notify();
        });
    })
    .detach();
}

pub(super) fn state(window: &mut Window, cx: &mut Context<SettingsWindowView>) -> Entity<Rule> {
    window.use_keyed_state("settings.sftp.bridge", cx, |_, _| Rule::default())
}

pub(super) fn refresh(
    rule: Entity<Rule>,
    view: &SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) {
    start(rule, Action::Inspect, view, cx);
}

pub(super) fn render(
    view: &SettingsWindowView,
    state: Entity<Rule>,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let m = crate::chrome::i18n::Messages::current(cx);

    if state.read(cx).status.is_none() {
        start(state.clone(), Action::Inspect, view, cx);
    }
    let rule = state.read(cx);
    let installed = rule.status.as_ref().is_some_and(|s| s.installed);
    let label = match &rule.status {
        Some(s) if s.installed && s.up_to_date => "settings.externalEditor.sshBridge.reinstall",
        Some(s) if s.installed => "settings.externalEditor.sshBridge.update",
        _ => "settings.externalEditor.sshBridge.install",
    };
    let button = |id: &'static str, label: &'static str, action, variant| {
        let state = state.clone();
        div().id(id).debug_selector(move || id.into()).child(
            NcButton::new(id, &ui)
                .variant(variant)
                .size(NcButtonSize::Sm)
                .font_size(px(14.))
                .height(px(36.))
                .disabled(rule.busy)
                .label(m.text(label))
                .on_click(cx.listener(move |v, _, _, cx| start(state.clone(), action, v, cx))),
        )
    };
    let actions = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .flex_shrink_0()
        .child(button(
            "sftp-bridge-install",
            label,
            Action::Install,
            NcButtonVariant::Outline,
        ))
        .when(installed, |row| {
            row.child(button(
                "sftp-bridge-remove",
                "settings.externalEditor.sshBridge.remove",
                Action::Remove,
                NcButtonVariant::Ghost,
            ))
        });
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.))
        .py(px(12.))
        .border_t_1()
        .border_color(tokens.border.alpha(0.6))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight::MEDIUM)
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .line_height(px(20.))
                                .child(
                                    Icon::new(IconName::ShieldCheck)
                                        .size(px(14.))
                                        .text_color(tokens.primary),
                                )
                                .child(m.text("settings.externalEditor.sshBridge.title")),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(tokens.muted_foreground)
                                .child(m.text("settings.externalEditor.sshBridge.desc")),
                        )
                        // Reserve the path line during inspection. Inserting it later
                        // would move a search result that has already scrolled into view.
                        .child(
                            div()
                                .h(px(16.))
                                .line_height(px(16.))
                                .font_family(if cfg!(target_os = "macos") {
                                    "Menlo"
                                } else {
                                    crate::theme::MONO_FONT_FAMILY
                                })
                                .text_size(px(11.))
                                .text_color(tokens.muted_foreground)
                                .truncate()
                                .when_some(rule.status.as_ref(), |row, s| {
                                    row.child(s.ssh_config_path.display().to_string())
                                }),
                        ),
                )
                .child(actions),
        )
        .when_some(rule.error.clone(), |col, error| {
            col.child(
                div()
                    .text_size(px(12.))
                    .text_color(tokens.destructive)
                    .child(error),
            )
        })
        .at_setting("external-editor-ssh-bridge", view, cx)
}
