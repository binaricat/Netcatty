//! Official protocol icons, colors, and badges (`protocolVisuals.tsx`,
//! `icons/RemoteDesktopIcons.tsx`, `HostRemoteDesktopIndicators.tsx`).
//!
//! Uses official custom `RdpProtocolIcon` (`icons/rdp-protocol.svg`) and
//! `VncProtocolIcon` (`icons/vnc-protocol.svg`) rather than generic Lucide substitutes.

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::*;

/// Official host connection protocols (`types/models.ts`, `protocolVisuals.tsx`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HostProtocol {
    Ssh,
    Mosh,
    Et,
    Telnet,
    Rdp,
    Vnc,
    Serial,
    Local,
    Plugin,
}

impl HostProtocol {
    pub fn from_name(value:&str)->Option<Self>{
        if value.starts_with("plugin:") { return Some(Self::Plugin); }
        [Self::Ssh,Self::Mosh,Self::Et,Self::Telnet,Self::Rdp,Self::Vnc,Self::Local,Self::Serial].into_iter().find(|p|p.as_str()==value)
    }
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ssh => "ssh",
            Self::Mosh => "mosh",
            Self::Et => "et",
            Self::Telnet => "telnet",
            Self::Rdp => "rdp",
            Self::Vnc => "vnc",
            Self::Serial => "serial",
            Self::Local => "local",
            Self::Plugin => "plugin",
        }
    }

    pub const fn badge_label(self) -> &'static str {
        match self {
            Self::Ssh => "SSH",
            Self::Mosh => "Mosh",
            Self::Et => "ET",
            Self::Telnet => "Telnet",
            Self::Rdp => "RDP",
            Self::Vnc => "VNC",
            Self::Serial => "Serial",
            Self::Local => "Local",
            Self::Plugin => "Plugin",
        }
    }

    pub const fn default_port(self) -> u16 {
        match self {
            Self::Ssh | Self::Mosh => 22,
            Self::Et => 2022,
            Self::Telnet => 23,
            Self::Rdp => 3389,
            Self::Vnc => 5900,
            Self::Serial | Self::Local | Self::Plugin => 0,
        }
    }

    pub const fn is_remote_desktop(self) -> bool {
        matches!(self, Self::Rdp | Self::Vnc)
    }
}

// Tailwind palette hex constants matching `protocolVisuals.tsx` (dark mode):
pub const SKY_500: u32 = 0x0ea5e9;
pub const SKY_400: u32 = 0x38bdf8;
pub const VIOLET_500: u32 = 0x8b5cf6;
pub const VIOLET_400: u32 = 0xa78bfa;
pub const EMERALD_500: u32 = 0x10b981;
pub const EMERALD_400: u32 = 0x34d399;
pub const AMBER_500: u32 = 0xf59e0b;
pub const AMBER_400: u32 = 0xfbbf24;
pub const BLUE_500: u32 = 0x3b82f6;
pub const BLUE_400: u32 = 0x60a5fa;
pub const TEAL_500: u32 = 0x14b8a6;
pub const TEAL_400: u32 = 0x2dd4bf;
pub const ROSE_500: u32 = 0xf43f5e;

#[derive(Debug, Clone, Copy)]
pub struct ProtocolColors {
    pub accent: Hsla,
    pub badge_fg: Hsla,
    pub badge_bg: Hsla,
    pub badge_border: Hsla,
}

/// Exact dark-mode color mapping from `netcatty-ref/components/protocolVisuals.tsx`.
pub fn protocol_colors(protocol: HostProtocol) -> ProtocolColors {
    match protocol {
        HostProtocol::Ssh => {
            let base: Hsla = rgb(SKY_500).into();
            ProtocolColors {
                accent: base,
                badge_fg: rgb(SKY_400).into(),
                badge_bg: base.alpha(0.10),
                badge_border: base.alpha(0.20),
            }
        }
        HostProtocol::Mosh | HostProtocol::Plugin => {
            let base: Hsla = rgb(VIOLET_500).into();
            ProtocolColors {
                accent: base,
                badge_fg: rgb(VIOLET_400).into(),
                badge_bg: base.alpha(0.10),
                badge_border: base.alpha(0.20),
            }
        }
        HostProtocol::Et => {
            let base: Hsla = rgb(EMERALD_500).into();
            ProtocolColors {
                accent: base,
                badge_fg: rgb(EMERALD_400).into(),
                badge_bg: base.alpha(0.10),
                badge_border: base.alpha(0.20),
            }
        }
        HostProtocol::Telnet | HostProtocol::Serial => {
            let base: Hsla = rgb(AMBER_500).into();
            ProtocolColors {
                accent: base,
                badge_fg: rgb(AMBER_400).into(),
                badge_bg: base.alpha(0.10),
                badge_border: base.alpha(0.20),
            }
        }
        HostProtocol::Rdp => {
            let base: Hsla = rgb(BLUE_500).into();
            ProtocolColors {
                accent: base,
                badge_fg: rgb(BLUE_400).into(),
                badge_bg: base.alpha(0.12),
                badge_border: base.alpha(0.25),
            }
        }
        HostProtocol::Vnc => {
            let base: Hsla = rgb(TEAL_500).into();
            ProtocolColors {
                accent: base,
                badge_fg: rgb(TEAL_400).into(),
                badge_bg: base.alpha(0.12),
                badge_border: base.alpha(0.25),
            }
        }
        HostProtocol::Local => {
            let base: Hsla = rgb(EMERALD_500).into();
            ProtocolColors {
                accent: base,
                badge_fg: rgb(EMERALD_400).into(),
                badge_bg: base.alpha(0.12),
                badge_border: base.alpha(0.25),
            }
        }
    }
}

fn desktop_icon(protocol: HostProtocol, size: f32, color: Hsla) -> Svg {
    let path = match protocol {
        HostProtocol::Rdp => "icons/rdp-protocol.svg",
        HostProtocol::Vnc => "icons/vnc-protocol.svg",
        _ => unreachable!("desktop badges only render RDP and VNC icons"),
    };
    svg().path(path).size(px(size)).flex_shrink_0().text_color(color)
}

/// Render the official protocol icon glyph (`RdpProtocolIcon` / `VncProtocolIcon`
/// custom SVGs, or exact Lucide glyphs for SSH/Mosh/ET/Telnet/Serial/Local).
pub fn render_protocol_icon(protocol: HostProtocol, size_px: f32, color: Hsla) -> AnyElement {
    match protocol {
        HostProtocol::Rdp | HostProtocol::Vnc => desktop_icon(protocol, size_px, color).into_any_element(),
        HostProtocol::Ssh => Icon::new(IconName::Shield)
            .size(px(size_px))
            .text_color(color)
            .into_any_element(),
        HostProtocol::Mosh => Icon::new(IconName::Radio)
            .size(px(size_px))
            .text_color(color)
            .into_any_element(),
        HostProtocol::Et => Icon::new(IconName::Link2)
            .size(px(size_px))
            .text_color(color)
            .into_any_element(),
        HostProtocol::Telnet => Icon::new(IconName::Terminal)
            .size(px(size_px))
            .text_color(color)
            .into_any_element(),
        HostProtocol::Plugin => Icon::new(IconName::Puzzle)
            .size(px(size_px))
            .text_color(color)
            .into_any_element(),
        HostProtocol::Serial => Icon::new(IconName::Usb)
            .size(px(size_px))
            .text_color(color)
            .into_any_element(),
        HostProtocol::Local => Icon::new(IconName::SquareTerminal)
            .size(px(size_px))
            .text_color(color)
            .into_any_element(),
    }
}

/// Official `HostRemoteDesktopIndicators` inline glyph (blue-400 for RDP, teal-400 for VNC).
pub fn render_remote_desktop_indicator(protocol: HostProtocol, size_px: f32) -> Option<AnyElement> {
    if !protocol.is_remote_desktop() {
        return None;
    }
    let colors = protocol_colors(protocol);
    Some(render_protocol_icon(protocol, size_px, colors.badge_fg))
}

#[derive(Debug, Clone, Copy, Default)]
pub struct CompanionDesktops {
    rdp: bool,
    vnc: bool,
}

impl CompanionDesktops {
    pub fn from_host(host: &netcatty_domain::models::Host) -> Self {
        let primary = host.protocol.as_ref().map_or("ssh", |p| p.as_str());
        let supports = !matches!(primary, "local" | "serial") && !primary.starts_with("plugin:");
        Self {
            rdp: supports
                && primary != "rdp"
                && host
                    .rdp_config
                    .as_ref()
                    .is_some_and(|c| c.enabled == Some(true)),
            vnc: supports
                && primary != "vnc"
                && host
                    .vnc_config
                    .as_ref()
                    .is_some_and(|c| c.enabled == Some(true)),
        }
    }
    pub fn names(self) -> impl Iterator<Item = &'static str> {
        [(self.rdp, "RDP"), (self.vnc, "VNC")]
            .into_iter()
            .filter_map(|(enabled, name)| enabled.then_some(name))
    }
    pub fn any(self) -> bool {
        self.rdp || self.vnc
    }
}

pub fn desktop_badges<V: 'static>(
    primary: HostProtocol,
    companions: CompanionDesktops,
    host_id: &str,
    connect: impl Fn(&mut V, String, HostProtocol, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> Div {
    render_badges(primary, companions, host_id, BadgeSurface::Vault, connect, cx)
}

pub fn terminal_tree_badges<V: 'static>(
    primary: HostProtocol,
    companions: CompanionDesktops,
    host_id: &str,
    dark: bool,
    connect: impl Fn(&mut V, String, HostProtocol, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> Div {
    render_badges(primary, companions, host_id, BadgeSurface::Terminal { dark }, connect, cx)
}

#[derive(Clone, Copy)]
enum BadgeSurface {
    Vault,
    Terminal { dark: bool },
}

impl BadgeSurface {
    fn colors(self, protocol: HostProtocol) -> ProtocolColors {
        let mut colors = protocol_colors(protocol);
        if let Self::Terminal { dark: false } = self {
            colors.badge_fg = match protocol {
                HostProtocol::Rdp => rgb(0x2563eb).into(),
                HostProtocol::Vnc => rgb(0x0d9488).into(),
                _ => colors.badge_fg,
            };
        }
        colors
    }

    // TerminalHostTreeSidebar uses leading-4 with a 1px border on both sides.
    fn height(self) -> Pixels {
        px(match self {
            Self::Vault => 16.,
            Self::Terminal { .. } => 18.,
        })
    }
}

fn brighter(color: Hsla) -> Hsla {
    let mut rgb = color.to_rgb();
    rgb.r = (rgb.r * 1.1).min(1.);
    rgb.g = (rgb.g * 1.1).min(1.);
    rgb.b = (rgb.b * 1.1).min(1.);
    rgb.into()
}

fn render_badges<V: 'static>(
    primary: HostProtocol,
    companions: CompanionDesktops,
    host_id: &str,
    surface: BadgeSurface,
    connect: impl Fn(&mut V, String, HostProtocol, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> Div {
    let mut row = div()
        .ml_auto()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(4.));
    if primary.is_remote_desktop() {
        row = row.child(protocol_badge(primary, surface));
    }
    for (protocol, enabled, key) in [
        (HostProtocol::Rdp, companions.rdp, "vault.hosts.connectRdp"),
        (HostProtocol::Vnc, companions.vnc, "vault.hosts.connectVnc"),
    ] {
        if !enabled {
            continue;
        }
        let color = surface.colors(protocol);
        let selector = format!("host-{}-companion-{}", host_id, protocol.as_str());
        let host_id = host_id.to_owned();
        let key_connect = connect.clone();
        let key_host = host_id.clone();
        let connect = connect.clone();
        let text = crate::i18n::Messages::current(cx).text(key);
        let button = div().id(SharedString::from(selector.clone()));
        let (button, icon) = match surface {
            BadgeSurface::Vault => (button.rounded(px(6.)), render_protocol_icon(protocol, 10., color.badge_fg)),
            BadgeSurface::Terminal { .. } => {
                let group = SharedString::from(selector.clone());
                let icon = desktop_icon(protocol, 10., color.badge_fg)
                    .group_hover(group.clone(), move |s| s.text_color(brighter(color.badge_fg)));
                let button = button
                    .rounded(px(crate::tokens::RADIUS_MD))
                    .group(group)
                    .hover(move |s| s.bg(brighter(color.badge_bg))
                        .border_color(brighter(color.badge_border))
                        .text_color(brighter(color.badge_fg)));
                (button, icon.into_any_element())
            }
        };
        row = row.child(
            button
                .debug_selector(move || selector.clone())
                .focusable()
                .tab_index(0)
                .cursor_pointer()
                .h(surface.height())
                .px(px(6.))
                .border_1()
                .border_color(color.badge_border)
                .bg(color.badge_bg)
                .text_color(color.badge_fg)
                .flex()
                .items_center()
                .gap(px(2.))
                .text_size(px(10.))
                .font_weight(FontWeight::SEMIBOLD)
                .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(text).build(w, cx))
                .on_key_down(cx.listener(move |view, e: &KeyDownEvent, w, cx| {
                    if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                        w.prevent_default();
                        cx.stop_propagation();
                        key_connect(view, key_host.clone(), protocol, w, cx);
                    }
                }))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |view, ev: &ClickEvent, w, cx| {
                    cx.stop_propagation();
                    if ev.click_count() <= 1 {
                        connect(view, host_id.clone(), protocol, w, cx);
                    }
                }))
                .child(icon)
                .child(format!("+{}", protocol.badge_label())),
        );
    }
    row
}

pub fn render_protocol_badge(protocol: HostProtocol) -> impl IntoElement {
    protocol_badge(protocol, BadgeSurface::Vault)
}

fn protocol_badge(protocol: HostProtocol, surface: BadgeSurface) -> impl IntoElement {
    let colors = surface.colors(protocol);
    let (gap, radius) = match surface {
        BadgeSurface::Vault => (3., 4.),
        BadgeSurface::Terminal { .. } => (2., crate::tokens::RADIUS_MD),
    };
    let mut badge = div()
        .flex_shrink_0()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(gap))
        .px(px(6.0))
        .h(surface.height())
        .rounded(px(radius))
        .border_1()
        .border_color(colors.badge_border)
        .bg(colors.badge_bg)
        .text_color(colors.badge_fg)
        .text_size(px(10.0))
        .font_weight(FontWeight::SEMIBOLD);

    if protocol.is_remote_desktop() {
        badge = badge.child(render_protocol_icon(protocol, 10.0, colors.badge_fg));
    }

    badge.child(protocol.badge_label())
}

/// Official `rounded-md` (6px) radius for 20x20 tinted icon wells (`VaultViewLayout.tsx:1113-1174`).
pub const TINTED_ICON_WELL_RADIUS: f32 = 6.0;

/// Official 20x20 tinted icon well used inside the New Host dropdown menu
/// (`VaultViewLayout.tsx:1113-1174`: blue / teal / emerald / amber / violet / sky).
pub fn render_tinted_icon_well(tint_hex: u32, icon: AnyElement) -> impl IntoElement {
    let base: Hsla = rgb(tint_hex).into();
    div()
        .w(px(20.0))
        .h(px(20.0))
        .flex_shrink_0()
        .rounded(px(TINTED_ICON_WELL_RADIUS))
        .bg(base.alpha(0.12))
        .text_color(base)
        .flex()
        .items_center()
        .justify_center()
        .child(icon)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn terminal_tree_badges_follow_theme_and_hover_without_changing_vault() {
        let light = BadgeSurface::Terminal { dark: false };
        let dark = BadgeSurface::Terminal { dark: true };
        assert_eq!(light.height(), px(18.));
        assert_eq!(BadgeSurface::Vault.height(), px(16.));
        for (protocol, fg) in [(HostProtocol::Rdp, 0x2563eb), (HostProtocol::Vnc, 0x0d9488)] {
            assert_eq!(light.colors(protocol).badge_fg, Hsla::from(rgb(fg)));
            assert_eq!(dark.colors(protocol).badge_fg, BadgeSurface::Vault.colors(protocol).badge_fg);
            let color = dark.colors(protocol).badge_bg;
            let hover = brighter(color);
            assert_eq!(hover.a, color.a);
            assert!((hover.to_rgb().r - color.to_rgb().r * 1.1).abs() < 0.001);
            assert!(hover.to_rgb().b <= 1.);
        }
    }

    #[::core::prelude::v1::test]
    fn desktop_badges_keep_distinct_accents_and_labels() {
        for (name, label, accent) in [("rdp", "RDP", 0x3b82f6), ("vnc", "VNC", 0x14b8a6)] {
            let protocol = HostProtocol::from_name(name).unwrap();
            assert_eq!(protocol.badge_label(), label);
            assert_eq!(protocol_colors(protocol).accent, Hsla::from(rgb(accent)));
            assert!(render_remote_desktop_indicator(protocol, 16.).is_some());
        }
        assert!(render_remote_desktop_indicator(HostProtocol::Ssh, 16.).is_none());
    }
}
