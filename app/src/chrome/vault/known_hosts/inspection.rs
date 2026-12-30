use super::*;
use chrono::{DateTime, Datelike, Local, NaiveDate, Timelike, Utc};
use netcatty_domain::models::RemoteDesktopCert;

#[derive(Clone, Debug, Default)]
pub struct CertificateDetails {
    pub(super) protocol: String,
    pub(super) issuer: String,
    from: String,
    until: String,
    pub(super) expiry: Option<i64>,
    pub(super) trusted: i64,
    seen: Option<i64>,
}

fn expiry_ms(value: &str) -> Option<i64> {
    if let Ok(t) =
        DateTime::parse_from_rfc3339(value).or_else(|_| DateTime::parse_from_rfc2822(value))
    {
        return Some(t.timestamp_millis());
    }
    let date = NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()?;
    Some(date.and_hms_opt(0, 0, 0)?.and_utc().timestamp_millis())
}

impl From<&RemoteDesktopCert> for CertificateDetails {
    fn from(c: &RemoteDesktopCert) -> Self {
        let text = |key: &str| {
            c.extras
                .get(key)
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_owned()
        };
        let mut until = text("validTo");
        let expiry = if until.is_empty() {
            c.expires_at
                .and_then(DateTime::from_timestamp_millis)
                .map(|t| {
                    until = t.to_rfc3339();
                    t.timestamp_millis()
                })
        } else {
            expiry_ms(&until)
        };
        Self {
            protocol: c.protocol.clone(),
            issuer: text("issuer"),
            from: text("validFrom"),
            until,
            expiry,
            trusted: c.trusted_at,
            seen: c.extras.get("lastSeenAt").and_then(|v| v.as_i64()),
        }
    }
}

impl CertificateDetails {
    pub(super) fn icon(&self) -> HostProtocol {
        if self.protocol.eq_ignore_ascii_case("vnc") {
            HostProtocol::Vnc
        } else {
            HostProtocol::Rdp
        }
    }

    pub(super) fn badge_label(&self) -> &'static str {
        if self.icon() == HostProtocol::Vnc {
            "VNC"
        } else {
            "RDP"
        }
    }
}

fn colors(
    details: &CertificateDetails,
    ui: &UiTokens,
) -> crate::chrome::protocol_visuals::ProtocolColors {
    let mut palette = crate::chrome::protocol_visuals::protocol_colors(details.icon());
    if !ui.is_dark {
        palette.badge_fg = rgb(if details.icon() == HostProtocol::Vnc {
            0x0d9488
        } else {
            0x2563eb
        })
        .into();
    }
    palette
}

pub(super) fn protocol_badge(details: &CertificateDetails, ui: &UiTokens) -> Div {
    let palette = colors(details, ui);
    div()
        .flex_shrink_0()
        .px(px(6.))
        .rounded(px(6.))
        .border_1()
        .border_color(palette.badge_border)
        .bg(palette.badge_bg)
        .text_color(palette.badge_fg)
        .text_size(px(10.))
        .line_height(px(16.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(details.badge_label())
}

pub(super) fn protocol_icon(
    details: &CertificateDetails,
    size: f32,
    icon_size: f32,
    ui: &UiTokens,
) -> Div {
    let palette = colors(details, ui);
    div()
        .flex_shrink_0()
        .size(px(size))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(if size > 28. { 12. } else { 8. }))
        .bg(palette.badge_bg)
        .child(render_protocol_icon(
            details.icon(),
            icon_size,
            palette.badge_fg,
        ))
}

// RemoteDesktopCertList.formatTimestamp uses short month, numeric day and
// two-digit local time. Only trust and last-seen use the local zone: validity
// strings must remain as supplied by the certificate.
fn timestamp(ts: i64, locale: &str) -> String {
    let Some(t) = DateTime::from_timestamp_millis(ts).filter(|_| ts != 0) else {
        return "—".into();
    };
    let t = t.with_timezone(&Local);
    let index = t.month0() as usize;
    match locale {
        "zh-CN" | "ja" => t.format("%Y年%-m月%-d日 %H:%M").to_string(),
        "zh-TW" => format!(
            "{} {}{}",
            t.format("%Y年%-m月%-d日"),
            if t.hour() < 12 { "上午" } else { "下午" },
            t.format("%I:%M")
        ),
        "es" => {
            let month = [
                "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic",
            ][index];
            format!("{} {month} {}", t.day(), t.format("%Y, %H:%M"))
        }
        "ru" => {
            let month = [
                "янв.",
                "февр.",
                "мар.",
                "апр.",
                "мая",
                "июн.",
                "июл.",
                "авг.",
                "сент.",
                "окт.",
                "нояб.",
                "дек.",
            ][index];
            format!("{} {month} {}", t.day(), t.format("%Y г., %H:%M"))
        }
        "ar" => {
            let month = [
                "يناير",
                "فبراير",
                "مارس",
                "أبريل",
                "مايو",
                "يونيو",
                "يوليو",
                "أغسطس",
                "سبتمبر",
                "أكتوبر",
                "نوفمبر",
                "ديسمبر",
            ][index];
            format!(
                "{} {month} {} {}",
                t.day(),
                t.format("%Y، %I:%M"),
                if t.hour() < 12 { "ص" } else { "م" }
            )
        }
        _ => t.format("%b %-d, %Y, %I:%M %p").to_string(),
    }
}

pub(super) fn dialog<V: 'static>(
    cert: &RdCertItem,
    copied: bool,
    controls: &[FocusHandle; 5],
    ui: &UiTokens,
    action: impl Fn(&mut V, KnownHostsAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> NcDialog {
    let m = netcatty_ui::i18n::Messages::current(cx);
    let d = &cert.details;
    let expired = d
        .expiry
        .is_some_and(|ts| ts < Utc::now().timestamp_millis());
    let amber: Hsla = rgb(if ui.is_dark { 0xfcd34d } else { 0xb45309 }).into();
    let amber_base: Hsla = rgb(0xf59e0b).into();
    let mono = if cfg!(target_os = "macos") {
        "Menlo"
    } else {
        MONO_FONT_FAMILY
    };
    let mut grid = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.))
        .rounded(px(8.))
        .border_1()
        .border_color(ui.border.alpha(0.6))
        .bg(ui.background.alpha(0.6))
        .p(px(12.))
        .text_size(px(11.))
        .line_height(px(15.125));
    for (key, value, icon, fixed_width) in [
        (
            "knownHosts.certs.detail.subject",
            cert.subject.clone(),
            Some(IconName::Server),
            true,
        ),
        (
            "knownHosts.certs.detail.issuer",
            d.issuer.clone(),
            Some(IconName::Shield),
            true,
        ),
        (
            "knownHosts.certs.detail.validFrom",
            d.from.clone(),
            Some(IconName::Calendar),
            false,
        ),
        (
            "knownHosts.certs.detail.validTo",
            d.until.clone(),
            Some(IconName::Calendar),
            false,
        ),
        (
            "knownHosts.certs.detail.trustedAt",
            timestamp(d.trusted, m.locale()),
            None,
            false,
        ),
        (
            "knownHosts.certs.detail.lastSeen",
            timestamp(d.seen.unwrap_or_default(), m.locale()),
            None,
            false,
        ),
    ] {
        grid = grid.child(
            div()
                .flex()
                .items_start()
                .gap(px(12.))
                .w_full()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .w(px(110.))
                        .flex_shrink_0()
                        .text_color(ui.muted_foreground)
                        .when_some(icon, |d, i| d.child(Icon::new(i).size(px(11.))))
                        .child(div().min_w_0().flex_1().child(m.text(key))),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .text_color(ui.foreground)
                        .when(fixed_width, |d| d.font_family(mono))
                        .when(expired && key == "knownHosts.certs.detail.validTo", |d| {
                            d.font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(if ui.is_dark { 0xfbbf24 } else { 0xd97706 }))
                        })
                        .child(if value.is_empty() {
                            "—".into()
                        } else {
                            value
                        }),
                ),
        );
    }
    let weak = cx.entity().downgrade();
    let dispatch = move |a, w: &mut Window, cx: &mut App| {
        if let Some(view) = weak.upgrade() {
            view.update(cx, |v, cx| action(v, a, w, cx));
        }
    };
    let dismiss = dispatch.clone();
    let revoke = dispatch.clone();
    let id = cert.id.clone();
    let copy_id = id.clone();
    let copy_action = dispatch.clone();
    let copy = move |w: &mut Window, cx: &mut App| {
        copy_action(KnownHostsAction::CopyCertificate(copy_id.clone()), w, cx)
    };
    let key_copy = copy.clone();
    let keyboard = dispatch.clone();
    let key_id = id.clone();
    let focus = controls.clone();
    let select = controls[2].clone();
    let selection = ui.foreground.alpha(0.16);
    let host = format_host_port(&cert.hostname, cert.port);
    let title = div()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(protocol_icon(d, 28., 16., ui))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(18.))
                .line_height(px(22.5))
                .font_weight(FontWeight::SEMIBOLD)
                .child(host.clone()),
        )
        .child(protocol_badge(d, ui));
    NcDialog::new("rdc-inspect", "", ui)
        .accessibility_label(host)
        .backdrop_alpha(0.)
        .dismiss_on_escape(false)
        .confirm_keyboard(&controls[0], move |ev, w, cx| {
            let i = focus.iter().position(|h| h.is_focused(w)).unwrap_or(0);
            match ev.keystroke.key.as_str() {
                "tab" => w.focus(
                    &focus[(i + if ev.keystroke.modifiers.shift { 4 } else { 1 }) % 5],
                    cx,
                ),
                "c" if i == 2
                    && (ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform) =>
                {
                    key_copy(w, cx)
                }
                "enter" | "space" if i == 1 || i == 2 => key_copy(w, cx),
                "enter" | "space" if i == 3 => {
                    keyboard(KnownHostsAction::RequestDeleteRdCert(key_id.clone()), w, cx)
                }
                "enter" | "space" | "escape" => keyboard(KnownHostsAction::Inspect(None), w, cx),
                _ => return,
            }
            w.prevent_default();
            cx.stop_propagation();
        })
        .shadcn_layout()
        .width(520.)
        .scroll_within_viewport(16.)
        .title_prefix(title)
        .description(m.text("knownHosts.certs.detail.subtitle"))
        .on_dismiss(move |w, cx| dismiss(KnownHostsAction::Inspect(None), w, cx))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .w_full()
                .when(expired, |body| {
                    body.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(amber_base.alpha(0.35))
                            .px(px(12.))
                            .py(px(8.))
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .bg(amber_base.alpha(0.10))
                            .text_color(amber)
                            .child(Icon::new(IconName::TriangleAlert).size(px(14.)))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .child(m.text("knownHosts.certs.expiredNotice")),
                            ),
                    )
                })
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(ui.border.alpha(0.7))
                        .bg(ui.secondary.alpha(0.45))
                        .p(px(12.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .flex()
                                        .min_w_0()
                                        .items_center()
                                        .gap(px(6.))
                                        .text_size(px(11.))
                                        .line_height(px(15.125))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(ui.muted_foreground)
                                        .child(
                                            Icon::new(IconName::FingerprintPattern)
                                                .size(px(13.))
                                                .text_color(ui.primary),
                                        )
                                        .child(m.text("knownHosts.certs.detail.fingerprint")),
                                )
                                .child(
                                    NcButton::new("rdc-copy", ui)
                                        .track_focus(&controls[1])
                                        .size(NcButtonSize::Xs)
                                        .height(px(24.))
                                        .font_size(px(11.))
                                        .gap_px(px(4.))
                                        .variant(NcButtonVariant::Ghost)
                                        .icon(if copied {
                                            IconName::Check
                                        } else {
                                            IconName::Copy
                                        })
                                        .icon_size(px(12.))
                                        .label(m.text(if copied {
                                            "knownHosts.certs.copied"
                                        } else {
                                            "knownHosts.certs.action.copyFingerprint"
                                        }))
                                        .on_click(move |_, w, cx| copy(w, cx)),
                                ),
                        )
                        .child(
                            div()
                                .id("rdc-fingerprint")
                                .track_focus(&select)
                                .cursor_pointer()
                                .focus(move |s| s.bg(selection))
                                .on_click(move |_, w, cx| w.focus(&select, cx))
                                .font_family(mono)
                                .text_size(px(11.))
                                .line_height(px(20.))
                                .child(cert.sha256.clone()),
                        ),
                )
                .child(grid),
        )
        .footer(
            div()
                .w_full()
                .flex()
                .justify_end()
                .gap(px(8.))
                .child(
                    NcButton::new("rdc-revoke", ui)
                        .size(NcButtonSize::Sm)
                        .gap_px(px(6.))
                        .icon(IconName::Trash)
                        .icon_size(px(13.))
                        .track_focus(&controls[3])
                        .variant(NcButtonVariant::Destructive)
                        .label(m.text("knownHosts.certs.action.revoke"))
                        .on_click(move |_, w, cx| {
                            revoke(KnownHostsAction::RequestDeleteRdCert(id.clone()), w, cx)
                        }),
                )
                .child(
                    NcButton::new("rdc-close", ui)
                        .size(NcButtonSize::Sm)
                        .track_focus(&controls[4])
                        .variant(NcButtonVariant::Outline)
                        .label(m.text("common.close"))
                        .on_click(move |_, w, cx| dispatch(KnownHostsAction::Inspect(None), w, cx)),
                ),
        )
}

#[::core::prelude::v1::test]
fn certificate_expiry_respects_offsets_and_rejects_invalid_dates() {
    assert_eq!(expiry_ms("1970-01-01T01:00:01+01:00"), Some(1000));
    assert_eq!(expiry_ms("1970-01-02"), Some(86400000));
    assert_eq!(expiry_ms("2025-02-29"), None);
    assert_eq!(expiry_ms(""), None);
}

impl From<crate::chrome::remote_desktop_pane::known_certs::KnownRemoteDesktopCertEntry>
    for RdCertItem
{
    fn from(
        entry: crate::chrome::remote_desktop_pane::known_certs::KnownRemoteDesktopCertEntry,
    ) -> Self {
        let cert = entry.record;
        let until = cert.valid_to.unwrap_or_default();
        let details = CertificateDetails {
            protocol: entry.protocol.as_str().into(),
            issuer: cert.issuer.unwrap_or_default(),
            from: cert.valid_from.unwrap_or_default(),
            expiry: expiry_ms(&until),
            until: until.clone(),
            trusted: cert.trusted_at.min(i64::MAX as u64) as i64,
            seen: i64::try_from(cert.last_seen_at)
                .ok()
                .filter(|value| *value > 0),
        };
        Self {
            id: entry.key,
            hostname: entry.host,
            port: entry.port,
            subject: cert.subject.unwrap_or_default(),
            sha256: cert.fingerprint_sha256,
            expires: until,
            details,
        }
    }
}
