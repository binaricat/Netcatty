use super::*;
use crate::chrome::settings::sidebar_search::SearchTarget as _;
use crate::theme::NetcattyTokens;
use netcatty_transport::ssh::diagnostics;

/// Electron's log and storage sections use one padded group without row dividers.
pub(super) fn storage_card(
    id: &'static str,
    tokens: &NetcattyTokens,
    rows: Vec<AnyElement>,
) -> NcSettingCard {
    let group = div()
        .debug_selector(move || id.into())
        .w_full()
        .py(px(16.))
        .flex()
        .flex_col()
        .gap(px(12.))
        .children(rows);
    setting_card(tokens, vec![group.into_any_element()])
}

pub(super) fn open_folder_button(
    id: &'static str,
    enabled: bool,
    open: impl Fn() -> Result<(), String> + 'static,
    ui: &UiTokens,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    let label = crate::chrome::i18n::Messages::current(cx).text("settings.system.openFolder");
    div()
        .id(SharedString::from(format!("{id}-tip")))
        .flex_shrink_0()
        .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(label).build(w, cx))
        .child(
            NcButton::new(id, ui)
                .accessibility_label(label)
                .variant(NcButtonVariant::Ghost)
                .size(NcButtonSize::Icon)
                .icon(IconName::FolderOpen)
                .icon_size(px(16.))
                .disabled(!enabled)
                .on_click(move |_, _, _| {
                    if let Err(message) = open() {
                        crate::chrome::overlays::toast_error(message, None);
                    }
                }),
        )
}

fn bytes_text(bytes: u64) -> String {
    let mut scale = bytes as f64;
    let mut unit = "B";
    for next in ["KB", "MB", "GB"] {
        if scale < 1024. {
            break;
        }
        unit = next;
        scale /= 1024.;
    }
    format!("{} {unit}", (scale * 100.).round() / 100.)
}

pub(super) fn hint(tokens: &NetcattyTokens, label: &'static str) -> Div {
    div()
        .w_full()
        .text_size(px(12.))
        .line_height(px(16.))
        .text_color(tokens.muted_foreground)
        .child(label)
}

pub(super) fn section(
    view: &SettingsWindowView,
    tokens: &NetcattyTokens,
    ui: &UiTokens,
    cx: &mut Context<SettingsWindowView>,
) -> Div {
    let m = crate::chrome::i18n::Messages::current(cx);
    let path = view
        .state
        .temp_dir_path
        .join(diagnostics::FILE_NAME)
        .display()
        .to_string();
    let enabled = view.state.ssh_debug_logs_enabled;
    let status = m.text(if enabled {
        "settings.sshDebugLogs.statusOn"
    } else {
        "settings.sshDebugLogs.statusOff"
    });
    let size = view
        .state
        .ssh_debug_log_size
        .map(bytes_text)
        .unwrap_or_else(|| "...".into());
    let toggle = setting_row(
        tokens,
        m.text("settings.sshDebugLogs.enable"),
        Some(m.text("settings.sshDebugLogs.enableDesc")),
        render_toggle(
            "sys-ssh-debug",
            tokens,
            enabled,
            |v, _, cx| {
                v.state.ssh_debug_logs_enabled = !v.state.ssh_debug_logs_enabled;
                v.persist_settings(cx);
                v.refresh_temp_dir_metrics();
            },
            cx,
        ),
    )
    .at_setting("system-ssh-debug-logs", view, cx);
    let location = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.))
        .pb(px(16.))
        .child(
            div()
                .text_size(px(14.))
                .line_height(px(20.))
                .font_weight(FontWeight::MEDIUM)
                .child(m.text("settings.sshDebugLogs.location")),
        )
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .id("sys-ssh-log-path")
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .border_1()
                        .border_color(tokens.border)
                        .bg(tokens.background)
                        .rounded(px(7.))
                        .px(px(12.))
                        .py(px(8.))
                        .font_family(if cfg!(target_os = "macos") { "Menlo" } else { MONO_FONT_FAMILY })
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .child(path.clone())
                        .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(path.clone()).build(w, cx)),
                )
                .child(
                    NcButton::new("sys-ssh-log-refresh", ui)
                        .variant(NcButtonVariant::Outline)
                        .size(NcButtonSize::Sm)
                        .icon(IconName::RefreshCw)
                        .icon_size(px(14.))
                        .gap_px(px(6.))
                        .label(m.text("settings.system.refresh"))
                        .disabled(view.state.ssh_debug_log_size.is_none())
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.state.ssh_debug_log_size = None;
                            v.refresh_temp_dir_metrics();
                            cx.notify();
                        })),
                )
                .child(open_folder_button(
                    "sys-ssh-log-open",
                    true,
                    || {
                        netcatty_transport::local_pty::safe_netcatty_temp_dir()
                            .map_err(|e| e.to_string())
                            .and_then(|p| open_directory_in_os(&p))
                    },
                    ui,
                    cx,
                )),
        )
        .child(
            div()
                .flex()
                .gap(px(12.))
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(tokens.muted_foreground)
                .child(format!(
                    "{}: {status}",
                    m.text("settings.sshDebugLogs.status")
                ))
                .child(format!("{}: {size}", m.text("settings.sshDebugLogs.size"))),
        );
    section_block(
        tokens,
        m.text("settings.sshDebugLogs.title"),
        setting_card(
            tokens,
            vec![
                div()
                    .flex()
                    .flex_col()
                    .pt(px(16.))
                    .gap(px(14.))
                    .child(toggle)
                    .child(location)
                    .into_any_element(),
            ],
        ),
    )
    .child(hint(tokens, m.text("settings.sshDebugLogs.hint")).mt(px(16.)))
}

#[cfg(test)]
mod tests {
    #[test]
    fn ssh_debug_bytes_matches_system_settings() {
        for (size, expected) in [
            (0, "0 B"),
            (512, "512 B"),
            (1024, "1 KB"),
            (1536, "1.5 KB"),
            (2047, "2 KB"),
            (1120000, "1.07 MB"),
        ] {
            assert_eq!(super::bytes_text(size), expected);
        }
    }
}
