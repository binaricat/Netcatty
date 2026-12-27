//! SSH file transfer defaults from HostDetailsConnectionSections.
use super::*;
use netcatty_domain::models::{SftpFileProtocol as Protocol, SftpFilenameEncoding as Encoding};

pub(super) fn section(
    owner: WindowId,
    ui: &UiTokens,
    draft: &HostAsideInteractiveState,
    password_entered: bool,
    m: netcatty_ui::i18n::Messages,
) -> impl IntoElement {
    let protocol = draft.sftp_file_protocol.unwrap_or(Protocol::Auto);
    let encoding = draft.sftp_encoding.unwrap_or_default();
    let sudo = draft.sftp_sudo.unwrap_or(false);
    let identity_password = draft.ssh_login_identities.iter().any(|item| {
        draft.selected_identity_id.as_deref() == Some(item.id.as_str()) && item.has_password
    });
    let protocol_select = host_choice(
        "host-sftp-protocol",
        32.,
        match protocol {
            Protocol::Auto => "auto",
            Protocol::Sftp => "sftp",
            Protocol::Scp => "scp",
        }
        .into(),
        vec![
            (
                "auto".into(),
                m.text("hostDetails.sftp.fileProtocol.auto").into(),
            ),
            (
                "sftp".into(),
                m.text("hostDetails.sftp.fileProtocol.sftp").into(),
            ),
            (
                "scp".into(),
                m.text("hostDetails.sftp.fileProtocol.scp").into(),
            ),
        ],
        ui,
        move |key, _, cx| {
            let next = match key {
                "sftp" => Protocol::Sftp,
                "scp" => Protocol::Scp,
                _ => Protocol::Auto,
            };
            HostAsideInteractiveState::update(owner, cx, |d| {
                if next != protocol {
                    d.sftp_file_protocol = Some(next);
                    if next == Protocol::Scp && d.sftp_sudo == Some(true) {
                        d.sftp_sudo = Some(false);
                    }
                }
            });
        },
    );
    let encoding_select = host_choice(
        "host-sftp-encoding",
        32.,
        encoding.as_str().into(),
        vec![
            ("auto".into(), m.text("sftp.encoding.auto").into()),
            ("utf-8".into(), m.text("sftp.encoding.utf8").into()),
            ("gb18030".into(), m.text("sftp.encoding.gb18030").into()),
        ],
        ui,
        move |key, _, cx| {
            let next = match key {
                "utf-8" => Encoding::Utf8,
                "gb18030" => Encoding::Gb18030,
                _ => Encoding::Auto,
            };
            if next != encoding {
                HostAsideInteractiveState::update(owner, cx, |d| d.sftp_encoding = Some(next));
            }
        },
    )
    // An imported named encoding is still honored until explicitly changed.
    .trigger_title(
        matches!(encoding, Encoding::Named(_)).then(|| encoding.display_label().to_owned()),
    );
    NcSectionCard::new(m.text("hostDetails.section.sftp"), ui)
        .icon(IconName::FolderLock)
        .child(host_details::help_setting_row(
            ui,
            m.text("hostDetails.sftp.fileProtocol"),
            Some(m.text("hostDetails.sftp.fileProtocol.desc")),
            div().w(px(128.)).child(protocol_select),
        ))
        .child(host_details::help_setting_row(
            ui,
            m.text("hostDetails.sftp.sudo"),
            Some(m.text("hostDetails.sftp.sudo.desc")),
            NcSwitch::new("host-sftp-sudo", sudo, ui)
                .size(NcSwitchSize::Standard)
                .disabled(protocol == Protocol::Scp)
                .on_change(move |next, _, cx| {
                    HostAsideInteractiveState::update(owner, cx, |d| {
                        if d.sftp_file_protocol != Some(Protocol::Scp) {
                            d.sftp_sudo = Some(next);
                        }
                    })
                }),
        ))
        .when(sudo && !password_entered && !identity_password, |card| {
            card.child(
                div()
                    .debug_selector(|| "host-sftp-password-warning".into())
                    .text_size(px(12.))
                    .text_color(rgb(0xf59e0b))
                    .child(m.text("hostDetails.sftp.sudo.passwordWarning")),
            )
        })
        .child(host_details::help_setting_row(
            ui,
            m.text("hostDetails.sftp.encoding"),
            Some(m.text("hostDetails.sftp.encoding.desc")),
            div().w(px(128.)).child(encoding_select),
        ))
}
