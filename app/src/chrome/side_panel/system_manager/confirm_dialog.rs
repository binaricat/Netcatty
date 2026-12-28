//! Shared in-app dialogs for System Manager tabs:
//! - `SystemPanelConfirmDialog` (`components/systemManager/SystemPanelConfirmDialog.tsx`)
//! - Process Renice prompt (`ProcessManagerTab.tsx:527-552`)
//! - Multi-container Pod picker (`KubernetesPodsPanel.tsx:332-358`)

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
#[cfg(test)]
use netcatty_transport::system_manager::ServiceScope;
use netcatty_transport::types::SystemdAction;
use netcatty_forms::NcInput;
use netcatty_ui::prelude::{NcButton, NcButtonSize, NcButtonVariant, NcDialog};

use super::super::ai_chat::SidePanelDispatcher;
use super::super::state::{
    SidePanelAction, SystemConfirmAction, SystemDockerContainerOp, SystemManagerPanelState,
};
use crate::theme::NetcattyTokens;
use crate::ui_bridge::{UiInputRegistry, to_ui_tokens};

fn signal_title_key(signal: &str) -> &'static str {
    match signal {
        "STOP" => "systemManager.processes.stop",
        "CONT" => "systemManager.processes.cont",
        "TERM" => "systemManager.processes.term",
        "KILL" => "systemManager.processes.kill",
        _ => "systemManager.processes.term",
    }
}

fn service_action_title_key(action: SystemdAction) -> &'static str {
    match action {
        SystemdAction::Start => "systemManager.services.start",
        SystemdAction::Stop => "systemManager.services.stop",
        SystemdAction::Restart => "systemManager.services.restart",
        SystemdAction::Enable => "systemManager.services.enable",
        SystemdAction::Disable => "systemManager.services.disable",
        SystemdAction::Reload => "systemManager.services.reload",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ConfirmDialogSpec {
    pub title: String,
    pub message: String,
    pub confirm_label: String,
    pub cancel_label: String,
    pub cancel_variant: NcButtonVariant,
    pub confirm_variant: NcButtonVariant,
    pub destructive: bool,
}

/// Pure presentation rule matching `components/systemManager/SystemPanelConfirmDialog.tsx:43-65`
/// and callers (`ProcessManagerTab`, `ServicesManagerTab`, `DockerContainersPanel`, `DockerImagesPanel`,
/// `KubernetesPodsPanel`).
pub(super) fn build_confirm_dialog_spec(
    action: &SystemConfirmAction,
    m: crate::chrome::i18n::Messages,
) -> ConfirmDialogSpec {
    let (title, message, confirm_label, destructive): (String, String, String, bool) = match action {
        SystemConfirmAction::SignalProcess { pid, signal } => {
            let label = m.text(signal_title_key(signal)).to_string();
            let pid_str = pid.to_string();
            let msg = if signal.eq_ignore_ascii_case("KILL") {
                m.format("systemManager.processes.confirmKill", &[("pid", &pid_str)])
            } else {
                m.format(
                    "systemManager.processes.confirmSignal",
                    &[("signal", *signal), ("pid", &pid_str)],
                )
            };
            let is_destructive = matches!(*signal, "TERM" | "KILL");
            (label.clone(), msg, label, is_destructive)
        }
        SystemConfirmAction::ServiceAction { unit, action, .. } => {
            let label = m.text(service_action_title_key(*action)).to_string();
            let msg = m.format(
                "systemManager.services.confirmAction",
                &[("action", &label), ("name", unit.as_str())],
            );
            let is_destructive = matches!(*action, SystemdAction::Stop | SystemdAction::Disable);
            (label.clone(), msg, label, is_destructive)
        }
        SystemConfirmAction::DockerContainer {
            container_name,
            action,
            ..
        } => {
            let is_kill = *action == SystemDockerContainerOp::Kill;
            let is_destructive =
                matches!(action, SystemDockerContainerOp::Kill | SystemDockerContainerOp::Remove);
            let title = if is_kill {
                m.text("systemManager.docker.kill").to_string()
            } else {
                m.text("action.remove").to_string()
            };
            let base_msg = if is_kill {
                m.text("systemManager.docker.confirmKill").to_string()
            } else {
                m.text("systemManager.docker.confirmRemove").to_string()
            };
            let msg = if container_name.is_empty() {
                base_msg
            } else {
                format!("{base_msg} ({container_name})")
            };
            (title.clone(), msg, title, is_destructive)
        }
        SystemConfirmAction::DockerRemoveImage { label, .. } => {
            let title = m.text("action.remove").to_string();
            let msg = m.format(
                "systemManager.docker.confirmRemoveImage",
                &[("name", label.as_str())],
            );
            (title.clone(), msg, title, true)
        }
        SystemConfirmAction::DockerPruneImages { all } => {
            let title = if *all {
                m.text("systemManager.docker.pruneAll").to_string()
            } else {
                m.text("systemManager.docker.prune").to_string()
            };
            let msg = if *all {
                m.text("systemManager.docker.confirmPruneAll").to_string()
            } else {
                m.text("systemManager.docker.confirmPrune").to_string()
            };
            (title.clone(), msg, title, true)
        }
        SystemConfirmAction::KubeDeletePod { pod_name } => {
            let title = m.text("systemManager.k8s.delete").to_string();
            let msg = m.format(
                "systemManager.k8s.confirmDelete",
                &[("name", pod_name.as_str())],
            );
            (title.clone(), msg, title, true)
        }
    };

    ConfirmDialogSpec {
        title,
        message,
        confirm_label,
        cancel_label: m.text("common.cancel").to_string(),
        cancel_variant: NcButtonVariant::Outline,
        confirm_variant: if destructive {
            NcButtonVariant::Destructive
        } else {
            NcButtonVariant::Default
        },
        destructive,
    }
}

pub(super) fn render_confirm_dialog(
    state: &SystemManagerPanelState,
    tokens: &NetcattyTokens,
    dispatch: SidePanelDispatcher,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let action = state.confirm_action.as_ref()?;
    let m = crate::chrome::i18n::Messages::current(cx);
    let ui = to_ui_tokens(tokens);
    let image = matches!(action, SystemConfirmAction::DockerRemoveImage { .. } | SystemConfirmAction::DockerPruneImages { .. });
    let busy = state.confirm_busy || (image && state.image_request.is_some());
    let controls = image.then(|| {
        window.use_keyed_state("sp-img-confirm-focus", cx, |w, cx| {
            let handle = cx.focus_handle();
            let focus = handle.clone();
            w.on_next_frame(move |w, cx| focus.focus(w, cx));
            [handle, cx.focus_handle(), cx.focus_handle()]
        }).read(cx).clone()
    });
    let mut spec = build_confirm_dialog_spec(action, m);
    if let (super::SystemManagerTab::Ports, SystemConfirmAction::SignalProcess { pid, signal: "TERM" }) =
        (state.active_tab, action)
    {
        spec.title = m.text("systemManager.ports.terminate").to_string();
        spec.confirm_label = spec.title.clone();
        spec.message = m.format("systemManager.ports.confirmTerminate", &[("pid", &pid.to_string())]);
    }
    let variant_selector = if spec.destructive {
        "sp-sys-confirm-variant-destructive"
    } else {
        "sp-sys-confirm-variant-default"
    };

    let on_cancel = dispatch.clone();
    let on_close = dispatch.clone();
    let keyboard = dispatch.clone();
    let on_confirm = dispatch;
    let footer = div()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(8.0))
        .child(
            div()
                .debug_selector(|| "sp-sys-confirm-cancel".into())
                .child(
                    NcButton::new("sp-sys-confirm-cancel", &ui)
                        .label(spec.cancel_label.clone())
                        .accessibility_label(spec.cancel_label)
                        .variant(spec.cancel_variant)
                        .size(NcButtonSize::Sm)
                        .when_some(controls.as_ref(), |b, f| b.height(px(34.)).font_size(px(14.)).track_focus(&f[0]))
                        .disabled(busy)
                        .on_click(move |_, w, cx| {
                            if !busy {
                                on_cancel(SidePanelAction::SystemConfirmCancel, w, cx);
                            }
                        }),
                ),
        )
        .child(
            div()
                .debug_selector(|| "sp-sys-confirm-submit".into())
                .child(
                    div()
                        .debug_selector(move || variant_selector.into())
                        .child(
                            NcButton::new("sp-sys-confirm-submit", &ui)
                                .label(spec.confirm_label.clone())
                                .accessibility_label(spec.confirm_label)
                                .variant(spec.confirm_variant)
                                .size(NcButtonSize::Sm)
                                .when_some(controls.as_ref(), |b, f| b.height(px(34.)).font_size(px(14.)).track_focus(&f[1]))
                                .disabled(busy)
                                .on_click(move |_, w, cx| {
                                    if !busy {
                                        on_confirm(SidePanelAction::SystemConfirmSubmit, w, cx);
                                    }
                                }),
                        ),
                ),
        );

    Some(
        NcDialog::new("sp-sys-confirm-dialog", spec.title, &ui)
            .width(380.0)
            .when_some(controls, |d, f| {
                let close = f[2].clone();
                d.shadcn_layout().title_line_height(24.75).backdrop_alpha(0.)
                    .confirm_keyboard(&close, move |event, w, cx| {
                        let index = f.iter().position(|h| h.is_focused(w)).unwrap_or(0);
                        match event.keystroke.key.as_str() {
                            "tab" => f[(index + if event.keystroke.modifiers.shift {2} else {1}) % 3].focus(w, cx),
                            "enter" | "space" if !busy && index == 1 => keyboard(SidePanelAction::SystemConfirmSubmit,w,cx),
                            "escape" | "enter" | "space" if !busy => keyboard(SidePanelAction::SystemConfirmCancel,w,cx),
                            _ => return,
                        }
                        w.prevent_default();
                        cx.stop_propagation();
                    })
            })
            .dismiss_on_backdrop(!busy)
            .dismiss_on_escape(!busy)
            .on_dismiss(move |w, cx| {
                if !busy {
                    on_close(SidePanelAction::SystemConfirmCancel, w, cx);
                }
            })
            .child(
                div()
                    .debug_selector(|| "sp-sys-confirm-message".into())
                    .text_size(px(14.0))
                    .when(image, |d| d.line_height(px(20.)))
                    .text_color(tokens.muted_foreground)
                    .whitespace_normal()
                    .child(spec.message),
            )
            .footer(footer)
            .into_any_element(),
    )
}

pub(super) fn render_renice_dialog(
    state: &SystemManagerPanelState,
    tokens: &NetcattyTokens,
    dispatch: SidePanelDispatcher,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let pid = state.renice_pid?;
    let m = crate::chrome::i18n::Messages::current(cx);
    let ui = to_ui_tokens(tokens);
    let busy = state.renice_busy;
    let key = format!("sp.sys.renice.{pid}");
    let input = UiInputRegistry::ensure(&key, "0", "-20 .. 19", window, cx);

    let on_cancel = dispatch.clone();
    let on_close = dispatch.clone();
    let on_submit = dispatch;
    let cancel_label = m.text("common.cancel");
    let submit_label = m.text("systemManager.processes.renice");
    let footer = div()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(8.0))
        .child(
            NcButton::new("sp-sys-renice-cancel", &ui)
                .label(cancel_label)
                .accessibility_label(cancel_label)
                .variant(NcButtonVariant::Outline)
                .size(NcButtonSize::Sm)
                .disabled(busy)
                .on_click(move |_, w, cx| {
                    if !busy {
                        on_cancel(SidePanelAction::SystemReniceCancel, w, cx);
                    }
                }),
        )
        .child(
            NcButton::new("sp-sys-renice-submit", &ui)
                .label(submit_label)
                .accessibility_label(submit_label)
                .variant(NcButtonVariant::Default)
                .size(NcButtonSize::Sm)
                .disabled(busy)
                .on_click(move |_, w, cx| {
                    if !busy {
                        on_submit(SidePanelAction::SystemReniceSubmit, w, cx);
                    }
                }),
        );

    Some(
        NcDialog::new(
            "sp-sys-renice-dialog",
            m.text("systemManager.processes.renice"),
            &ui,
        )
        .width(360.0)
        .dismiss_on_backdrop(!busy)
        .dismiss_on_escape(!busy)
        .on_dismiss(move |w, cx| {
            if !busy {
                on_close(SidePanelAction::SystemReniceCancel, w, cx);
            }
        })
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(tokens.muted_foreground)
                        .child(m.format("systemManager.processes.renicePrompt", &[]).replace("Nice value", &format!("PID {pid} - Nice value"))),
                )
                .child(
                    div()
                        .debug_selector(|| "sp-sys-renice-input".into())
                        .child(NcInput::new(&input, &ui).disabled(busy)),
                ),
        )
        .footer(footer)
        .into_any_element(),
    )
}

pub(super) fn render_kube_container_picker(
    state: &SystemManagerPanelState,
    tokens: &NetcattyTokens,
    dispatch: SidePanelDispatcher,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let picker = state.kube_container_picker.as_ref()?;
    let m = crate::chrome::i18n::Messages::current(cx);
    let ui = to_ui_tokens(tokens);
    let hover_bg = tokens.primary;
    let fg = tokens.primary_foreground;
    let on_close = dispatch.clone();
    let first = window.use_keyed_state("sp-k8s-first-option", cx, |w, cx| {
        let handle = cx.focus_handle();
        let to_focus = handle.clone();
        w.on_next_frame(move |w, cx| to_focus.focus(w, cx));
        handle
    });

    let items: Vec<AnyElement> = picker
        .containers
        .iter()
        .enumerate()
        .map(|(idx, cname)| {
            let pod_name = picker.pod_name.clone();
            let action = picker.action;
            let container = cname.clone();
            let on_pick = dispatch.clone();
            let dismiss = dispatch.clone();
            div()
                .id(("sp-k8s-pick-container", idx))
                .role(Role::Button)
                .tab_index(0)
                .when(idx == 0, |el| el.track_focus(first.read(cx)))
                .w_full()
                .px(px(8.0))
                .py(px(6.0))
                .rounded(px(6.4))
                .cursor_pointer()
                .text_size(px(14.0))
                .line_height(px(20.))
                .text_color(tokens.foreground)
                .focus(move |s| s.bg(hover_bg).text_color(fg))
                .hover(move |s| s.bg(hover_bg).text_color(fg))
                .on_action(move |_: &crate::shell::DismissOverlayAction, w, cx| {
                    cx.stop_propagation();
                    dismiss(SidePanelAction::SystemKubeContainerPickerCancel, w, cx);
                })
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    on_pick(
                        SidePanelAction::SystemKubePodCommand {
                            pod_name: pod_name.clone(),
                            action,
                            container: Some(container.clone()),
                        },
                        w,
                        cx,
                    );
                })
                .child(cname.clone())
                .into_any_element()
        })
        .collect();

    Some(
        NcDialog::new(
            "sp-k8s-container-picker",
            m.text("systemManager.k8s.chooseContainer"),
            &ui,
        )
        .width(380.0)
        .shadcn_layout()
        .title_line_height(24.75)
        .backdrop_alpha(0.)
        .on_dismiss(move |w, cx| {
            on_close(SidePanelAction::SystemKubeContainerPickerCancel, w, cx);
        })
        .child(div().flex().flex_col().gap(px(4.0)).children(items))
        .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::i18n::Messages;

    #[::core::prelude::v1::test]
    fn confirm_dialog_variants_match_electron_hierarchy_across_all_tabs() {
        let m = Messages::for_locale("en");

        // Processes: STOP/CONT => primary (Default); TERM/KILL => Destructive; Cancel => Outline
        let stop = build_confirm_dialog_spec(
            &SystemConfirmAction::SignalProcess {
                pid: 42,
                signal: "STOP",
            },
            m,
        );
        assert_eq!(stop.cancel_variant, NcButtonVariant::Outline);
        assert_eq!(stop.confirm_variant, NcButtonVariant::Default);
        assert!(!stop.destructive);
        assert_eq!(stop.message, "Send SIGSTOP to process 42?");

        let cont = build_confirm_dialog_spec(
            &SystemConfirmAction::SignalProcess {
                pid: 42,
                signal: "CONT",
            },
            m,
        );
        assert_eq!(cont.confirm_variant, NcButtonVariant::Default);
        assert_eq!(cont.message, "Send SIGCONT to process 42?");

        let term = build_confirm_dialog_spec(
            &SystemConfirmAction::SignalProcess {
                pid: 42,
                signal: "TERM",
            },
            m,
        );
        assert_eq!(term.confirm_variant, NcButtonVariant::Destructive);
        assert!(term.destructive);
        assert_eq!(term.message, "Send SIGTERM to process 42?");

        let kill = build_confirm_dialog_spec(
            &SystemConfirmAction::SignalProcess {
                pid: 42,
                signal: "KILL",
            },
            m,
        );
        assert_eq!(kill.confirm_variant, NcButtonVariant::Destructive);
        assert!(kill.destructive);
        assert_eq!(kill.message, "Send SIGKILL to process 42?");

        // Services: Start/Restart/Enable/Reload => Default; Stop/Disable => Destructive
        for act in [
            SystemdAction::Start,
            SystemdAction::Restart,
            SystemdAction::Enable,
            SystemdAction::Reload,
        ] {
            let spec = build_confirm_dialog_spec(
                &SystemConfirmAction::ServiceAction {
                    unit: "nginx.service".into(),
                    scope: ServiceScope::System,
                    action: act,
                },
                m,
            );
            assert_eq!(spec.cancel_variant, NcButtonVariant::Outline);
            assert_eq!(spec.confirm_variant, NcButtonVariant::Default);
            assert!(!spec.destructive);
        }
        for act in [SystemdAction::Stop, SystemdAction::Disable] {
            let spec = build_confirm_dialog_spec(
                &SystemConfirmAction::ServiceAction {
                    unit: "nginx.service".into(),
                    scope: ServiceScope::System,
                    action: act,
                },
                m,
            );
            assert_eq!(spec.cancel_variant, NcButtonVariant::Outline);
            assert_eq!(spec.confirm_variant, NcButtonVariant::Destructive);
            assert!(spec.destructive);
        }

        // Docker containers, images, prune, Kubernetes pod delete => Destructive
        let docker_rm = build_confirm_dialog_spec(
            &SystemConfirmAction::DockerContainer {
                container_id: "abc".into(),
                container_name: "web".into(),
                action: SystemDockerContainerOp::Remove,
            },
            m,
        );
        assert_eq!(docker_rm.cancel_variant, NcButtonVariant::Outline);
        assert_eq!(docker_rm.confirm_variant, NcButtonVariant::Destructive);

        let img_rm = build_confirm_dialog_spec(
            &SystemConfirmAction::DockerRemoveImage {
                image_id: "sha256:123".into(),
                repository: "nginx".into(),
                tag: "alpine".into(),
                label: "nginx:alpine".into(),
            },
            m,
        );
        assert_eq!(img_rm.cancel_variant, NcButtonVariant::Outline);
        assert_eq!(img_rm.confirm_variant, NcButtonVariant::Destructive);

        let prune = build_confirm_dialog_spec(
            &SystemConfirmAction::DockerPruneImages { all: true },
            m,
        );
        assert_eq!(prune.cancel_variant, NcButtonVariant::Outline);
        assert_eq!(prune.confirm_variant, NcButtonVariant::Destructive);

        let k8s_del = build_confirm_dialog_spec(
            &SystemConfirmAction::KubeDeletePod {
                pod_name: "api-0".into(),
            },
            m,
        );
        assert_eq!(k8s_del.cancel_variant, NcButtonVariant::Outline);
        assert_eq!(k8s_del.confirm_variant, NcButtonVariant::Destructive);
        assert!(k8s_del.message.contains("api-0"));
    }
}
