use super::VaultAction;
mod cards;
mod plugin;
use crate::chrome::i18n::Messages;
use crate::model::HostGroup;
pub(super) use cards::heading;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::InputState;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_domain::importers::ImportFormat;
use netcatty_forms::{NcInput, NcInputSize};
use netcatty_ui::prelude::NcButton;
use netcatty_ui::prelude::UiTokens;
pub use plugin::PluginImportUi;
mod destination;
pub use destination::{DestinationForm, GroupMode};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ImportStep {
    #[default]
    Formats,
    Encoding,
    SshMode,
    Source(ImportFormat),
    Destination,
}

#[derive(Debug, Clone, Copy, Default)]
pub enum FileChoice {
    #[default]
    Auto,
    Utf8,
    Gb18030,
    Folder,
    Managed,
}

impl ImportStep {
    pub fn title(self) -> &'static str {
        match self {
            Self::Source(ImportFormat::SecureCrt) => "vault.import.securecrt.promptTitle",
            Self::Source(_) => "vault.import.finalshell.promptTitle",
            Self::Destination => "vault.import.destination.settings",
            _ => "vault.import.title",
        }
    }
    pub fn description(self) -> &'static str {
        match self {
            Self::Encoding => "vault.import.mobaxterm.chooseEncoding",
            Self::SshMode => "vault.import.sshConfig.chooseMode",
            Self::Source(_) => "",
            Self::Destination => "",
            Self::Formats => "vault.import.desc",
        }
    }
}

pub(super) fn render<V: 'static>(
    step: ImportStep,
    plugin: Option<&PluginImportUi>,
    form: &DestinationForm,
    groups: &[HostGroup],
    ui: &UiTokens,
    width: f32,
    action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let messages = Messages::current(cx);
    if let Some(plugin) = plugin.filter(|plugin| plugin.active()) {
        return plugin.render_active(ui, action, cx);
    }
    let (format, choices): (_, &[(&str, &str, &str, FileChoice)]) = match step {
        ImportStep::Destination => return form.controls(groups, ui, width, action, cx),
        ImportStep::Formats => {
            let summary = form.summary(groups, messages, cx);
            return div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(cards::format_cards(
                    ui,
                    width,
                    form.valid(groups, cx),
                    action.clone(),
                    cx,
                ))
                .when_some(
                    plugin.filter(|p| !p.importers.is_empty() || p.error.is_some()),
                    |row, plugin| {
                        row.child(plugin.render_options(
                            ui,
                            width,
                            form.valid(groups, cx),
                            action.clone(),
                            cx,
                        ))
                    },
                )
                .child(cards::footer(ui, messages, summary, action, cx))
                .into_any_element();
        }
        ImportStep::SshMode => (
            ImportFormat::OpenSshConfig,
            &[
                (
                    "copy",
                    "vault.import.sshConfig.importOnly",
                    "vault.import.sshConfig.importOnlyDesc",
                    FileChoice::Auto,
                ),
                (
                    "managed",
                    "vault.import.sshConfig.managed",
                    "vault.import.sshConfig.managedDesc",
                    FileChoice::Managed,
                ),
            ],
        ),
        ImportStep::Encoding => (
            ImportFormat::MobaxtermIni,
            &[
                (
                    "auto",
                    "vault.import.mobaxterm.auto",
                    "vault.import.mobaxterm.autoDesc",
                    FileChoice::Auto,
                ),
                (
                    "utf8",
                    "vault.import.mobaxterm.utf8",
                    "vault.import.mobaxterm.utf8Desc",
                    FileChoice::Utf8,
                ),
                (
                    "gb18030",
                    "vault.import.mobaxterm.gb18030",
                    "vault.import.mobaxterm.gb18030Desc",
                    FileChoice::Gb18030,
                ),
            ],
        ),
        ImportStep::Source(ImportFormat::SecureCrt) => (
            ImportFormat::SecureCrt,
            &[
                (
                    "folder",
                    "vault.import.securecrt.folder",
                    "vault.import.securecrt.folderDesc",
                    FileChoice::Folder,
                ),
                (
                    "file",
                    "vault.import.securecrt.file",
                    "vault.import.securecrt.fileDesc",
                    FileChoice::Auto,
                ),
            ],
        ),
        ImportStep::Source(fmt) => (
            fmt,
            &[
                (
                    "folder",
                    "vault.import.finalshell.folder",
                    "vault.import.finalshell.folderDesc",
                    FileChoice::Folder,
                ),
                (
                    "file",
                    "vault.import.finalshell.file",
                    "vault.import.finalshell.fileDesc",
                    FileChoice::Auto,
                ),
            ],
        ),
    };
    let back = action.clone();
    div()
        .flex()
        .flex_col()
        .gap(px(16.))
        .when(!matches!(step, ImportStep::Source(_)), |column| {
            column.child(
                div()
                    .text_center()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(ui.muted_foreground)
                    .child(messages.text(if step == ImportStep::SshMode {
                        "vault.import.sshConfig.modeQuestion"
                    } else {
                        "vault.import.mobaxterm.encodingQuestion"
                    })),
            )
        })
        .child(
            div()
                .grid()
                .grid_cols(if step == ImportStep::Encoding && width < 640. {
                    1
                } else {
                    choices.len() as u16
                })
                .gap(px(if step == ImportStep::SshMode {
                    16.
                } else {
                    12.
                }))
                .children(choices.iter().map(|&(id, label, desc, choice)| {
                    let choose = action.clone();
                    cards::choice(ui, id, messages.text(label), messages.text(desc), step).on_click(
                        cx.listener(move |v, _, w, cx| {
                            choose(v, VaultAction::PickImport(format, choice), w, cx)
                        }),
                    )
                })),
        )
        .when(step == ImportStep::SshMode, |column| {
            column.child(
                div()
                    .text_center()
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(ui.muted_foreground)
                    .child(messages.text("vault.import.sshConfig.managedDestinationHint")),
            )
        })
        .when(matches!(step, ImportStep::Encoding), |column| {
            column.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_center()
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ui.muted_foreground)
                            .child(messages.text("vault.import.mobaxterm.masterPassword")),
                    )
                    .child(
                        NcInput::new(&form.moba_password, ui)
                            .size(NcInputSize::HostField)
                            .height(px(40.)),
                    )
                    .child(
                        div()
                            .text_center()
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .text_color(ui.muted_foreground)
                            .child(messages.text("vault.import.mobaxterm.masterPasswordHint")),
                    ),
            )
        })
        .child(
            div()
                .id("vault-import-back")
                .role(Role::Button)
                .aria_label(messages.text("common.back"))
                .focusable()
                .tab_index(0)
                .text_center()
                .line_height(px(16.))
                .debug_selector(|| "vault-import-back".into())
                .text_size(px(12.))
                .text_color(ui.muted_foreground)
                .cursor_pointer()
                .on_click(cx.listener(move |v, _, w, cx| {
                    back(v, VaultAction::SetImportStep(ImportStep::Formats), w, cx)
                }))
                .child(messages.text("common.back")),
        )
        .into_any_element()
}

#[derive(Debug, PartialEq, Eq)]
pub enum ImportStage {
    Reading,
    Parsing,
    Preparing,
    Saving,
    Complete {
        imported: usize,
        skipped: usize,
        duplicates: usize,
    },
    Failed(String),
}

pub struct ImportProgress {
    pub stage: ImportStage,
    pub percent: usize,
    pub format: &'static str,
    pub selection: String,
    pub current: String,
    pub completed: usize,
    pub total: usize,
}

impl ImportProgress {
    pub fn running(&self) -> bool {
        !matches!(
            self.stage,
            ImportStage::Complete { .. } | ImportStage::Failed(_)
        )
    }

    pub fn cancellable(&self) -> bool {
        self.running() && self.stage != ImportStage::Saving
    }
}

fn stage_row(left: impl IntoElement, right: String) -> Div {
    div()
        .flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .text_size(px(12.))
        .line_height(px(16.))
        .child(div().min_w_0().truncate().child(left))
        .child(div().flex_shrink_0().child(right))
}

pub(super) fn render_progress_panel<V: 'static>(
    progress: &ImportProgress,
    ui: &UiTokens,
    window: &Window,
    action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let m = Messages::current(cx);
    let running = progress.running();
    let failed = matches!(progress.stage, ImportStage::Failed(_));
    let stage = m.text(match progress.stage {
        ImportStage::Reading => "vault.import.progress.reading",
        ImportStage::Parsing => "vault.import.progress.parsing",
        ImportStage::Preparing => "vault.import.progress.preparing",
        ImportStage::Saving => "vault.import.progress.saving",
        ImportStage::Complete { .. } => "vault.import.progress.complete",
        ImportStage::Failed(_) => "vault.import.progress.failed",
    });
    let selection_tip = progress.selection.clone();
    let title = if running {
        m.text("vault.import.progress.title")
    } else {
        stage
    };
    let file = if progress.total > 1 {
        m.format(
            "vault.import.progress.fileSummary",
            &[
                ("name", &progress.selection),
                ("count", &progress.total.to_string()),
            ],
        )
    } else {
        progress.selection.clone()
    };
    let detail = match &progress.stage {
        ImportStage::Complete {
            imported,
            skipped,
            duplicates,
        } => m.format(
            "vault.import.progress.summary",
            &[
                ("count", &imported.to_string()),
                ("skipped", &skipped.to_string()),
                ("duplicates", &duplicates.to_string()),
            ],
        ),
        ImportStage::Failed(error) => error.clone(),
        _ => m.text("vault.import.progress.keepOpen").to_owned(),
    };
    let (color, symbol) = if running {
        (ui.primary, IconName::LoaderCircle)
    } else if failed {
        (ui.destructive, IconName::CircleAlert)
    } else {
        (rgb(0x10b981).into(), IconName::CircleCheck)
    };
    let icon = Icon::new(symbol).size(px(28.)).text_color(color);
    let icon = if running {
        icon.with_animation(
            "vault-import-progress-spinner",
            Animation::new(std::time::Duration::from_secs(1)).repeat(),
            |icon, phase| icon.transform(Transformation::rotate(percentage(phase))),
        )
        .into_any_element()
    } else {
        icon.into_any_element()
    };
    let button = if running {
        "vault-import-progress-cancel"
    } else {
        "vault-import-progress-close"
    };
    let viewport = window.viewport_size();
    let button_label = m.text(if running {
        "common.cancel"
    } else {
        "common.close"
    });
    let announcement = if running {
        stage.to_owned()
    } else {
        format!("{stage}. {detail}")
    };
    div()
        .id("vault-import-progress")
        .debug_selector(|| "vault-import-progress".into())
        .role(Role::Status)
        .aria_label(announcement)
        .absolute()
        .bottom(px(16.))
        .right(px(16.))
        .w((viewport.width - px(32.)).min(px(384.)))
        .max_h(viewport.height - px(crate::chrome::top_tabs::titlebar_height(cx) + 32.))
        .overflow_y_scroll()
        .occlude()
        .rounded(px(16.))
        .border_1()
        .border_color(ui.border.alpha(0.70))
        .bg(ui.background)
        .px(px(16.))
        .py(px(24.))
        .shadow(vec![BoxShadow::new(px(0.), px(25.), black().alpha(0.25))
            .blur_radius(px(50.))
            .spread_radius(px(-12.))])
        .text_color(ui.muted_foreground)
        .text_center()
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(20.))
                .w_full()
                .child(
                    div()
                        .size(px(56.))
                        .rounded(px(16.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(color.alpha(0.1))
                        .child(icon),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .w_full()
                        .child(
                            div()
                                .text_size(px(20.))
                                .line_height(px(28.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(ui.foreground)
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(px(14.))
                                .line_height(px(20.))
                                .truncate()
                                .id("vault-import-selection-name")
                                .tooltip(move |w, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new(
                                        selection_tip.clone(),
                                    )
                                    .build(w, cx)
                                })
                                .child(format!("{} · {file}", progress.format)),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(
                            div()
                                .id("vault-import-progress-bar")
                                .role(Role::ProgressIndicator)
                                .aria_label(stage)
                                .aria_min_numeric_value(0.)
                                .aria_max_numeric_value(100.)
                                .aria_numeric_value(progress.percent as f64)
                                .h(px(8.))
                                .w_full()
                                .overflow_hidden()
                                .rounded_full()
                                .bg(ui.muted)
                                .child(
                                    div()
                                        .h_full()
                                        .rounded_full()
                                        .bg(if failed { ui.destructive } else { ui.primary })
                                        .w(relative(progress.percent as f32 / 100.)),
                                ),
                        )
                        .child(stage_row(stage, format!("{}%", progress.percent)))
                        .when(running && progress.total > 1, |rows| {
                            let tip = progress.current.clone();
                            rows.child(stage_row(
                                div()
                                    .id("vault-import-current-file")
                                    .truncate()
                                    .tooltip(move |w, cx| {
                                        gpui_kit::component::tooltip::Tooltip::new(tip.clone())
                                            .build(w, cx)
                                    })
                                    .child(progress.current.clone()),
                                m.format(
                                    "vault.import.progress.fileCount",
                                    &[
                                        ("completed", &progress.completed.to_string()),
                                        ("total", &progress.total.to_string()),
                                    ],
                                ),
                            ))
                        }),
                )
                .child(
                    div()
                        .w_full()
                        .text_size(px(if running { 12. } else { 14. }))
                        .line_height(px(if running { 16. } else { 20. }))
                        .when(failed, |d| d.text_color(ui.destructive))
                        .child(detail),
                )
                .child(
                    div()
                        .id(button)
                        .debug_selector(move || button.into())
                        .role(Role::Button)
                        .when(progress.stage != ImportStage::Saving, |d| {
                            d.focusable().tab_index(0)
                        })
                        .aria_label(button_label)
                        .w_full()
                        .rounded(px(10.4))
                        .px(px(16.))
                        .py(px(8.))
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .font_weight(FontWeight::MEDIUM)
                        .when(running, |d| {
                            d.border_1()
                                .border_color(ui.border)
                                .text_color(ui.foreground)
                        })
                        .when(!running, |d| {
                            d.bg(ui.primary).text_color(ui.primary_foreground)
                        })
                        .when_else(
                            progress.stage == ImportStage::Saving,
                            |d| d.opacity(0.5),
                            |d| {
                                d.hover(|s| {
                                    s.bg(if running {
                                        ui.muted
                                    } else {
                                        ui.primary.alpha(0.9)
                                    })
                                })
                                .cursor_pointer()
                                .on_click(cx.listener(
                                    move |v, _, w, cx| {
                                        action(
                                            v,
                                            if running {
                                                VaultAction::CancelImportProgress
                                            } else {
                                                VaultAction::CloseImportProgress
                                            },
                                            w,
                                            cx,
                                        )
                                    },
                                ))
                            },
                        )
                        .child(button_label),
                ),
        )
        .into_any_element()
}
