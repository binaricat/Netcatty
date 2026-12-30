use super::*;
use netcatty_domain::models::{
    GroupConfig, Host, RdpConfig, RdpResolutionMode, RdpSecurityMode, VncConfig, VncScalingMode,
};
use netcatty_ui::i18n::Messages;
use netcatty_ui::prelude::NcSlider;

#[derive(Clone, Debug, Default)]
pub struct DesktopSettings {
    pub rdp: RdpConfig,
    pub vnc: VncConfig,
    pub advanced: bool,
    pub dimension_edited: [bool; 2],
}
pub const WIDTH: &str = "host-aside.rdp-width";
pub const HEIGHT: &str = "host-aside.rdp-height";
const ADVANCED: [(&str, &str); 3] = [
    (
        "host-aside.rdp-load-balance",
        "hostDetails.rdp.loadBalanceInfo",
    ),
    ("host-aside.rdp-shell", "hostDetails.rdp.alternateShell"),
    ("host-aside.rdp-workdir", "hostDetails.rdp.shellWorkingDir"),
];

impl DesktopSettings {
    /// Display values are resolved per field. User edits always go to the host settings.
    fn effective(&self, group: &GroupConfig) -> (RdpConfig, VncConfig) {
        let mut rdp = self.rdp.clone();
        let mut vnc = self.vnc.clone();
        macro_rules! inherit {
            ($target:ident, $from:expr, $($field:ident),+) => {
                if let Some(parent) = $from {
                    $(if $target.$field.is_none() { $target.$field.clone_from(&parent.$field); })+
                }
            };
        }
        inherit!(
            rdp,
            group.rdp_config.as_ref(),
            resolution_mode,
            width,
            height,
            color_depth,
            audio_enabled,
            clipboard_sync,
            clipboard_files_enabled,
            security_mode,
            ignore_cert_errors
        );
        inherit!(
            vnc,
            group.vnc_config.as_ref(),
            scaling_mode,
            quality,
            compression_level,
            view_only,
            shared_session,
            clipboard_sync,
            show_remote_cursor
        );
        (rdp, vnc)
    }

    pub fn refresh_group_inputs(&self, group: &GroupConfig, window: &mut Window, cx: &mut App) {
        let input_owner = window.window_handle().window_id();
        let (r, _) = self.effective(group);
        for (i, (key, value)) in [
            (WIDTH, r.width.unwrap_or(1920)),
            (HEIGHT, r.height.unwrap_or(1080)),
        ]
        .into_iter()
        .enumerate()
        {
            if !self.dimension_edited[i] {
                let text = value.to_string();
                if UiInputRegistry::value(input_owner, key, cx) != text {
                    UiInputRegistry::set_value(key, &text, window, cx);
                }
            }
        }
        let inherited = group.rdp_config.as_ref();
        let placeholders = [
            inherited.and_then(|c| c.load_balance_info.as_deref()),
            inherited.and_then(|c| c.alternate_shell.as_deref()),
            inherited.and_then(|c| c.shell_working_dir.as_deref()),
        ];
        let m = Messages::current(cx);
        for (((key, _), placeholder), fallback) in ADVANCED.iter().zip(placeholders).zip([
            "hostDetails.rdp.loadBalanceInfoPlaceholder",
            "hostDetails.rdp.alternateShellPlaceholder",
            "hostDetails.rdp.shellWorkingDirPlaceholder",
        ]) {
            if let Some(input) = UiInputRegistry::input(input_owner, key, cx) {
                input.update(cx, |i, cx| {
                    i.set_placeholder(
                        placeholder
                            .filter(|s| !s.is_empty())
                            .unwrap_or(m.text(fallback))
                            .to_owned(),
                        window,
                        cx,
                    )
                });
            }
        }
    }

    pub fn load_inputs(r: &RdpConfig, window: &mut Window, cx: &mut App) {
        let input_owner = window.window_handle().window_id();
        for (key, value) in [
            (WIDTH, r.width.unwrap_or(1920).to_string()),
            (HEIGHT, r.height.unwrap_or(1080).to_string()),
            (
                ADVANCED[0].0,
                r.load_balance_info.clone().unwrap_or_default(),
            ),
            (ADVANCED[1].0, r.alternate_shell.clone().unwrap_or_default()),
            (
                ADVANCED[2].0,
                r.shell_working_dir.clone().unwrap_or_default(),
            ),
        ] {
            let fresh = !UiInputRegistry::contains(input_owner, key, cx);
            let field = UiInputRegistry::ensure(key, "", "", window, cx);
            if let Some(index) = [WIDTH, HEIGHT]
                .iter()
                .position(|k| *k == key)
                .filter(|_| fresh)
            {
                cx.subscribe(
                    &field,
                    move |field, event: &gpui_kit::component::input::InputEvent, cx| {
                        if !matches!(event, gpui_kit::component::input::InputEvent::Change) {
                            return;
                        }
                        let parsed = crate::chrome::remote_desktop_pane::parse_rdp_dimension_draft(
                            field.read(cx).value().as_str(),
                        );
                        HostAsideInteractiveState::update(input_owner, cx, |state| {
                            state.desktop.dimension_edited[index] = true;
                            if let Some(value) = parsed {
                                if index == 0 {
                                    state.desktop.rdp.width = Some(value.into());
                                } else {
                                    state.desktop.rdp.height = Some(value.into());
                                }
                            }
                        });
                    },
                )
                .detach();
            }
            UiInputRegistry::set_value(key, &value, window, cx);
        }
    }

    pub fn valid(&self, input_owner: gpui_kit::WindowId, group: &GroupConfig, cx: &App) -> bool {
        let rdp = self.effective(group).0;
        let width = crate::chrome::remote_desktop_pane::parse_rdp_dimension_draft(
            &UiInputRegistry::value(input_owner, WIDTH, cx),
        )
        .map(u32::from);
        let height = crate::chrome::remote_desktop_pane::parse_rdp_dimension_draft(
            &UiInputRegistry::value(input_owner, HEIGHT, cx),
        )
        .map(u32::from);
        netcatty_domain::remote_desktop::has_valid_rdp_fixed_resolution(rdp.resolution_mode, width, height)
    }

    pub fn apply(&self, input_owner: gpui_kit::WindowId, old: &Self, host: &mut Host, rdp: bool, vnc: bool, cx: &App) {
        // Copy edited fields only. Preserve inherited values, extra keys and each protocol's credentials.
        macro_rules! edited {
            ($dest:ident, $kind:ident, $($field:ident),+) => {$(if self.$kind.$field != old.$kind.$field {
                $dest.$field = self.$kind.$field;
            })+};
        }
        if rdp {
            let r = host.rdp_config.get_or_insert_with(Default::default);
            edited!(
                r,
                rdp,
                resolution_mode,
                security_mode,
                color_depth,
                audio_enabled,
                clipboard_sync,
                clipboard_files_enabled,
                ignore_cert_errors,
                windows_tls
            );
            edited!(r, rdp, width, height);
            for ((key, _), (previous, target)) in ADVANCED.iter().zip([
                (&old.rdp.load_balance_info, &mut r.load_balance_info),
                (&old.rdp.alternate_shell, &mut r.alternate_shell),
                (&old.rdp.shell_working_dir, &mut r.shell_working_dir),
            ]) {
                let value = UiInputRegistry::value(input_owner, key, cx);
                if previous.as_deref().unwrap_or_default() != value {
                    *target = (!value.is_empty()).then_some(value);
                }
            }
        }
        if vnc {
            let v = host.vnc_config.get_or_insert_with(Default::default);
            edited!(
                v,
                vnc,
                scaling_mode,
                quality,
                compression_level,
                view_only,
                shared_session,
                clipboard_sync,
                show_remote_cursor
            );
        }
    }
}

fn toggle(input_owner: gpui_kit::WindowId,
    ui: &UiTokens,
    messages: Messages,
    key: &'static str,
    hint: &'static str,
    value: bool,
    set: fn(&mut DesktopSettings, bool),
) -> Div {
    help_setting_row(
        ui,
        messages.text(key),

        Some(messages.text(hint)),
        NcSwitch::new(key, value, ui).on_change(move |next, _, cx| {
            HostAsideInteractiveState::update(input_owner, cx, |s| set(&mut s.desktop, next))
        }),
    )
}

fn choice<T: Copy + PartialEq + 'static>(input_owner: gpui_kit::WindowId,
    ui: &UiTokens,
    messages: Messages,
    key: &'static str,
    value: T,
    choices: &'static [(T, &'static str)],
    set: fn(&mut DesktopSettings, T),
) -> Div {
    let label = |key: &'static str| {
        if key.ends_with("-bit") {
            key
        } else {
            messages.text(key)
        }
    };
    let selected = choices.iter().find(|(v, _)| *v == value).unwrap().1;
    help_setting_row(
        ui,
        messages.text(key),
        None,
        div().w(px(176.)).child(host_choice(
            key,
            32.,
            selected.into(),
            choices
                .iter()
                .map(|(_, key)| (key.to_string(), label(key).to_string()))
                .collect(),
            ui,
            move |key, _, cx| {
                if let Some((next, _)) = choices.iter().find(|(_, name)| *name == key) {
                    HostAsideInteractiveState::update(input_owner, cx, |s| set(&mut s.desktop, *next))
                }
            },
        )),
    )
}
fn slider(input_owner: gpui_kit::WindowId,
    ui: &UiTokens,
    messages: Messages,
    key: &'static str,
    value: u8,
    set: fn(&mut DesktopSettings, u8),
) -> Div {
    help_setting_row(
        ui,
        messages.text(key),
        None,
        div()
            .w(px(176.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div().flex_1().min_w_0().child(
                    NcSlider::new(key, value.into(), 0., 9., ui)
                        .step(1.)
                        .on_change(move |next, _, cx| {
                            HostAsideInteractiveState::update(input_owner, cx, |s| {
                                set(&mut s.desktop, next.round() as u8)
                            })
                        }),
                ),
            )
            .child(
                div()
                    .w(px(36.))
                    .text_xs()
                    .text_center()
                    .child(format!("{value}/9")),
            ),
    )
}

pub fn render(input_owner: gpui_kit::WindowId,
    draft: &DesktopSettings,
    protocol: HostProtocol,
    standalone: bool,
    group: &GroupConfig,
    ui: &UiTokens,
    cx: &App,
) -> Div {
    let m = Messages::current(cx);
    let mut rows = div().w_full().flex().flex_col().gap(px(8.));
    let (rdp, vnc) = draft.effective(group);
    let rdp = netcatty_domain::remote_desktop::normalize_rdp_config(Some(&rdp));
    let vnc = netcatty_domain::remote_desktop::normalize_vnc_config(Some(&vnc));
    if protocol == HostProtocol::Vnc {
        rows = rows.child(choice(input_owner,
            ui,
            m,
            "hostDetails.vnc.scalingMode",
            vnc.scaling_mode.unwrap_or(VncScalingMode::Fit),
            &[
                (VncScalingMode::Fit, "hostDetails.vnc.scalingMode.fit"),
                (VncScalingMode::Actual, "hostDetails.vnc.scalingMode.actual"),
                (
                    VncScalingMode::Stretch,
                    "hostDetails.vnc.scalingMode.stretch",
                ),
                (
                    VncScalingMode::Dynamic,
                    "hostDetails.vnc.scalingMode.dynamic",
                ),
            ],
            |s, v| s.vnc.scaling_mode = Some(v),
        ));
        if standalone {
            rows = rows.child(slider(input_owner,
                ui,
                m,
                "hostDetails.vnc.quality",
                vnc.quality.unwrap_or(6),
                |s, v| s.vnc.quality = Some(v),
            ));
            rows = rows.child(slider(input_owner,
                ui,
                m,
                "hostDetails.vnc.compression",
                vnc.compression_level.unwrap_or(2),
                |s, v| s.vnc.compression_level = Some(v),
            ));
        }
        rows = rows.child(toggle(input_owner,
            ui,
            m,
            "hostDetails.vnc.viewOnly",
            "hostDetails.vnc.viewOnlyDesc",
            vnc.view_only.unwrap_or(false),
            |s, v| s.vnc.view_only = Some(v),
        ));
        if standalone {
            rows = rows.child(toggle(input_owner,
                ui,
                m,
                "hostDetails.vnc.sharedSession",
                "hostDetails.vnc.sharedSessionDesc",
                vnc.shared_session.unwrap_or(true),
                |s, v| s.vnc.shared_session = Some(v),
            ));
            rows = rows.child(toggle(input_owner,
                ui,
                m,
                "hostDetails.vnc.clipboard",
                "hostDetails.vnc.clipboardDesc",
                vnc.clipboard_sync.unwrap_or(true),
                |s, v| s.vnc.clipboard_sync = Some(v),
            ));
            rows = rows.child(toggle(input_owner,
                ui,
                m,
                "hostDetails.vnc.showRemoteCursor",
                "hostDetails.vnc.showRemoteCursorDesc",
                vnc.show_remote_cursor.unwrap_or(true),
                |s, v| s.vnc.show_remote_cursor = Some(v),
            ));
        }
        return rows;
    }
    rows = rows.child(choice(input_owner,
        ui,
        m,
        "hostDetails.rdp.resolutionMode",
        rdp.resolution_mode.unwrap_or(RdpResolutionMode::Dynamic),
        &[
            (
                RdpResolutionMode::Dynamic,
                "hostDetails.rdp.resolutionMode.dynamic",
            ),
            (RdpResolutionMode::Fit, "hostDetails.rdp.resolutionMode.fit"),
            (
                RdpResolutionMode::Fixed,
                "hostDetails.rdp.resolutionMode.fixed",
            ),
        ],
        |s, v| s.rdp.resolution_mode = Some(v),
    ));
    if rdp.resolution_mode == Some(RdpResolutionMode::Fixed) {
        rows = rows.child(
            div().flex().gap(px(8.)).children(
                [
                    (WIDTH, "hostDetails.rdp.width"),
                    (HEIGHT, "hostDetails.rdp.height"),
                ]
                .map(|(id, key)| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(help_setting_row(
                            ui,
                            m.text(key),
                            None,
                            div()
                                .debug_selector(move || id.to_string())
                                .w(px(80.))
                                .child(
                                    NcRegisteredInput::new(id, "", "", ui)
                                        .size(NcInputSize::HostPort)
                                        .monospace(true),
                                ),
                        ))
                        .when(
                            crate::chrome::remote_desktop_pane::parse_rdp_dimension_draft(
                                &UiInputRegistry::value(input_owner, id, cx),
                            )
                            .is_none(),
                            |el| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .text_color(ui.destructive)
                                        .child(m.text("hostDetails.rdp.dimensionHint")),
                                )
                            },
                        )
                }),
            ),
        );
    }
    if standalone {
        rows = rows.child(choice(input_owner,
            ui,
            m,
            "hostDetails.rdp.colorDepth",
            rdp.color_depth.unwrap_or(32),
            &[(32, "32-bit"), (24, "24-bit"), (16, "16-bit")],
            |s, v| s.rdp.color_depth = Some(v),
        ));
        rows = rows.child(toggle(input_owner,
            ui,
            m,
            "hostDetails.rdp.audio",
            "hostDetails.rdp.audioDesc",
            rdp.audio_enabled.unwrap_or(true),
            |s, v| s.rdp.audio_enabled = Some(v),
        ));
        rows = rows.child(toggle(input_owner,
            ui,
            m,
            "hostDetails.rdp.clipboard",
            "hostDetails.rdp.clipboardDesc",
            rdp.clipboard_sync.unwrap_or(true),
            |s, v| s.rdp.clipboard_sync = Some(v),
        ));
        if rdp.clipboard_sync.unwrap_or(true) {
            rows = rows.child(toggle(input_owner,
                ui,
                m,
                "hostDetails.rdp.clipboardFiles",
                "hostDetails.rdp.clipboardFilesDesc",
                rdp.clipboard_files_enabled.unwrap_or(true),
                |s, v| s.rdp.clipboard_files_enabled = Some(v),
            ));
        }
    }
    rows = rows.child(choice(input_owner,
        ui,
        m,
        "hostDetails.rdp.securityMode",
        rdp.security_mode.unwrap_or(RdpSecurityMode::Auto),
        &[
            (RdpSecurityMode::Auto, "hostDetails.rdp.securityMode.auto"),
            (RdpSecurityMode::Nla, "hostDetails.rdp.securityMode.nla"),
            (RdpSecurityMode::Tls, "hostDetails.rdp.securityMode.tls"),
            (RdpSecurityMode::Rdp, "hostDetails.rdp.securityMode.rdp"),
        ],
        |s, v| s.rdp.security_mode = Some(v),
    ));
    #[cfg(windows)]
    if matches!(rdp.security_mode, None | Some(RdpSecurityMode::Auto | RdpSecurityMode::Nla)) {
        rows = rows.child(toggle(input_owner,
            ui,
            m,
            "hostDetails.rdp.windowsTls",
            "hostDetails.rdp.windowsTlsDesc",
            rdp.windows_tls.unwrap_or(false),
            |s, v| s.rdp.windows_tls = Some(v),
        ));
    }
    if !standalone {
        rows = rows.child(toggle(input_owner,
            ui,
            m,
            "hostDetails.rdp.audio",
            "hostDetails.rdp.audioDesc",
            rdp.audio_enabled.unwrap_or(true),
            |s, v| s.rdp.audio_enabled = Some(v),
        ));
        return rows;
    }
    rows = rows.child(toggle(input_owner,
        ui,
        m,
        "hostDetails.rdp.ignoreCertErrors",
        "hostDetails.rdp.ignoreCertErrorsDesc",
        rdp.ignore_cert_errors.unwrap_or(false),
        |s, v| s.rdp.ignore_cert_errors = Some(v),
    ));

    rows.child(
        NcButton::new("host-rdp-advanced", ui)
            .variant(NcButtonVariant::Ghost)
            .label(m.text("hostDetails.rdp.advanced"))
            .on_click(move |_, _, cx| {
                HostAsideInteractiveState::update(input_owner, cx, |s| s.desktop.advanced = !s.desktop.advanced)
            }),
    )
    .when(draft.advanced, |rows| {
        rows.children(ADVANCED.map(|(id, key)| {
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(m.text(key))
                .child(NcRegisteredInput::new(id, "", "", ui).size(NcInputSize::HostField))
        }))
    })
}
