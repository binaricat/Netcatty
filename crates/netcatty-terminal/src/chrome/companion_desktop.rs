//! Floating SSH companion RDP/VNC quick-action pill rendered on SSH terminal panes
//! (`TerminalView.tsx` `data-section="ssh-companion-desktop-actions"`, `04c-057`).

use super::*;

/// Companion remote desktop protocol launchable from an SSH terminal pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompanionDesktopProtocol {
    Rdp,
    Vnc,
}

impl CompanionDesktopProtocol {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Rdp => "RDP",
            Self::Vnc => "VNC",
        }
    }

    pub const fn selector(self) -> &'static str {
        match self {
            Self::Rdp => "ssh-companion-open-rdp",
            Self::Vnc => "ssh-companion-open-vnc",
        }
    }

    pub const fn icon(self) -> IconName {
        match self {
            Self::Rdp => IconName::Monitor,
            Self::Vnc => IconName::MonitorPlay,
        }
    }
}

/// Visibility inputs for floating SSH companion desktop quick actions (`04c-057`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompanionDesktopActionsProps<'a> {
    pub protocol: &'a str,
    pub companion_rdp: bool,
    pub companion_vnc: bool,
    pub show_host_info_bar: bool,
}

/// Pure eligibility rule matching Electron `TerminalView.tsx`:
/// only SSH-family terminal sessions (SSH, Mosh, ET) expose companion RDP/VNC actions;
/// standalone RDP/VNC, Local, Telnet, Serial, and plugin sessions never show them.
pub fn visible_companion_desktop_protocols(
    protocol: &str,
    companion_rdp: bool,
    companion_vnc: bool,
) -> Vec<CompanionDesktopProtocol> {
    let p = protocol.trim().to_ascii_lowercase();
    if !matches!(p.as_str(), "" | "ssh" | "mosh" | "et") {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(2);
    if companion_rdp {
        out.push(CompanionDesktopProtocol::Rdp);
    }
    if companion_vnc {
        out.push(CompanionDesktopProtocol::Vnc);
    }
    out
}

/// Render the top-right floating companion desktop quick-action buttons
/// (`opacity-45 hover:opacity-100`) on an SSH terminal pane (`04c-057`).
pub fn render_ssh_companion_desktop_actions<F>(
    props: CompanionDesktopActionsProps<'_>,
    colors: &TerminalChromeColors,
    on_open: F,
) -> Option<AnyElement>
where
    F: Fn(CompanionDesktopProtocol, &mut Window, &mut App) + Clone + 'static,
{
    let protocols = visible_companion_desktop_protocols(
        props.protocol,
        props.companion_rdp,
        props.companion_vnc,
    );
    if protocols.is_empty() {
        return None;
    }
    let top_offset = if props.show_host_info_bar { 36.0 } else { 38.0 };
    let hover_bg = colors.toolbar_btn_hover;

    let mut pill = div()
        .id("ssh-companion-desktop-actions")
        .debug_selector(|| "ssh-companion-desktop-actions".into())
        .absolute()
        .right(px(8.0))
        .top(px(top_offset))
        .flex()
        .items_center()
        .gap(px(4.0))
        .px(px(4.0))
        .py(px(2.0))
        .rounded_full()
        .border_1()
        .border_color(colors.border)
        .bg(colors.topbar_bg)
        .opacity(0.45)
        .hover(|s| s.opacity(1.0));

    for proto in protocols {
        let cb = on_open.clone();
        let selector = proto.selector();
        pill = pill.child(
            div()
                .id(SharedString::from(selector))
                .debug_selector(move || selector.into())
                .role(gpui_kit::Role::Button)
                .aria_label(format!("Open companion {}", proto.label()))
                .h(px(22.0))
                .px(px(6.0))
                .rounded_full()
                .flex()
                .items_center()
                .gap(px(4.0))
                .cursor_pointer()
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(colors.surface_fg)
                .hover(move |s| s.bg(hover_bg))
                .on_mouse_down(gpui_kit::MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    cb(proto, window, cx);
                })
                .child(Icon::new(proto.icon()).size(px(12.0)))
                .child(proto.label()),
        );
    }

    Some(pill.into_any_element())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn companion_desktop_actions_show_only_for_ssh_family_with_enabled_companions() {
        assert_eq!(
            visible_companion_desktop_protocols("ssh", true, true),
            vec![CompanionDesktopProtocol::Rdp, CompanionDesktopProtocol::Vnc]
        );
        assert_eq!(
            visible_companion_desktop_protocols("mosh", true, false),
            vec![CompanionDesktopProtocol::Rdp]
        );
        assert_eq!(
            visible_companion_desktop_protocols("et", false, true),
            vec![CompanionDesktopProtocol::Vnc]
        );
        assert!(visible_companion_desktop_protocols("ssh", false, false).is_empty());
        assert!(visible_companion_desktop_protocols("rdp", true, true).is_empty());
        assert!(visible_companion_desktop_protocols("vnc", true, true).is_empty());
        assert!(visible_companion_desktop_protocols("local", true, true).is_empty());
        assert!(visible_companion_desktop_protocols("serial", true, true).is_empty());
        assert!(visible_companion_desktop_protocols("telnet", true, true).is_empty());
    }
}
