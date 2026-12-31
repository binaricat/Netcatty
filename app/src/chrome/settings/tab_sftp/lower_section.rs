use super::*;
use crate::chrome::i18n::Messages;
use crate::chrome::settings::sections::{SelectLayout, render_settings_select};
use crate::theme::NetcattyTokens;

const EXT: &str = "settings.sftp.assoc.ext";
const OPENER: &str = "settings.sftp.assoc.opener";
const SYSTEM: &str = "System Application";
const BUILTIN: &str = "Built-in Editor";
const ASK: &str = "Ask every time";

fn app_label(path: &str, messages: Messages) -> String {
    if path.eq_ignore_ascii_case(BUILTIN) || path == "builtin-editor" {
        return messages.text("sftp.opener.builtInEditor").into();
    }
    crate::chrome::editor::application_picker::application_name(path).to_owned()
}

fn extension_label(extension: &str, messages: Messages) -> String {
    let key = extension.trim_start_matches('.');
    if key == "file" {
        messages.text("sftp.opener.noExtension").into()
    } else {
        format!(".{key}")
    }
}

enum ChooseFor {
    Default,
    Rule(LocalSftpAssociation),
    New,
}

fn choose_application(
    view: &mut SettingsWindowView,
    target: ChooseFor,
    w: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    if view.state.sftp_assoc_picking {
        return;
    }
    view.state.sftp_assoc_picking = true;
    cx.notify();
    let field = UiInputRegistry::input(view.input_owner, OPENER, cx);
    let picker = crate::chrome::editor::application_picker::choose(w, cx);
    cx.spawn_in(w, async move |view, cx| {
        let result = picker.await;
        let _ = view.update_in(cx, |view, w, cx| {
            view.state.sftp_assoc_picking = false;
            cx.notify();
            let path = match result {
                Ok(Some(p)) if p.is_absolute() => p.to_string_lossy().into_owned(),
                Err(error) => {
                    crate::chrome::overlays::toast_error(error.to_string(), None);
                    return;
                }
                _ => return,
            };
            match target {
                ChooseFor::Default => {
                    view.state.sftp_default_app_path = Some(path);
                    view.state.sftp_default_opener = SYSTEM;
                }
                ChooseFor::Rule(old) => {
                    // A picker can outlive a settings refresh. Never mutate a different row.
                    let Some(row) = view
                        .state
                        .sftp_associations
                        .iter_mut()
                        .find(|a| a.extension == old.extension && a.opener == old.opener)
                    else {
                        return;
                    };
                    row.opener = path;
                }
                ChooseFor::New => {
                    if !view.state.sftp_assoc_adding
                        || field != UiInputRegistry::input(view.input_owner, OPENER, cx)
                    {
                        return;
                    }
                    UiInputRegistry::set_value(OPENER, &path, w, cx);
                    view.state.sftp_assoc_error = None;
                    return;
                }
            }
            view.persist_settings(cx);
        });
    })
    .detach();
}

fn confirm_remove(
    assoc: LocalSftpAssociation,
    w: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    let m = Messages::current(cx);
    let label = extension_label(&assoc.extension, m);
    let mut title = m.format(
        "settings.sftpFileAssociations.removeConfirm",
        &[("ext", label.trim_start_matches('.'))],
    );
    if assoc.extension.trim_start_matches('.') == "file" {
        title = title.replace(&format!(".{label}"), &label);
    }
    let response = w.prompt(
        PromptLevel::Warning,
        &title,
        None,
        &[
            PromptButton::ok(m.text("action.remove")),
            PromptButton::cancel(m.text("common.cancel")),
        ],
        cx,
    );
    cx.spawn(async move |view, cx| {
        if !matches!(response.await, Ok(0)) {
            return;
        }
        let _ = view.update(cx, |view, cx| {
            let rows = &mut view.state.sftp_associations;
            if let Some(index) = rows
                .iter()
                .position(|a| a.extension == assoc.extension && a.opener == assoc.opener)
            {
                rows.remove(index);
                view.persist_settings(cx);
                cx.notify();
            }
        });
    })
    .detach();
}

pub(super) fn create_rule(
    view: &mut SettingsWindowView,
    w: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    let owner = view.input_owner;
    let m = Messages::current(cx);
    let raw = UiInputRegistry::value(owner, EXT, cx);
    let input = UiInputRegistry::value(owner, OPENER, cx);
    let Some(ext) =
        normalize_extension(&raw).filter(|ext| !ext[1..].contains(['.', '/', '\\', '*', '?']))
    else {
        view.state.sftp_assoc_error = Some(format!(
            "{} · .yaml, .json",
            m.text("settings.sftpFileAssociations.extension")
        ));
        cx.notify();
        return;
    };
    let ext = ext[1..].to_string();
    let opener = input.trim();
    let opener = if opener == m.text("sftp.opener.builtInEditor")
        || opener.eq_ignore_ascii_case(BUILTIN)
        || opener == "builtin-editor"
    {
        BUILTIN
    } else if std::path::Path::new(opener).is_absolute() {
        opener
    } else {
        view.state.sftp_assoc_error = Some(format!(
            "{} · {}",
            m.text("sftp.opener.builtInEditor"),
            m.text("sftp.opener.systemAppDescription")
        ));
        cx.notify();
        return;
    };
    let rows = &mut view.state.sftp_associations;
    let same = |row: &LocalSftpAssociation| {
        row.extension
            .trim_start_matches('.')
            .eq_ignore_ascii_case(&ext)
    };
    let index = rows.iter().position(same).unwrap_or(rows.len());
    rows.retain(|row| !same(row));
    rows.insert(
        index,
        LocalSftpAssociation {
            extension: ext,
            opener: opener.to_string(),
        },
    );
    view.persist_settings(cx);
    view.finish_sftp_dialog(false, w, cx);
}

fn default_opener(
    view: &SettingsWindowView,
    t: &NetcattyTokens,
    ui: &UiTokens,
    m: Messages,
    cx: &mut Context<SettingsWindowView>,
) -> Div {
    let current = view.state.sftp_default_opener;
    let labels = [
        (ASK, m.text("settings.sftp.defaultOpener.ask").to_owned()),
        (BUILTIN, m.text("sftp.opener.builtInEditor").to_owned()),
        (
            SYSTEM,
            view.state
                .sftp_default_app_path
                .as_deref()
                .map(|path| app_label(path, m))
                .unwrap_or_else(|| m.text("settings.sftp.defaultOpener.systemApp").into()),
        ),
    ];
    let current_label = labels
        .iter()
        .find(|(key, _)| *key == current)
        .map(|(_, label)| label.clone())
        .unwrap_or_else(|| labels[0].1.clone());
    let select = render_settings_select(
        "sftp-default-opener",
        view,
        t,
        current.into(),
        current_label.into(),
        labels
            .into_iter()
            .map(|(key, label)| NcSelectOption::new(key, label))
            .collect(),
        SelectLayout::Fixed {
            width: 224.,
            disabled: view.state.sftp_assoc_picking,
        },
        None,
        |v, selected, w, cx| {
            if v.state.sftp_assoc_picking {
                return;
            }
            if selected.as_ref() == SYSTEM {
                choose_application(v, ChooseFor::Default, w, cx);
                return;
            }
            v.state.sftp_default_app_path = None;
            v.state.sftp_default_opener = if selected.as_ref() == BUILTIN {
                BUILTIN
            } else {
                ASK
            };
            v.persist_settings(cx);
            cx.notify();
        },
        cx,
    );
    let row = div()
        .w_full()
        .py(px(12.))
        .flex()
        .items_center()
        .gap(px(16.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(t.muted_foreground)
                .child(m.text("settings.sftp.defaultOpener.desc")),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .items_end()
                .gap(px(8.))
                .flex_shrink_0()
                .child(select)
                .when(current == SYSTEM, |el| {
                    el.child(
                        div()
                            .debug_selector(|| "sftp-default-reselect".into())
                            .child(
                                NcButton::new("sftp-default-reselect", ui)
                                    .variant(NcButtonVariant::Outline)
                                    .size(NcButtonSize::Sm)
                                    .font_size(px(14.))
                                    .label(m.text("settings.sftp.defaultOpener.systemApp"))
                                    .disabled(view.state.sftp_assoc_picking)
                                    .on_click(cx.listener(|v, _, w, cx| {
                                        choose_application(v, ChooseFor::Default, w, cx)
                                    })),
                            ),
                    )
                }),
        );
    section_block(
        t,
        m.text("settings.sftp.defaultOpener"),
        setting_card(t, vec![row.at_setting("sftp-default-opener", view, cx)]).into_any_element(),
    )
}

// Electron uses the same outline at half the normal stroke for its large empty state.
fn empty_icon(cx: &App) -> Icon {
    static OUTLINE: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    let data = OUTLINE.get_or_init(|| {
        let svg = cx
            .asset_source()
            .load(IconName::FileType.path().as_ref())
            .ok()??;
        Some(
            std::str::from_utf8(&svg)
                .ok()?
                .replace(r#"stroke-width="2""#, r#"stroke-width="1""#),
        )
    });
    match data {
        Some(svg) => Icon::empty().data(svg.as_bytes()),
        None => Icon::new(IconName::FileType),
    }
}

fn association_list(
    view: &SettingsWindowView,
    t: &NetcattyTokens,
    ui: &UiTokens,
    m: Messages,
    cx: &mut Context<SettingsWindowView>,
) -> Div {
    let mut table = div()
        .w_full()
        .rounded(px(RADIUS_LG))
        .border_1()
        .border_color(t.border)
        .bg(t.card)
        .overflow_hidden()
        .text_size(px(14.))
        .line_height(px(20.));
    if view.state.sftp_associations.is_empty() {
        return table
            .debug_selector(|| "sftp-assoc-empty".into())
            .py(px(48.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .items_center()
            .text_color(t.muted_foreground)
            .child(
                empty_icon(cx)
                    .size(px(48.))
                    .text_color(t.muted_foreground.alpha(0.5)),
            )
            .child(m.text("settings.sftpFileAssociations.noAssociations"));
    }
    let line = || {
        div()
            .w_full()
            .flex()
            .items_center()
            .px(px(16.))
            .gap(px(12.))
    };
    table = table.child(
        line()
            .py(px(8.))
            .bg(t.muted.alpha(0.5))
            .font_weight(FontWeight::MEDIUM)
            .child(
                div()
                    .w(relative(0.395))
                    .child(m.text("settings.sftpFileAssociations.extension")),
            )
            .child(m.text("settings.sftpFileAssociations.application")),
    );
    let hover = t.muted.alpha(0.3);
    for (index, row) in view.state.sftp_associations.iter().enumerate() {
        let path = row.opener.clone();
        let mut controls = div().w(px(80.)).flex().justify_end().gap(px(4.));
        for (action, icon, label) in [
            ("edit", IconName::Pencil, m.text("common.edit")),
            (
                "rm",
                IconName::Trash,
                m.text("settings.sftpFileAssociations.remove"),
            ),
        ] {
            let selected = row.clone();
            let id = format!("sftp-assoc-{action}-{index}");
            let color = if action == "rm" {
                t.destructive
            } else {
                t.foreground
            };
            let bg = if action == "rm" {
                color.alpha(0.10)
            } else {
                t.muted
            };
            let ui = *ui;
            controls = controls.child(
                div()
                    .id(SharedString::from(id.clone()))
                    .debug_selector(move || id)
                    .role(Role::Button)
                    .aria_label(label)
                    .size(px(28.))
                    .rounded_md()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(color)
                    .hover(move |s| s.bg(bg))
                    .cursor_pointer()
                    .tooltip(move |w, cx| {
                        netcatty_ui::controls::nc_tooltip_builder(label, ui)(w, cx)
                    })
                    .child(Icon::new(icon).size(px(14.)))
                    .when(view.state.sftp_assoc_picking, |el| el.opacity(0.5))
                    .when(!view.state.sftp_assoc_picking, |el| {
                        el.on_click(cx.listener(move |v, _, w, cx| {
                            if action == "rm" {
                                confirm_remove(selected.clone(), w, cx);
                            } else {
                                choose_application(v, ChooseFor::Rule(selected.clone()), w, cx);
                            }
                        }))
                    }),
            );
        }
        let ui = *ui;
        table = table.child(
            line()
                .py(px(12.))
                .border_t_1()
                .border_color(t.border)
                .hover(move |s| s.bg(hover))
                .child(
                    div().w(relative(0.395)).flex().child(
                        div()
                            .truncate()
                            .px(px(6.))
                            .py(px(2.))
                            .rounded_sm()
                            .bg(t.muted)
                            .font_family(if cfg!(target_os = "macos") {
                                "Menlo"
                            } else {
                                crate::theme::MONO_FONT_FAMILY
                            })
                            .line_height(px(16.))
                            .text_size(px(12.))
                            .child(extension_label(&row.extension, m)),
                    ),
                )
                .child(
                    div()
                        .id(("sftp-assoc-app", index))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(t.muted_foreground)
                        .child(app_label(&path, m))
                        .when(std::path::Path::new(&path).is_absolute(), |el| {
                            el.tooltip(move |w, cx| {
                                netcatty_ui::controls::nc_tooltip_builder(path.clone(), ui)(w, cx)
                            })
                        }),
                )
                .child(controls),
        );
    }
    table
}

#[allow(clippy::too_many_arguments)]
pub(super) fn attach_sftp_lower_section(
    root: Div,
    view: &SettingsWindowView,
    t: &NetcattyTokens,
    ui: &UiTokens,
    m: Messages,
    ext: Entity<gpui_kit::component::input::InputState>,
    opener: Entity<gpui_kit::component::input::InputState>,
    cx: &mut Context<SettingsWindowView>,
) -> Div {
    let header = div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(px(14.))
                .line_height(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.foreground)
                .child(m.text("settings.sftpFileAssociations.title")),
        )
        .child(
            div().debug_selector(|| "sftp-assoc-toggle".into()).child(
                NcButton::new("sftp-assoc-toggle", ui)
                    .variant(NcButtonVariant::Ghost)
                    .size(NcButtonSize::Sm)
                    .height(px(20.))
                    .track_focus(&view.select_trigger("sftp-assoc-toggle", cx))
                    .label(m.text("common.add"))
                    .on_click(cx.listener(|v, _, w, cx| v.open_sftp_dialog(false, w, cx))),
            ),
        );
    let list = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .flex()
                .flex_col()
                .child(header.at_setting("sftp-file-associations-list", view, cx))
                .child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .text_color(t.muted_foreground)
                        .child(m.text("settings.sftpFileAssociations.desc")),
                ),
        )
        .when(view.state.sftp_assoc_adding, |list| {
            let browse = view.select_trigger("sftp-assoc-browse", cx);
            let mut fields = vec![ext.focus_handle(cx), opener.focus_handle(cx)];
            if !view.state.sftp_assoc_picking {
                fields.push(browse.clone());
            }
            list.child(
                view.sftp_dialog(fields, ui, cx)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(div().flex().gap(px(8.)).text_size(px(13.))
                                .child(div().w(px(112.)).child(m.text("settings.sftpFileAssociations.extension")))
                                .child(m.text("settings.sftpFileAssociations.application")))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .w(px(112.))
                                            .debug_selector(|| "sftp-assoc-ext".into())
                                            .child(
                                                NcInput::new(&ext, ui)
                                                    .size(NcInputSize::Compact)
                                                    .monospace(true),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .debug_selector(|| "sftp-assoc-opener".into())
                                            .child(
                                                NcInput::new(&opener, ui)
                                                    .size(NcInputSize::Compact),
                                            ),
                                    )
                                    .child(
                                        div().debug_selector(|| "sftp-assoc-browse".into()).child(
                                            NcButton::new("sftp-assoc-browse", ui)
                                                .track_focus(&browse)
                                                .variant(NcButtonVariant::Outline)
                                                .size(NcButtonSize::IconXs)
                                                .icon(IconName::Folder)
                                                .accessibility_label(
                                                    m.text("sftp.opener.systemApp"),
                                                )
                                                .disabled(view.state.sftp_assoc_picking)
                                                .on_click(cx.listener(|v, _, w, cx| {
                                                    choose_application(v, ChooseFor::New, w, cx)
                                                })),
                                        ),
                                    ),
                            )
                            .when_some(view.state.sftp_assoc_error.clone(), |el, err| {
                                el.child(
                                    div()
                                        .debug_selector(|| "sftp-assoc-error".into())
                                        .text_size(px(12.))
                                        .text_color(t.destructive)
                                        .child(err),
                                )
                            }),
                    ),
            )
        })
        .child(association_list(view, t, ui, m, cx));
    root.child(default_opener(view, t, ui, m, cx)).child(list)
}
