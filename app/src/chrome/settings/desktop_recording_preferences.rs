use super::sections::{
    render_select_owned_dropdown, render_toggle, section_block, setting_row, spaced_setting_card,
};
use super::sidebar_search::SearchTarget as _;
use super::*;
use crate::runtime::rdp_vnc_runtime::recording_store::{self, Preferences, Stats};

#[derive(Default)]
pub(super) struct RecordingStorage {
    stats: Option<Stats>,
    loading: Cell<bool>,
    confirm: bool,
    notice: Option<String>,
}
fn update(
    view: &mut SettingsWindowView,
    key: &'static str,
    value: serde_json::Value,
    cx: &mut Context<SettingsWindowView>,
) {
    if let Some(settings) = view.settings_runtime.as_mut() {
        if let Err(e) = settings.update_settings(|s| {
            s.extras.insert(key.into(), value);
        }) {
            crate::chrome::overlays::toast_error(e.to_string(), None);
        }
    }
    cx.notify();
}
fn refresh(view: &SettingsWindowView, clear: bool, cx: &mut Context<SettingsWindowView>) {
    let Some(root) = view
        .settings_runtime
        .as_ref()
        .map(|s| s.root_dir().to_path_buf())
    else {
        return;
    };
    if view.recording_storage.loading.replace(true) {
        return;
    }
    let changed_root = root.clone();
    cx.spawn(async move |this, cx| {
        let result = cx
            .background_executor()
            .spawn(async move {
                let deleted = if clear {
                    Some(recording_store::clean(&root, true)?)
                } else {
                    None
                };
                Ok::<_, String>((recording_store::stats(&root)?, deleted))
            })
            .await;
        let _ = this.update(cx, |v, cx| {
            v.recording_storage.loading.set(false);
            match result {
                Ok((stats, deleted)) => {
                    if clear {
                        cx.set_global(recording_store::RecordingLogsChanged(changed_root));
                    }
                    v.recording_storage.stats = Some(stats);
                    v.recording_storage.notice = deleted.map(|n| {
                        netcatty_ui::i18n::Messages::current(cx).format(
                            "settings.remoteDesktopRecordings.clearResult",
                            &[("count", &n.to_string())],
                        )
                    });
                }
                Err(e) => {
                    v.recording_storage.notice = Some(e);
                }
            }
            cx.notify();
        });
    })
    .detach();
}

pub(super) fn render(
    view: &SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let tokens = view.tokens(cx);
    let ui = crate::ui_bridge::to_ui_tokens(&tokens);
    let t = netcatty_ui::i18n::Messages::current(cx);
    let prefs = Preferences::from(view.settings_runtime.as_ref().map(|r| r.settings()));
    if view.recording_storage.stats.is_none() && view.recording_storage.notice.is_none() {
        refresh(view, false, cx);
    }
    let mut rows = vec![];
    let toggles = [
        (
            "rd-record-auto",
            "settings.remoteDesktopRecordings.autoRecord",
            "settings.remoteDesktopRecordings.autoRecordDesc",
            "remoteDesktopAutoRecord",
            prefs.auto,
        ),
        (
            "rd-record-audio",
            "settings.remoteDesktopRecordings.includeAudio",
            "settings.remoteDesktopRecordings.includeAudioDesc",
            "remoteDesktopRecordingIncludeAudio",
            prefs.audio,
        ),
    ];
    let toggle = |(id, label, desc, key, current): (
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        bool,
    ),
                  cx: &mut Context<SettingsWindowView>| {
        setting_row(
            &tokens,
            t.text(label),
            Some(t.text(desc)),
            render_toggle(
                id,
                &tokens,
                current,
                move |v, _, cx| update(v, key, (!current).into(), cx),
                cx,
            ),
        )
    };
    rows.push(toggle(toggles[0], cx).at_setting("system-remote-desktop-recordings-auto", view, cx));
    let select = |id,
                  key,
                  label,
                  desc,
                  current: u64,
                  options: Vec<(u64, String)>,
                  cx: &mut Context<SettingsWindowView>| {
        setting_row(
            &tokens,
            t.text(label),
            Some(t.text(desc)),
            render_select_owned_dropdown(
                id,
                view,
                &tokens,
                current.to_string(),
                options
                    .into_iter()
                    .map(|(n, v)| (n.to_string(), v))
                    .collect(),
                144.,
                move |v, chosen, _, cx| {
                    if let Ok(n) = chosen.parse::<u64>() {
                        update(v, key, n.into(), cx)
                    }
                },
                cx,
            ),
        )
    };
    rows.push(
        select(
            "rd-record-fps",
            "remoteDesktopRecordingFps",
            "settings.remoteDesktopRecordings.fps",
            "settings.remoteDesktopRecordings.fpsDesc",
            prefs.fps.into(),
            [5, 10, 15]
                .into_iter()
                .map(|n| {
                    (
                        n,
                        t.format(
                            "settings.remoteDesktopRecordings.fpsOption",
                            &[("fps", &n.to_string())],
                        ),
                    )
                })
                .collect(),
            cx,
        )
        .at_setting("system-remote-desktop-recordings-fps", view, cx),
    );
    rows.push(toggle(toggles[1], cx).at_setting(
        "system-remote-desktop-recordings-audio",
        view,
        cx,
    ));
    rows.push(
        select(
            "rd-record-space",
            "remoteDesktopRecordingMaxMb",
            "settings.remoteDesktopRecordings.maxStorage",
            "settings.remoteDesktopRecordings.maxStorageDesc",
            prefs.max_mb,
            [
                (256, "256 MB"),
                (512, "512 MB"),
                (1024, "1 GB"),
                (2048, "2 GB"),
                (5120, "5 GB"),
            ]
            .into_iter()
            .map(|(n, s)| (n, s.into()))
            .collect(),
            cx,
        )
        .at_setting("system-remote-desktop-recordings-max-mb", view, cx),
    );
    rows.push(
        select(
            "rd-record-days",
            "remoteDesktopRecordingRetentionDays",
            "settings.remoteDesktopRecordings.retentionDays",
            "settings.remoteDesktopRecordings.retentionDaysDesc",
            prefs.days,
            [7, 14, 30, 90, 0]
                .into_iter()
                .map(|n| {
                    (
                        n,
                        if n == 0 {
                            t.text("settings.remoteDesktopRecordings.retentionUnlimited")
                                .into()
                        } else {
                            t.format(
                                "settings.remoteDesktopRecordings.retentionDaysOption",
                                &[("days", &n.to_string())],
                            )
                        },
                    )
                })
                .collect(),
            cx,
        )
        .at_setting("system-remote-desktop-recordings-retention", view, cx),
    );
    let st = view.recording_storage.stats;
    let busy = view.recording_storage.loading.get();
    let usage = st
        .map(|s| {
            t.format(
                "settings.remoteDesktopRecordings.storageUsageSummary",
                &[
                    ("count", &s.count.to_string()),
                    ("size", &format_bytes_human(s.bytes)),
                ],
            )
        })
        .unwrap_or_else(|| {
            t.text("settings.remoteDesktopRecordings.storageUsageLoading")
                .into()
        });
    rows.push(
        div()
            .border_t_1()
            .border_color(tokens.border.alpha(0.6))
            .pt(px(12.))
            .child(super::sections::setting_footer(
                &tokens,
                t.text("settings.remoteDesktopRecordings.storageUsage"),
                usage,
                div()
                    .flex()
                    .gap(px(6.))
                    .child(
                        NcButton::new("rd-record-refresh", &ui)
                            .variant(NcButtonVariant::Ghost)
                            .icon(IconName::RefreshCw)
                            .size(NcButtonSize::IconSm)
                            .icon_size(px(14.))
                            .accessibility_label(t.text("settings.system.refresh"))
                            .disabled(busy)
                            .on_click(cx.listener(|v, _, _, cx| refresh(v, false, cx))),
                    )
                    .child(
                        NcButton::new("rd-record-folder", &ui)
                            .variant(NcButtonVariant::Outline)
                            .size(NcButtonSize::Sm)
                            .icon(IconName::FolderOpen)
                            .icon_size(px(14.))
                            .font_size(px(14.))
                            .gap_px(px(6.))
                            .label(t.text("settings.remoteDesktopRecordings.openFolder"))
                            .on_click(cx.listener(|v, _, _, _| {
                                if let Some(rt) = &v.settings_runtime {
                                    let dir = rt.root_dir().join("recordings");
                                    let result = std::fs::create_dir_all(&dir)
                                        .map_err(|e| e.to_string())
                                        .and_then(|_| open_directory_in_os(&dir));
                                    if let Err(e) = result {
                                        crate::chrome::overlays::toast_error(e, None);
                                    }
                                }
                            })),
                    )
                    .child(
                        NcButton::new("rd-record-clear", &ui)
                            .variant(NcButtonVariant::Outline)
                            .size(NcButtonSize::Sm)
                            .icon(IconName::Trash)
                            .icon_size(px(14.))
                            .text_colors(tokens.destructive, tokens.destructive)
                            .font_size(px(14.))
                            .gap_px(px(6.))
                            .label(t.text("settings.remoteDesktopRecordings.clearAll"))
                            .disabled(busy || st.is_none_or(|s| s.count == 0))
                            .on_click(cx.listener(|v, _, _, cx| {
                                v.recording_storage.confirm = true;
                                cx.notify();
                            })),
                    ),
            ))
            .into_any_element(),
    );
    if let Some(n) = &view.recording_storage.notice {
        rows.push(div().text_size(px(12.)).child(n.clone()).into_any_element());
    }
    let section = section_block(
        &tokens,
        t.text("settings.remoteDesktopRecordings.title"),
        spaced_setting_card(&tokens, rows),
    )
    .child(
        div()
            .mt(px(16.))
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(ui.muted_foreground)
            .child(t.text("settings.remoteDesktopRecordings.hint")),
    );
    if !view.recording_storage.confirm {
        return section.into_any_element();
    }
    let cancel = cx.entity().downgrade();
    let dismiss = cancel.clone();
    let accept = cancel.clone();
    div()
        .child(section)
        .child(
            NcConfirmDialog::new(
                "rd-record-clear-confirm",
                t.text("settings.remoteDesktopRecordings.clearAllConfirmTitle"),
                t.format(
                    "settings.remoteDesktopRecordings.clearAllConfirmDesc",
                    &[("count", &st.unwrap_or_default().count.to_string())],
                ),
                &ui,
            )
            .destructive(true)
            .confirm_label(t.text("settings.remoteDesktopRecordings.clearAll"))
            .cancel_label(t.text("common.cancel"))
            .on_cancel(move |_, _, cx| {
                let _ = cancel.update(cx, |v, cx| {
                    v.recording_storage.confirm = false;
                    cx.notify();
                });
            })
            .on_dismiss(move |_, cx| {
                let _ = dismiss.update(cx, |v, cx| {
                    v.recording_storage.confirm = false;
                    cx.notify();
                });
            })
            .on_confirm(move |_, _, cx| {
                let _ = accept.update(cx, |v, cx| {
                    v.recording_storage.confirm = false;
                    refresh(v, true, cx);
                    cx.notify();
                });
            }),
        )
        .into_any_element()
}
