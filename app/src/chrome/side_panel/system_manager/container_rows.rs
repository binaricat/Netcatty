use super::super::state::{DockerContainerRow, KubePodRow};
use super::*;
use crate::chrome::i18n::Messages;

fn row(tokens: &NetcattyTokens, icon: AnyElement, title: String, subtitle: String) -> Div {
    row_with_subtitle_offset(tokens, icon, title, subtitle, px(0.))
}

pub(super) fn row_with_subtitle_offset(
    tokens: &NetcattyTokens,
    icon: AnyElement,
    title: String,
    subtitle: String,
    offset: Pixels,
) -> Div {
    div()
        .w_full()
        .flex_shrink_0()
        .pl(px(12.))
        .pr(px(10.))
        .py(px(10.))
        .border_b_1()
        .border_color(tokens.border.alpha(0.3))
        .flex()
        .items_center()
        .gap(px(10.))
        .child(icon)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.foreground)
                        .truncate()
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(10.))
                        .line_height(px(15.))
                        .when(offset != px(0.), |s| s.relative().top(offset))
                        .text_color(tokens.muted_foreground)
                        .truncate()
                        .child(subtitle),
                ),
        )
}

pub(super) fn container(
    tokens: &NetcattyTokens,
    item: &DockerContainerRow,
    index: usize,
    selected: bool,
    messages: Messages,
    dispatch: SidePanelDispatcher,
) -> Stateful<Div> {
    let flags = domain::get_container_flags(&item.state, &item.status);
    let tone = domain::get_container_tone(&item.state, &item.status);
    let status = if flags.is_running {
        "systemManager.docker.filter.running"
    } else if flags.is_paused {
        "systemManager.docker.filter.paused"
    } else {
        "systemManager.docker.filter.stopped"
    };
    let mut controls = div()
        .flex()
        .items_center()
        .gap(px(4.))
        .flex_shrink_0()
        .child(list_badge(messages.text(status), tone, tokens));
    let button = |id: &'static str, icon, key, action| {
        list_action(
            (id, index),
            icon,
            messages.text(key),
            tokens,
            dispatch.clone(),
            action,
        )
    };
    let operation = |action| SidePanelAction::SystemDockerAction {
        container_id: item.id.clone(),
        action,
    };
    if flags.is_running {
        controls = controls.child(button(
            "sp-docker-shell",
            IconName::Terminal,
            "systemManager.docker.shell",
            SidePanelAction::SystemOpenContainerShell(item.id.clone()),
        ));
    }
    controls = controls.child(button(
        "sp-docker-logs",
        IconName::FileText,
        "systemManager.docker.logs",
        SidePanelAction::SystemOpenContainerLogs(item.id.clone()),
    ));
    if flags.is_running {
        controls = controls
            .child(button(
                "sp-docker-restart",
                IconName::RotateCcw,
                "systemManager.docker.restart",
                operation(SystemDockerContainerOp::Restart),
            ))
            .child(button(
                "sp-docker-stop",
                IconName::Square,
                "systemManager.docker.stop",
                operation(SystemDockerContainerOp::Stop),
            ));
    } else if flags.is_paused {
        controls = controls.child(button(
            "sp-docker-unpause",
            IconName::Play,
            "systemManager.docker.unpause",
            operation(SystemDockerContainerOp::Unpause),
        ));
    } else {
        controls = controls.child(button(
            "sp-docker-start",
            IconName::Play,
            "systemManager.docker.start",
            operation(SystemDockerContainerOp::Start),
        ));
    }
    let title = if item.name.is_empty() {
        item.id.chars().take(12).collect()
    } else {
        item.name.clone()
    };
    let id = item.id.clone();
    let hover = tokens.primary.alpha(0.5);
    row(
        tokens,
        super::super::docker_icons::docker_image_icon(&item.image),
        title,
        item.image.clone(),
    )
    .id(("sp-docker-row-hdr", index))
    .h(px(57.))
    .role(Role::Button)
    .focusable()
    .tab_index(0)
    .cursor_pointer()
    .when(selected, |el| el.bg(tokens.primary.alpha(0.3)))
    .hover(move |s| s.bg(hover))
    .on_click(move |_, w, cx| {
        dispatch(
            SidePanelAction::SystemToggleExpandContainer(id.clone()),
            w,
            cx,
        )
    })
    .child(controls)
}

pub(super) fn pod(
    tokens: &NetcattyTokens,
    pod: &KubePodRow,
    index: usize,
    messages: Messages,
    dispatch: SidePanelDispatcher,
) -> Stateful<Div> {
    let title = pod.name.clone();
    let containers = if pod.containers.is_empty() {
        "—".into()
    } else {
        pod.containers.join(", ")
    };
    let restarts = messages.format(
        "systemManager.k8s.restarts",
        &[("count", &pod.restarts.to_string())],
    );
    let mut detail = format!("{containers} · {restarts}");
    if !pod.age.is_empty() {
        detail.push_str(&format!(" · {}", pod.age));
    }
    let tone = match pod.status.as_str() {
        "Running" => domain::SystemStatusTone::Success,
        "Pending" | "Completed" | "Succeeded" => domain::SystemStatusTone::Muted,
        _ => domain::SystemStatusTone::Warning,
    };
    let status = netcatty_transport::system_manager::pod_status_message_key(&pod.status)
        .map(|k| messages.text(k).to_owned())
        .unwrap_or_else(|| pod.status.clone());
    let action = |id: &'static str, icon, key, op| {
        list_action(
            (id, index),
            icon,
            messages.text(key),
            tokens,
            dispatch.clone(),
            SidePanelAction::SystemKubePodCommand {
                pod_name: pod.name.clone(),
                action: op,
                container: None,
            },
        )
    };
    let controls = div()
        .flex()
        .items_center()
        .gap(px(4.))
        .flex_shrink_0()
        .child(list_badge(status, tone, tokens))
        .when(!pod.shell_containers.is_empty(), |el| {
            el.child(action(
                "sp-pod-shell",
                IconName::Terminal,
                "systemManager.docker.shell",
                SystemKubePodOp::Shell,
            ))
        })
        .child(action(
            "sp-pod-logs",
            IconName::FileText,
            "systemManager.docker.logs",
            SystemKubePodOp::Logs,
        ))
        .child(action(
            "sp-pod-describe",
            IconName::Info,
            "systemManager.k8s.describe",
            SystemKubePodOp::Describe,
        ))
        .child(list_action(
            ("sp-pod-delete", index),
            IconName::Trash,
            messages.text("systemManager.k8s.delete"),
            tokens,
            dispatch,
            SidePanelAction::SystemDeleteKubePod(pod.name.clone()),
        ));
    let hover = tokens.primary.alpha(0.5);
    row(
        tokens,
        Icon::new(IconName::Box)
            .size(px(14.))
            .text_color(tokens.muted_foreground)
            .into_any_element(),
        title,
        detail,
    )
    .id(("sp-k8s-pod-row", index))
    .h(px(54.))
    .hover(move |s| s.bg(hover))
    .child(controls)
}
