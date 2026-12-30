use super::*;
use crate::chrome::distro_avatar::{
    AvatarSize, HostAvatarOverride, render_host_distro_badge_with_override,
};
use netcatty_domain::models::settings::SessionNetworkTarget;

pub(crate) struct SftpWorkspaceHost {
    pub label: String,
    pub target: SessionNetworkTarget,
    pub protocol: String,
    pub distro: Option<String>,
    pub avatar: Option<HostAvatarOverride>,
}

fn texts(label: &str, target: &SessionNetworkTarget) -> (String, String) {
    let user = if target.username.is_empty() {
        "root"
    } else {
        &target.username
    };
    let port = target.port.filter(|p| *p > 0).unwrap_or(22);
    let authority = netcatty_domain::host_tree::format_host_port(&target.hostname, Some(port));
    (
        format!("{user}@{}:{port}", target.hostname),
        format!("{label} · {user}@{authority}"),
    )
}

impl SftpWorkspaceHost {
    pub(super) fn render(self, tokens: &NetcattyTokens) -> impl IntoElement {
        let (endpoint, hint) = texts(&self.label, &self.target);
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .debug_selector(|| "sp-sftp-host-avatar".into())
                    .size(px(20.))
                    .flex_shrink_0()
                    .child(render_host_distro_badge_with_override(
                        self.distro.as_deref(),
                        Some(&self.protocol),
                        self.avatar,
                        AvatarSize::Sm,
                    )),
            )
            .child(
                div()
                    .id("sp-sftp-host-details")
                    .debug_selector(|| "sp-sftp-host-details".into())
                    .role(Role::Label)
                    .aria_label(hint.clone())
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_size(px(11.))
                    .line_height(px(20.))
                    .text_color(tokens.muted_foreground)
                    .child(
                        div()
                            .debug_selector(|| "sp-sftp-host-label".into())
                            .flex_shrink_0()
                            .max_w_full()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens.foreground)
                            .child(self.label),
                    )
                    .child("·")
                    .child(
                        div()
                            .debug_selector(|| "sp-sftp-host-endpoint".into())
                            .min_w_0()
                            .truncate()
                            .font_family(MONO_FONT_FAMILY)
                            .child(endpoint),
                    )
                    .tooltip(move |w, cx| {
                        let hint = hint.clone();
                        gpui_kit::component::tooltip::Tooltip::element(move |window, _| {
                            netcatty_ui::controls::tooltip_content(window)
                                .debug_selector(|| "sp-sftp-host-tooltip".into())
                                .child(hint.clone())
                        })
                        .build(w, cx)
                    }),
            )
    }
}

#[::core::prelude::v1::test]
fn sftp_workspace_endpoint_keeps_connected_username_and_brackets_ipv6_only_in_tooltip() {
    for (username, hostname, port, visible, tooltip) in [
        (
            "qa",
            "2001:db8::1",
            Some(2201),
            "qa@2001:db8::1:2201",
            "QA · qa@[2001:db8::1]:2201",
        ),
        (
            "",
            "example.test",
            None,
            "root@example.test:22",
            "QA · root@example.test:22",
        ),
        (
            "root",
            "[::1]",
            Some(0),
            "root@[::1]:22",
            "QA · root@[::1]:22",
        ),
    ] {
        let target = SessionNetworkTarget {
            username: username.into(),
            hostname: hostname.into(),
            port,
        };
        assert_eq!(texts("QA", &target), (visible.into(), tooltip.into()));
    }
}
