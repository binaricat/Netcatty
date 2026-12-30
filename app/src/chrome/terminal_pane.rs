//! Center terminal workspace pane (`TerminalLayerView.tsx` / `TerminalView.tsx`).
//!
//! Official `AppView` has no global bottom status bar on the main terminal view,
//! so none is drawn here. Live terminal workspaces render their own unified 32px
//! host-info / action topbar and resolved terminal theme colors via `GlobalTerminalAppearance`.

use gpui_kit::assets::IconName;
use gpui_kit::base::{A11yDisabledExt, TestSupportExt};
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::chrome::distro_avatar::{AvatarSize, render_host_distro_badge};
use crate::chrome::remote_desktop_pane;
use crate::model::{HostEntry, TERMINAL_TOPBAR_HEIGHT, WorkTabItem, WorkTabKind};
use crate::runtime::rdp_vnc_runtime::RemoteDesktopSnapshot;
use crate::theme::{MONO_FONT_FAMILY, NetcattyTokens};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalTopbarAction {
    OpenScriptsPanel,
    OpenSystemManager,
    ToggleSidePanel,
    ReconnectSession,
    DisconnectSession,
}

#[allow(clippy::too_many_arguments)]
pub fn render_center_pane<V: 'static>(input_owner: gpui_kit::WindowId,
    tokens: &NetcattyTokens,
    active_tab: &WorkTabItem,
    active_host: Option<&HostEntry>,
    pane_width: f32,
    live_workspace: Option<Entity<netcatty_terminal::SplitWorkspaceView>>,
    live_rd_snapshot: Option<&RemoteDesktopSnapshot>,
    guard_live_terminal: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    on_action: impl Fn(&mut V, TerminalTopbarAction, &mut Window, &mut Context<V>) + Clone + 'static,
    on_rd_action: impl Fn(&mut V, remote_desktop_pane::RemoteDesktopAction, &mut Window, &mut Context<V>)
        + Clone
        + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    match active_tab.kind {
        WorkTabKind::Log => div().into_any_element(),
        WorkTabKind::Rdp | WorkTabKind::Vnc => remote_desktop_pane::render_remote_desktop_pane(input_owner,
            tokens,
            active_tab,
            active_host,
            pane_width,
            live_rd_snapshot,
            remote_desktop_pane::DesktopPaneHost::Main { focus_auth: true },
            on_rd_action,
            cx,
        )
        .into_any_element(),
        WorkTabKind::Ssh | WorkTabKind::Local => {
            let resolved_visual =
                resolve_pane_terminal_visual(active_host, live_workspace.as_ref(), cx);
            if let Some(ws_view) = live_workspace {
                render_live_terminal_workspace(&resolved_visual, ws_view)
                    .capture_any_mouse_down(guard_live_terminal)
                    .into_any_element()
            } else {
                render_terminal_connecting_surface(
                    &resolved_visual,
                    active_tab,
                    active_host,
                    on_action,
                    cx,
                )
                .into_any_element()
            }
        }
    }
}

fn resolve_pane_terminal_visual<V: 'static>(
    active_host: Option<&HostEntry>,
    live_workspace: Option<&Entity<netcatty_terminal::SplitWorkspaceView>>,
    cx: &Context<V>,
) -> netcatty_terminal::themes::ResolvedTerminalVisual {
    if let Some(ws) = live_workspace {
        return ws.read(cx).resolve_focused_visual(cx);
    }
    let global = netcatty_terminal::themes::GlobalTerminalAppearance::current(cx);
    if let Some(host) = active_host {
        global.resolve_for_host(Some(host.id.as_str()), None, None, false)
    } else {
        global.global
    }
}

fn render_live_terminal_workspace(
    visual: &netcatty_terminal::themes::ResolvedTerminalVisual,
    ws_view: Entity<netcatty_terminal::SplitWorkspaceView>,
) -> Stateful<Div> {
    // Each live pane inside `SplitWorkspaceView` owns its single unified 32px
    // `TerminalHostInfoTopbar` with Lucide SVG icons — never stack a second outer bar.
    div()
        .id("terminal-live-workspace-pane")
        .flex_1()
        .min_w_0()
        .h_full()
        .bg(visual.palette.background)
        .text_color(visual.palette.foreground)
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(
            div()
                .id("terminal-live-split-host")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .child(ws_view),
        )
}

fn render_terminal_connecting_surface<V: 'static>(
    visual: &netcatty_terminal::themes::ResolvedTerminalVisual,
    active_tab: &WorkTabItem,
    active_host: Option<&HostEntry>,
    on_action: impl Fn(&mut V, TerminalTopbarAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let is_local = active_tab.kind == WorkTabKind::Local;
    let display_title = if is_local {
        active_tab.title.as_str()
    } else {
        active_host
            .map(|h| h.label.as_str())
            .unwrap_or(active_tab.title.as_str())
    };
    let display_addr = if is_local {
        active_tab.address.clone()
    } else if let Some(host) = active_host {
        Some(host.vault_card_subtitle())
    } else {
        active_tab.address.clone()
    };
    let proto_label = if is_local {
        "local"
    } else {
        active_host
            .map(|h| h.protocol.badge_label())
            .unwrap_or("ssh")
    };
    let distro = active_host.map(|h| h.distro.as_str()).filter(|s| !s.is_empty());
    let subtitle_line = if is_local {
        "Local shell session".to_string()
    } else if let Some(addr) = display_addr.as_deref().filter(|s| !s.is_empty()) {
        format!("{} {addr}", proto_label.to_ascii_uppercase())
    } else {
        proto_label.to_ascii_uppercase()
    };

    let colors = visual.chrome;
    let on_reconnect = on_action.clone();

    div()
        .id("terminal-workspace-pane")
        .flex_1()
        .min_w_0()
        .h_full()
        .bg(colors.surface_bg)
        .text_color(colors.surface_fg)
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(render_terminal_topbar(
            &colors,
            display_title,
            display_addr.as_deref(),
            netcatty_terminal::toolbar_item_available_for_host(
                netcatty_terminal::TerminalToolbarItem::Sftp,
                active_host.map(|h| h.protocol.as_str()).unwrap_or(if is_local { "local" } else { "ssh" }),
                active_host.map(|h| h.id.as_str()),
            ),
            on_action,
            cx,
        ))
        .child(
            div()
                .id("terminal-canvas-detached")
                .flex_1()
                .min_h_0()
                .w_full()
                .bg(colors.surface_bg)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .w(px(420.0))
                        .p(px(16.0))
                        .rounded(px(12.0))
                        .border_1()
                        .border_color(colors.border)
                        .bg(colors.side_panel_bg)
                        .flex()
                        .flex_col()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(10.0))
                                .child(render_host_distro_badge(
                                    distro,
                                    Some(proto_label),
                                    AvatarSize::Md,
                                ))
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .text_size(px(14.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(colors.surface_fg)
                                                .truncate()
                                                .child(display_title.to_string()),
                                        )
                                        .child(
                                            div()
                                                .font_family(MONO_FONT_FAMILY)
                                                .text_size(px(11.0))
                                                .text_color(colors.muted_fg)
                                                .truncate()
                                                .child(subtitle_line),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_fg)
                                .child("This terminal session is not currently connected."),
                        )
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .child(
                                    div()
                                        .id("terminal-detached-connect-btn")
                                        .h(px(28.0))
                                        .px(px(12.0))
                                        .rounded(px(6.4))
                                        .bg(colors.accent)
                                        .text_color(white())
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |v, _, w, cx| {
                                            on_reconnect(
                                                v,
                                                TerminalTopbarAction::ReconnectSession,
                                                w,
                                                cx,
                                            );
                                        }))
                                        .child(Icon::new(IconName::Play).size(px(11.0)))
                                        .child("Connect"),
                                ),
                        ),
                ),
        )
}

fn render_terminal_topbar<V: 'static>(
    colors: &netcatty_terminal::TerminalChromeColors,
    title: &str,
    address: Option<&str>,
    show_sftp: bool,
    on_action: impl Fn(&mut V, TerminalTopbarAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let muted = colors.muted_fg;
    let fg = colors.surface_fg;
    let hover_bg = colors.toolbar_btn_hover;
    let messages = netcatty_ui::i18n::Messages::current(cx);
    let on_scripts = on_action.clone();
    let on_sys = on_action.clone();
    let on_disc = on_action.clone();
    let on_reconn = on_action.clone();
    let on_sp = on_action;

    div()
        .id("terminal-pane-topbar")
        .w_full()
        .h(px(TERMINAL_TOPBAR_HEIGHT))
        .flex_shrink_0()
        .px(px(10.0))
        .bg(colors.topbar_bg)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        // Left host title cluster + quick connection controls
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .min_w_0()
                .overflow_hidden()
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(fg)
                        .whitespace_nowrap()
                        .child(title.to_string()),
                )
                .when_some(address, |this, addr| {
                    this.child(
                        div()
                            .font_family(MONO_FONT_FAMILY)
                            .text_size(px(11.0))
                            .text_color(muted)
                            .whitespace_nowrap()
                            .child(addr.to_string()),
                    )
                })
                .when_some(address.map(|a| a.to_string()), |this, addr_copy| {
                    this.child(
                        div()
                            .id("term-copy-host")
                            .w(px(20.0))
                            .h(px(20.0))
                            .flex_shrink_0()
                            .rounded(px(6.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(muted)
                            .hover(move |s| s.bg(hover_bg).text_color(fg))
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(addr_copy.clone()));
                            })
                            .child(Icon::new(IconName::Copy).size(px(11.0))),
                    )
                })
                .child(render_clickable_topbar_action(
                    "term-sys-stats",
                    IconName::Activity,
                    muted,
                    fg,
                    hover_bg,
                    move |v, w, cx| on_sys(v, TerminalTopbarAction::OpenSystemManager, w, cx),
                    cx,
                ))
                .child(render_clickable_topbar_action(
                    "term-disconnect",
                    IconName::Unplug,
                    muted,
                    fg,
                    hover_bg,
                    move |v, w, cx| on_disc(v, TerminalTopbarAction::DisconnectSession, w, cx),
                    cx,
                ))
                .child(render_clickable_topbar_action(
                    "term-reconnect",
                    IconName::RefreshCcw,
                    muted.opacity(0.55),
                    fg,
                    hover_bg,
                    move |v, w, cx| on_reconn(v, TerminalTopbarAction::ReconnectSession, w, cx),
                    cx,
                )),
        )
        // Right terminal toolbar icons (TerminalToolbar.tsx defaults)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(2.0))
                .flex_shrink_0()
                .when(show_sftp, |bar| bar.child(
                    div().id("term-sftp").size(px(24.)).flex().items_center().justify_center()
                        .role(Role::Button).aria_label(messages.text("terminal.toolbar.availableAfterConnect"))
                        .text_color(muted.opacity(0.5))
                        .child(Icon::new(IconName::FolderInput).size(px(12.)))
                        .a11y_disabled(true)
                        .test_support(),
                ))
                .child(render_clickable_topbar_action(
                    "term-scripts",
                    IconName::Zap,
                    muted,
                    fg,
                    hover_bg,
                    move |v, w, cx| on_scripts(v, TerminalTopbarAction::OpenScriptsPanel, w, cx),
                    cx,
                ))
                .child(render_clickable_topbar_action(
                    "term-side-panel",
                    IconName::PanelRight,
                    muted,
                    fg,
                    hover_bg,
                    move |v, w, cx| on_sp(v, TerminalTopbarAction::ToggleSidePanel, w, cx),
                    cx,
                )),
        )
}

#[allow(clippy::too_many_arguments)]
fn render_clickable_topbar_action<V: 'static>(
    id: &'static str,
    icon: IconName,
    muted: Hsla,
    fg: Hsla,
    hover_bg: Hsla,
    on_click: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    div()
        .id(id)
        .w(px(24.0))
        .h(px(24.0))
        .flex_shrink_0()
        .rounded(px(6.0))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .text_color(muted)
        .hover(move |s| s.bg(hover_bg).text_color(fg))
        .on_click(cx.listener(move |v, _, w, cx| on_click(v, w, cx)))
        .child(Icon::new(icon).size(px(13.0)))
}
