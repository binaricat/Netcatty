use super::*;
use netcatty_domain::{host_tree::resolve_host_os, models::Host};
use netcatty_ui::i18n::Messages;

const SYSTEMS: [&str; 6] = ["auto", "linux", "windows", "macos", "freebsd", "unknown"];

pub(crate) fn selection(host: &Host) -> &'static str {
    SYSTEMS
        .into_iter()
        .find(|os| Some(*os) == host.os_override.as_deref())
        .unwrap_or(match host.os.as_str() {
            "windows" => "windows",
            "macos" => "macos",
            _ => "auto",
        })
}

pub(super) fn card(
    owner: WindowId,
    draft: &HostAsideInteractiveState,
    inherited: Option<&str>,
    plain_ssh: bool,
    ui: &UiTokens,
    m: Messages,
) -> NcSectionCard {
    let network = draft.network_device.unwrap_or(inherited == Some("network"));
    let mut card =
        NcSectionCard::new(m.text("hostDetails.section.deviceType"), ui).icon(IconName::Server);
    if plain_ssh {
        let toggle = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .when(inherited.is_some(), |el| {
                if draft.network_device.is_none() {
                    el.child(
                        div()
                            .debug_selector(|| "host-network-inherited".into())
                            .border_1()
                            .border_color(ui.border)
                            .rounded(px(6.))
                            .px(px(5.))
                            .text_size(px(11.))
                            .text_color(ui.muted_foreground)
                            .child(m.text("vault.groups.details.inherited")),
                    )
                } else {
                    el.child(
                        override_reset("host-network-reset", m.text("common.useGroup"), NcButtonSize::IconXs, ui)
                            .on_click(move |_, _, cx| {
                                HostAsideInteractiveState::update(owner, cx, |s| {
                                    s.network_device = None
                                })
                            }),
                    )
                }
            })
            .child(
                NcSwitch::new("host-aside-device-type", network, ui).on_change(
                    move |next, _, cx| {
                        HostAsideInteractiveState::update(owner, cx, |s| {
                            s.network_device = Some(next)
                        })
                    },
                ),
            );
        card = card
            .child(help_setting_row(
                ui,
                m.text("hostDetails.deviceType"),
                Some(m.text("hostDetails.deviceType.desc")),
                toggle,
            ))
            .when(network, |c| {
                c.child(
                    div()
                        .debug_selector(|| "host-network-warning".into())
                        .flex()
                        .gap(px(8.))
                        .p(px(8.))
                        .rounded(px(6.))
                        .bg(Hsla::from(rgb(netcatty_ui::tokens::YELLOW_500)).alpha(0.1))
                        .text_color(rgb(if ui.is_dark { 0xfacc15 } else { 0xca8a04 }))
                        .child(Icon::new(IconName::TriangleAlert).size(px(14.)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(12.))
                                .child(m.text("hostDetails.deviceType.warning")),
                        ),
                )
            });
    }
    // System detection is independent of the cosmetic icon and manual distro.
    let probe = Host {
        os_override: Some(draft.os_selection.into()),
        distro: draft.detected_distro.clone(),
        device_type: network.then(|| "network".into()),
        ..Default::default()
    };
    let os = resolve_host_os(&probe).to_owned();
    let current = format!("host-os-current-{os}");
    let label = |value: &str| {
        m.text(match value {
            "auto" => "hostDetails.os.auto",
            "linux" => "hostDetails.os.linux",
            "macos" => "hostDetails.os.macos",
            "windows" => "hostDetails.os.windows",
            "freebsd" => "hostDetails.os.freebsd",
            _ => "hostDetails.os.unknown",
        })
    };
    let name = m.text("hostDetails.os.title");
    let open = draft.os_open;
    card.child(
        NcCollapsible::new("host-os", open)
            .trigger(
                div()
                    .id("host-os-toggle")
                    .debug_selector(|| "host-os-toggle".into())
                    .role(Role::Button)
                    .aria_label(name)
                    .aria_expanded(open)
                    .focusable()
                    .tab_index(0)
                    .w_full()
                    .h(px(32.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .text_color(ui.muted_foreground)
                    .child(div().flex_1().child(name))
                    .child(label(draft.os_selection))
                    .child(
                        Icon::new(if open {
                            IconName::ChevronUp
                        } else {
                            IconName::ChevronDown
                        })
                        .size(px(14.)),
                    ),
            )
            .content(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(help_setting_row(
                        ui,
                        m.text("hostDetails.os.selection"),
                        Some(m.text("hostDetails.os.desc")),
                        div().w(px(144.)).child(choice::host_choice(
                            "host-os-selection",
                            32.,
                            draft.os_selection.into(),
                            SYSTEMS
                                .into_iter()
                                .map(|v| (v.to_owned(), label(v).to_owned()))
                                .collect(),
                            ui,
                            move |v, _, cx| {
                                if let Some(os) = SYSTEMS.into_iter().find(|os| *os == v) {
                                    HostAsideInteractiveState::update(owner, cx, |s| {
                                        s.os_selection = os
                                    });
                                }
                            },
                        )),
                    ))
                    .child(
                        div()
                            .debug_selector(move || current.clone())
                            .text_size(px(12.))
                            .text_color(ui.muted_foreground)
                            .child(format!(
                                "{}: {}",
                                m.text("hostDetails.os.current"),
                                label(&os)
                            )),
                    ),
            )
            .on_open_change(move |open, _, cx| {
                HostAsideInteractiveState::update(owner, cx, |s| s.os_open = open)
            }),
    )
}

pub(super) fn backspace(
    card: NcSectionCard,
    owner: WindowId,
    draft: &HostAsideInteractiveState,
    inherited: Option<&str>,
    ui: &UiTokens,
    m: Messages,
) -> NcSectionCard {
    let grouped = inherited.is_some();
    let overridden = draft.backspace_mode.is_some();
    let selected = if draft.backspace_mode.as_deref().or(inherited) == Some("ctrl-h") {
        "ctrl-h"
    } else {
        "default"
    };
    let label = if grouped {
        m.text("serial.backspace.default")
    } else {
        m.text("hostDetails.backspaceBehavior.default")
    };
    let controls = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .when(grouped && overridden, |el| {
            el.child(
                override_reset("host-backspace-reset", m.text("common.useGroup"), NcButtonSize::IconXs, ui)
                    .on_click(move |_, _, cx| {
                        HostAsideInteractiveState::update(owner, cx, |s| s.backspace_mode = None)
                    }),
            )
        })
        .child(
            div()
                .w(px(144.))
                .debug_selector(move || format!("host-backspace-current-{selected}"))
                .child(choice::host_choice(
                    "host-aside-backspace-mode",
                    32.,
                    selected.into(),
                    vec![
                        ("default".into(), label.into()),
                        ("ctrl-h".into(), "^H (0x08)".into()),
                    ],
                    ui,
                    move |value, _, cx| {
                        // Reselecting the displayed group value must not pin an override.
                        if value == selected {
                            return;
                        }
                        HostAsideInteractiveState::update(owner, cx, |s| {
                            s.backspace_mode = match value {
                                "ctrl-h" => Some("ctrl-h".into()),
                                "default" if grouped => Some("default".into()),
                                _ => None,
                            };
                        });
                    },
                )),
        );
    card.child(help_setting_row(
        ui,
        m.text("hostDetails.backspaceBehavior"),
        None,
        controls,
    ))
    .when(grouped && !overridden, |el| {
        el.child(
            div().flex().child(
                div()
                    .debug_selector(|| "host-backspace-inherited".into())
                    .border_1()
                    .border_color(ui.border)
                    .rounded(px(6.))
                    .px(px(6.))
                    .text_size(px(12.))
                    .text_color(ui.muted_foreground)
                    .child(m.text("vault.groups.details.inherited")),
            ),
        )
    })
}

pub(super) fn external_editor(
    owner: WindowId,
    override_value: Option<bool>,
    global_setup: bool,
    ui: &UiTokens,
    m: Messages,
) -> Div {
    // The default option describes the device setting. Rendering it must never
    // persist that device's value on the host or override the master switch.
    let selected = match override_value {
        Some(true) => "enabled",
        Some(false) => "disabled",
        None => "default",
    };
    let enabled = m.text("common.enabled");
    let disabled = m.text("common.disabled");
    let default = format!(
        "{} ({})",
        m.text("hostDetails.backspaceBehavior.default"),
        if global_setup { enabled } else { disabled }
    );
    let marker = match override_value {
        None if global_setup => "host-editor-default-enabled",
        None => "host-editor-default-disabled",
        Some(true) => "host-editor-override-enabled",
        Some(false) => "host-editor-override-disabled",
    };
    help_setting_row(
        ui,
        m.text("hostDetails.externalEditorShellIntegration"),
        Some(m.text("hostDetails.externalEditorShellIntegration.desc")),
        div()
            .w(px(144.))
            .debug_selector(move || marker.into())
            .child(choice::host_choice(
                "host-external-editor",
                32.,
                selected.into(),
                vec![
                    ("default".into(), default),
                    ("enabled".into(), enabled.into()),
                    ("disabled".into(), disabled.into()),
                ],
                ui,
                move |v, _, cx| {
                    HostAsideInteractiveState::update(owner, cx, |s| {
                        s.external_editor_shell_integration = match v {
                            "enabled" => Some(true),
                            "disabled" => Some(false),
                            _ => None,
                        };
                    })
                },
            )),
    )
}
