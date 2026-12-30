use super::keyboard::settings_anchor;
use super::sections::{
    render_select_dropdown, render_toggle, section_block, setting_row, spaced_setting_card,
};
use super::{open_directory_in_os, SettingsWindowView};
use crate::chrome::i18n::Messages;
use crate::chrome::overlays::toast_error;
use crate::runtime::settings_runtime::session_logs::SessionLogChange;
use crate::theme::MONO_FONT_FAMILY;
use crate::ui_bridge::to_ui_tokens;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_domain::session_log::live::{clear_inactive_logs, ClearLogCounts, LogFormat};
use netcatty_ui::prelude::*;

fn save(
    view: &mut SettingsWindowView,
    change: SessionLogChange,
    cx: &mut Context<SettingsWindowView>,
) {
    if let Some(settings) = view.settings_runtime.as_mut() {
        if let Err(error) = settings.update_session_log_preference(change) {
            toast_error(error.to_string(), None);
        }
    }
    cx.notify();
}

fn browse(_: &mut SettingsWindowView, window: &mut Window, cx: &mut Context<SettingsWindowView>) {
    let selected = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: None,
    });
    cx.spawn_in(window, async move |this, cx| {
        let Ok(Ok(Some(paths))) = selected.await else {
            return;
        };
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        let _ = this.update_in(cx, |view, _, cx| {
            save(view, SessionLogChange::Directory(path), cx)
        });
    })
    .detach();
}

#[derive(Default)]
pub(super) struct ClearState {
    pending: bool,
    result: Option<ClearLogCounts>,
}

fn confirm_clear(
    view: &mut SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    if view.session_log_clear.pending {
        return;
    }
    let Some(directory) = view
        .settings_runtime
        .as_ref()
        .and_then(|runtime| runtime.session_log_preferences().directory)
    else {
        return;
    };
    view.session_log_clear.pending = true;
    let messages = Messages::current(cx);
    let answer = window.prompt(
        PromptLevel::Warning,
        messages.text("settings.sessionLogs.clearConfirm"),
        None,
        &[
            PromptButton::ok(messages.text("settings.sessionLogs.clearAll")),
            PromptButton::cancel(messages.text("common.cancel")),
        ],
        cx,
    );
    cx.spawn_in(window, async move |this, cx| {
        if !matches!(answer.await, Ok(0)) {
            let _ = this.update(cx, |view, cx| {
                view.session_log_clear.pending = false;
                cx.notify();
            });
            return;
        }
        if this
            .update(cx, |view, cx| {
                view.session_log_clear.result = None;
                cx.notify();
            })
            .is_err()
        {
            return;
        }
        let result = cx
            .background_executor()
            .spawn(async move { clear_inactive_logs(&directory) })
            .await;
        let _ = this.update(cx, |view, cx| {
            view.session_log_clear.pending = false;
            match result {
                Ok(counts) => view.session_log_clear.result = Some(counts),
                Err(error) => {
                    toast_error(error.to_string(), None);
                }
            }
            cx.notify();
        });
    })
    .detach();
}

pub(super) fn render(view: &SettingsWindowView, cx: &mut Context<SettingsWindowView>) -> Div {
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let m = Messages::current(cx);
    let prefs = view
        .settings_runtime
        .as_ref()
        .map(|s| s.session_log_preferences())
        .unwrap_or_default();
    let mut rows = Vec::new();

    let anchor = "system-session-logs-enable";
    let label = m.text("settings.sessionLogs.enableAutoSave");
    let focus = view.select_trigger("session-log-enable-control", cx);
    let enabled = prefs.enabled;
    let toggle = render_toggle(
        "session-log-enable-control",
        &tokens,
        enabled,
        move |view, _, cx| save(view, SessionLogChange::Enabled(!enabled), cx),
        cx,
    )
    .labelled_focus(focus.clone(), label);
    rows.push(settings_anchor(
        div().id(anchor).child(setting_row(
            &tokens,
            label,
            Some(m.text("settings.sessionLogs.enableAutoSaveDesc")),
            toggle,
        )),
        anchor,
        focus,
        view,
        &tokens,
        cx,
    ));

    let anchor = "system-session-logs-directory";
    let focus = view.select_trigger(anchor, cx);
    let path = prefs.directory.as_ref();
    let displayed = path
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| m.text("settings.sessionLogs.noDirectory").to_owned());
    let controls = div()
        .flex()
        .w_full()
        .items_center()
        .gap(px(8.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_family(MONO_FONT_FAMILY)
                .text_size(px(14.))
                .border_1()
                .border_color(ui.input)
                .bg(tokens.background)
                .rounded_md()
                .px(px(12.))
                .py(px(8.))
                .child(displayed),
        )
        .child(
            NcButton::new("session-log-browse", &ui)
                .content(
                    div()
                        .text_size(px(14.))
                        .child(m.text("settings.sessionLogs.browse")),
                )
                .accessibility_label(m.text("settings.sessionLogs.browse"))
                .variant(NcButtonVariant::Outline)
                .size(NcButtonSize::Sm)
                .track_focus(&focus)
                .on_click(cx.listener(|view, _, window, cx| browse(view, window, cx))),
        )
        .when_some(path.cloned(), |el, path| {
            let label = m.text("settings.sessionLogs.openFolder");
            el.child(
                div()
                    .id("session-log-open-folder-tooltip")
                    .tooltip(move |window, cx| netcatty_ui::controls::text_tooltip(label).build(window, cx))
                    .child(
                        NcButton::new("session-log-open-folder", &ui)
                            .icon(IconName::FolderOpen)
                            .icon_size(px(16.))
                            .variant(NcButtonVariant::Ghost)
                            .size(NcButtonSize::Icon)
                            .accessibility_label(label)
                            .on_click(cx.listener(move |_, _, _, _| {
                                if !path.is_dir() {
                                    toast_error(
                                        format!("Directory does not exist: {}", path.display()),
                                        None,
                                    );
                                } else if let Err(error) = open_directory_in_os(&path) {
                                    toast_error(error, None);
                                }
                            })),
                    ),
            )
        });
    let directory_row = div()
        .id(anchor)
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .text_size(px(14.))
                .line_height(px(20.))
                .font_weight(FontWeight::MEDIUM)
                .child(m.text("settings.sessionLogs.directory")),
        )
        .child(controls)
        .child(
            div()
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(tokens.muted_foreground)
                .child(m.text("settings.sessionLogs.directoryHint")),
        );
    rows.push(settings_anchor(
        directory_row,
        anchor,
        focus,
        view,
        &tokens,
        cx,
    ));

    let anchor = "system-session-logs-format";
    let selected = prefs.format.preference();
    let options = [
        ("txt", m.text("settings.sessionLogs.formatTxt")),
        ("raw", m.text("settings.sessionLogs.formatRaw")),
        ("html", m.text("settings.sessionLogs.formatHtml")),
    ];
    let select = render_select_dropdown(
        "session-log-format-control",
        view,
        &tokens,
        selected,
        &options,
        176.,
        |view, chosen, _, cx| {
            let format = match chosen.as_ref() {
                "txt" => LogFormat::Text,
                "raw" => LogFormat::Raw,
                "html" => LogFormat::Html,
                _ => return,
            };
            save(view, SessionLogChange::Format(format), cx);
        },
        cx,
    );
    rows.push(settings_anchor(
        div().id(anchor).child(setting_row(
            &tokens,
            m.text("settings.sessionLogs.format"),
            Some(m.text("settings.sessionLogs.formatDesc")),
            select,
        )),
        anchor,
        view.select_trigger("session-log-format-control", cx),
        view,
        &tokens,
        cx,
    ));

    let anchor = "system-session-logs-timestamps";
    let label = m.text("settings.sessionLogs.timestamps");
    let focus = view.select_trigger("session-log-timestamps-control", cx);
    let timestamps = prefs.timestamps;
    let toggle = render_toggle(
        "session-log-timestamps-control",
        &tokens,
        timestamps,
        move |view, _, cx| save(view, SessionLogChange::Timestamps(!timestamps), cx),
        cx,
    )
    .labelled_focus(focus.clone(), label);
    rows.push(settings_anchor(
        div().id(anchor).child(setting_row(
            &tokens,
            label,
            Some(m.text("settings.sessionLogs.timestampsDesc")),
            toggle,
        )),
        anchor,
        focus,
        view,
        &tokens,
        cx,
    ));
    let clear_label = if view.session_log_clear.pending {
        m.text("settings.system.clearing")
    } else {
        m.text("settings.sessionLogs.clearAll")
    };
    let danger = tokens.destructive;
    let clear_button = NcButton::new("session-log-clear", &ui)
        .variant(NcButtonVariant::Outline)
        .size(NcButtonSize::Sm)
        .accessibility_label(clear_label)
        .content(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(14.))
                .text_color(danger)
                .child(Icon::new(IconName::Trash).size(px(14.)).text_color(danger))
                .child(clear_label),
        )
        .disabled(path.is_none() || view.session_log_clear.pending)
        .on_click(cx.listener(|view, _, window, cx| confirm_clear(view, window, cx)));
    rows.push(
        div()
            .border_t_1()
            .border_color(tokens.border.alpha(0.60))
            .pt(px(8.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(super::sections::setting_footer(
                &tokens,
                m.text("settings.sessionLogs.clearAll"),
                m.text("settings.sessionLogs.clearAllDesc"),
                clear_button,
            ))
            .when_some(view.session_log_clear.result.as_ref(), |el, counts| {
                let result = m.format(
                    "settings.system.clearResult",
                    &[
                        ("deleted", &counts.deleted.to_string()),
                        ("failed", &counts.failed.to_string()),
                    ],
                );
                el.child(
                    div()
                        .id("session-log-clear-result")
                        .role(Role::Status)
                        .aria_label(result.clone())
                        .text_size(px(14.))
                        .text_color(tokens.muted_foreground)
                        .child(result),
                )
            })
            .into_any_element(),
    );

    section_block(
        &tokens,
        m.text("settings.sessionLogs.title"),
        spaced_setting_card(&tokens, rows),
    )
    .child(
        div()
            .mt(px(16.))
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(tokens.muted_foreground)
            .child(m.text("settings.sessionLogs.hint")),
    )
}
