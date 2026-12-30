use super::*;

pub(super) fn script_run_action(
    payload: &serde_json::Map<String, Value>,
    action: &'static str,
) -> Option<VaultToolArtifact> {
    Some(VaultToolArtifact::ScriptAction {
        action,
        run_id: read_str(payload.get("runId"))?,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultArtifactVisual {
    NoteCreate,
    NoteUpdate,
    NoteRead,
    NoteList,
    NoteImport,
    Host,
    HostCreate,
    HostImport,
    HostList,
    Snippet,
    SnippetCreate,
    SnippetUpdate,
    SnippetList,
    SnippetDeleted,
    Script,
    ScriptCreate,
    ScriptUpdate,
    ScriptList,
    ScriptDeleted,
    ScriptRun,
    ScriptRuns,
    ScriptAction,
    SnippetRun,
    ScriptReference,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultArtifactPresentation {
    pub title: String,
    pub subtitle: Option<String>,
    pub clickable: bool,
    pub visual: VaultArtifactVisual,
    pub selector: &'static str,
    pub navigation: Option<VaultArtifactNavigation>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VaultArtifactNavigation {
    Snippets,
    Notes,
    Hosts,
    Snippet(String),
    Note(String),
    Host(String),
}

pub type VaultArtifactNavigate = Rc<dyn Fn(VaultArtifactNavigation, &mut Window, &mut App)>;

pub(super) fn vault_presentation(
    title: String,
    subtitle: Option<String>,
    clickable: bool,
    visual: VaultArtifactVisual,
    selector: &'static str,
) -> VaultArtifactPresentation {
    VaultArtifactPresentation {
        title,
        subtitle,
        clickable,
        visual,
        selector,
        navigation: None,
    }
}

/// Presentation of a vault artifact, mirroring `getArtifactPresentation` and
/// `resolveVaultArtifactVisualKind` (`VaultArtifactCard.tsx`, `vaultArtifactPresentation.tsx`).
/// Navigation is not ported, so clicks are inert.
pub fn vault_artifact_presentation(artifact: &VaultToolArtifact) -> VaultArtifactPresentation {
    use VaultArtifactVisual as V;
    match artifact {
        VaultToolArtifact::Note {
            title,
            group,
            tool_name,
            ..
        } => vault_presentation(
            title.clone(),
            Some(group.clone().unwrap_or_else(|| "Vault note".into())),
            true,
            match tool_name.as_str() {
                "vault_notes_import" => V::NoteImport,
                "vault_notes_create" => V::NoteCreate,
                "vault_notes_update" => V::NoteUpdate,
                _ => V::NoteRead,
            },
            "artifact-vault-note",
        ),
        VaultToolArtifact::Host {
            label,
            hostname,
            port,
            ..
        } => vault_presentation(
            label.clone(),
            Some(match port {
                Some(port) => format!("{hostname}:{port}"),
                None => hostname.clone(),
            }),
            true,
            V::Host,
            "artifact-vault-host",
        ),
        VaultToolArtifact::HostsBatch {
            added_count,
            dry_run,
            preview,
            tool_name,
        } => {
            let subtitle = preview
                .iter()
                .take(2)
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(", ");
            vault_presentation(
                if *dry_run {
                    format!("Preview {added_count} hosts")
                } else {
                    format!("Added {added_count} hosts")
                },
                Some(if subtitle.is_empty() {
                    "Open Hosts".into()
                } else {
                    subtitle
                }),
                true,
                if tool_name == "vault_hosts_import" {
                    V::HostImport
                } else {
                    V::HostCreate
                },
                "artifact-vault-hosts-batch",
            )
        }
        VaultToolArtifact::Summary {
            section,
            count,
            tool_name,
        } => {
            let (title, subtitle) = match *section {
                "notes" => (format!("{count} notes in Vault"), "Open Notes"),
                "hosts" => (format!("{count} hosts in Vault"), "Open Hosts"),
                "snippets" => (format!("{count} snippets in Vault"), "Open Snippets"),
                _ => (format!("{count} scripts in Vault"), "Open Snippets"),
            };
            let visual = match (tool_name.as_str(), *section) {
                ("vault_notes_import", _) => V::NoteImport,
                (_, "notes") => V::NoteList,
                (_, "hosts") => V::HostList,
                (_, "snippets") => V::SnippetList,
                _ => V::ScriptList,
            };
            vault_presentation(
                title,
                Some(subtitle.into()),
                true,
                visual,
                "artifact-vault-summary",
            )
        }
        VaultToolArtifact::Snippet {
            label,
            package,
            tool_name,
            ..
        } => vault_presentation(
            label.clone(),
            Some(package.clone().unwrap_or_else(|| "Vault snippet".into())),
            true,
            match tool_name.as_str() {
                "snippets_create" => V::SnippetCreate,
                "snippets_update" => V::SnippetUpdate,
                _ => V::Snippet,
            },
            "artifact-vault-snippet",
        ),
        VaultToolArtifact::Script {
            label,
            package,
            language,
            tool_name,
            ..
        } => vault_presentation(
            label.clone(),
            Some(match (language, package) {
                (Some(language), _) => format!("{language} script"),
                (None, Some(package)) => package.clone(),
                (None, None) => "Automation script".into(),
            }),
            true,
            match tool_name.as_str() {
                "scripts_create" => V::ScriptCreate,
                "scripts_update" | "scripts_targets_set" => V::ScriptUpdate,
                _ => V::Script,
            },
            "artifact-vault-script",
        ),
        VaultToolArtifact::Deleted { kind, id } => {
            let (title, visual) = if *kind == "script" {
                ("Script deleted", V::ScriptDeleted)
            } else {
                ("Snippet deleted", V::SnippetDeleted)
            };
            vault_presentation(
                title.into(),
                Some(id.clone()),
                false,
                visual,
                "artifact-vault-deleted",
            )
        }
        VaultToolArtifact::ScriptRun { run_id, status, .. } => vault_presentation(
            match status {
                Some(status) => format!("Script run {status}"),
                None => "Script run started".into(),
            },
            Some(run_id.clone()),
            true,
            V::ScriptRun,
            "artifact-vault-script-run",
        ),
        VaultToolArtifact::ScriptRuns { count } => vault_presentation(
            format!("{count} script runs"),
            Some("Open Snippets".into()),
            true,
            V::ScriptRuns,
            "artifact-vault-script-runs",
        ),
        VaultToolArtifact::ScriptAction { action, run_id } => vault_presentation(
            match *action {
                "stop" => "Script run stopped".into(),
                "pause" => "Script run paused".into(),
                _ => "Script run resumed".into(),
            },
            Some(run_id.clone()),
            false,
            V::ScriptAction,
            "artifact-vault-script-action",
        ),
        VaultToolArtifact::SnippetRun {
            snippet_id,
            command,
        } => vault_presentation(
            "Snippet executed".into(),
            Some(command.clone().unwrap_or_else(|| snippet_id.clone())),
            true,
            V::SnippetRun,
            "artifact-vault-snippet-run",
        ),
        VaultToolArtifact::ScriptReference => vault_presentation(
            "nct API reference".into(),
            Some("Open Snippets".into()),
            true,
            V::ScriptReference,
            "artifact-vault-script-reference",
        ),
        VaultToolArtifact::Error { message } => vault_presentation(
            "Vault operation failed".into(),
            Some(message.clone()),
            false,
            V::Error,
            "artifact-vault-err",
        ),
    }
}

/// Unified routed artifact kind (`ChatMessageList.tsx:625-693`):
/// `Plugin -> RemoteDesktop -> Terminal -> Vault -> ToolCall`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoutedToolArtifact {
    Plugin(PluginToolArtifact),
    RemoteDesktop(RemoteDesktopToolArtifact),
    Terminal(TerminalToolArtifact),
    Vault(VaultToolArtifact),
    ToolCall,
}

/// Resolve and route a tool result item following official `ChatMessageList.tsx:605-693`.
pub fn route_tool_result_artifact(
    paired_tool_name: Option<&str>,
    result_tool_name: Option<&str>,
    args: Option<&Value>,
    content: &str,
    is_error: bool,
) -> RoutedToolArtifact {
    let item_name = paired_tool_name.or(result_tool_name).unwrap_or_default();

    if let Some(plugin) = parse_plugin_tool_artifact(item_name, content, is_error) {
        return RoutedToolArtifact::Plugin(plugin);
    }

    let artifact_tool_name = resolve_artifact_tool_name(args, result_tool_name, paired_tool_name)
        .unwrap_or_else(|| item_name.to_string());

    if let Some(rd) =
        parse_remote_desktop_tool_artifact(&artifact_tool_name, content, args, is_error)
    {
        return RoutedToolArtifact::RemoteDesktop(rd);
    }
    if let Some(term) = parse_terminal_tool_artifact(&artifact_tool_name, content) {
        return RoutedToolArtifact::Terminal(term);
    }
    if let Some(vault) = parse_vault_tool_artifact(&artifact_tool_name, content) {
        return RoutedToolArtifact::Vault(vault);
    }

    RoutedToolArtifact::ToolCall
}

// ---------------------------------------------------------------------------
// 4. Native GPUI Artifact Card Renderers
// ---------------------------------------------------------------------------

pub fn render_plugin_artifact_card(
    id: impl Into<ElementId>,
    artifact: &PluginToolArtifact,
    tokens: &UiTokens,
) -> AnyElement {
    let t = *tokens;
    let base_id: ElementId = id.into();
    let debug = base_id.to_string();
    match artifact {
        PluginToolArtifact::BiChart {
            title,
            subtitle,
            chart_type,
            kpis,
            ..
        } => div()
            .id(base_id)
            .debug_selector(move || format!("{debug}-plugin-bi-chart"))
            .w_full()
            .min_w_0()
            .rounded(px(12.0))
            .bg(t.muted.alpha(0.30))
            .px(px(12.0))
            .py(px(10.0))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        Icon::new(IconName::Activity)
                            .size(px(13.0))
                            .text_color(t.primary),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.foreground)
                            .child(title.clone()),
                    )
                    .child(
                        div()
                            .ml_auto()
                            .text_size(px(10.0))
                            .font_family(MONO_FONT_FAMILY)
                            .text_color(t.muted_foreground.alpha(0.70))
                            .child(chart_type.clone()),
                    ),
            )
            .when_some(subtitle.clone(), |el, sub| {
                el.child(
                    div()
                        .truncate()
                        .text_size(px(11.0))
                        .text_color(t.muted_foreground.alpha(0.75))
                        .child(sub),
                )
            })
            .when(!kpis.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.0))
                        .children(kpis.iter().map(|kpi| {
                            div()
                                .rounded(px(6.0))
                                .bg(t.background.alpha(0.60))
                                .px(px(8.0))
                                .py(px(4.0))
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_size(px(10.0))
                                        .text_color(t.muted_foreground.alpha(0.75))
                                        .child(kpi.label.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.foreground)
                                        .child(kpi.value.clone()),
                                )
                        })),
                )
            })
            .into_any_element(),
        PluginToolArtifact::SqlResult {
            title,
            columns,
            row_count,
            total_rows,
            duration_ms,
            ..
        } => {
            let meta = match (total_rows, duration_ms) {
                (Some(tot), Some(ms)) => format!("{row_count}/{tot} rows · {ms}ms"),
                (Some(tot), None) => format!("{row_count}/{tot} rows"),
                (None, Some(ms)) => format!("{row_count} rows · {ms}ms"),
                (None, None) => format!("{row_count} rows"),
            };
            div()
                .id(base_id)
                .debug_selector(move || format!("{debug}-plugin-sql-result"))
                .w_full()
                .min_w_0()
                .rounded(px(12.0))
                .bg(t.muted.alpha(0.30))
                .px(px(12.0))
                .py(px(10.0))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            Icon::new(IconName::FileCode)
                                .size(px(13.0))
                                .text_color(t.primary),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.foreground)
                                .child(title.clone().unwrap_or_else(|| "SQL Result".into())),
                        )
                        .child(
                            div()
                                .ml_auto()
                                .text_size(px(10.0))
                                .text_color(t.muted_foreground.alpha(0.75))
                                .child(meta),
                        ),
                )
                .when(!columns.is_empty(), |el| {
                    el.child(
                        div()
                            .truncate()
                            .font_family(MONO_FONT_FAMILY)
                            .text_size(px(10.0))
                            .text_color(t.muted_foreground.alpha(0.70))
                            .child(columns.join(" · ")),
                    )
                })
                .into_any_element()
        }
    }
}

pub fn render_routed_artifact_card(
    id: impl Into<ElementId>,
    artifact: &RoutedToolArtifact,
    tokens: &UiTokens,
    navigate_snippets: Option<&VaultArtifactNavigate>,
) -> Option<AnyElement> {
    let t = *tokens;
    let base_id: ElementId = id.into();
    let debug = base_id.to_string();

    let compact_card = |icon: IconName,
                        icon_color: Hsla,
                        title: String,
                        subtitle: Option<String>,
                        is_error: bool,
                        selector_suffix: &'static str| {
        let (border, bg) = if is_error {
            (t.red().alpha(0.25), t.red().alpha(0.05))
        } else {
            (t.border.alpha(0.25), t.muted.alpha(0.12))
        };
        div()
            .id(base_id.clone())
            .debug_selector(move || format!("{debug}-{selector_suffix}"))
            .w_full()
            .min_w_0()
            .rounded(px(6.0))
            .border_1()
            .border_color(border)
            .bg(bg)
            .px(px(10.0))
            .py(px(8.0))
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(
                div()
                    .flex_shrink_0()
                    .size(px(32.0))
                    .rounded(px(6.0))
                    .bg(icon_color.alpha(0.12))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(icon).size(px(18.0)).text_color(icon_color)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if is_error {
                                icon_color.alpha(0.90)
                            } else {
                                t.foreground.alpha(0.85)
                            })
                            .child(title),
                    )
                    .when_some(subtitle, |el, sub| {
                        el.child(
                            div()
                                .truncate()
                                .text_size(px(11.0))
                                .text_color(t.muted_foreground.alpha(0.60))
                                .child(sub),
                        )
                    }),
            )
            .into_any_element()
    };

    match artifact {
        RoutedToolArtifact::Plugin(plugin) => {
            Some(render_plugin_artifact_card(base_id, plugin, tokens))
        }
        RoutedToolArtifact::RemoteDesktop(rd) => Some(match rd {
            RemoteDesktopToolArtifact::Screen {
                host_label,
                session_id,
                width,
                height,
                protocol,
            } => compact_card(
                IconName::Monitor,
                t.sky(),
                host_label.clone().unwrap_or_else(|| session_id.clone()),
                Some(format!(
                    "{}{width}×{height}",
                    protocol
                        .as_deref()
                        .map(|p| format!("{} · ", p.to_uppercase()))
                        .unwrap_or_default()
                )),
                false,
                "artifact-rd-screen",
            ),
            RemoteDesktopToolArtifact::Act {
                summary,
                completed_actions,
                total_actions,
                ..
            } => compact_card(
                IconName::Monitor,
                t.primary,
                summary.clone(),
                Some(format!("{completed_actions}/{total_actions}")),
                false,
                "artifact-rd-act",
            ),
            RemoteDesktopToolArtifact::Error { message } => {
                let preempted = message.to_ascii_lowercase().contains("preempt");
                if preempted {
                    compact_card(
                        IconName::Hand,
                        t.amber(),
                        message.clone(),
                        Some("Interrupted by user input".into()),
                        true,
                        "artifact-rd-preempted",
                    )
                } else {
                    compact_card(
                        IconName::CircleX,
                        t.red(),
                        message.clone(),
                        None,
                        true,
                        "artifact-rd-err",
                    )
                }
            }
        }),
        RoutedToolArtifact::Terminal(term) => Some(match term {
            TerminalToolArtifact::Context {
                label,
                session_id,
                range,
                returned_lines,
                total_lines,
                ..
            } => compact_card(
                IconName::Terminal,
                t.muted_foreground,
                format!(
                    "{} · {range}",
                    label.as_deref().unwrap_or(session_id.as_str())
                ),
                Some(format!("{returned_lines}/{total_lines} lines")),
                false,
                "artifact-terminal",
            ),
            TerminalToolArtifact::Error { message } => compact_card(
                IconName::CircleX,
                t.red(),
                message.clone(),
                None,
                true,
                "artifact-terminal-err",
            ),
        }),
        RoutedToolArtifact::Vault(vault) => {
            let mut presentation = vault_artifact_presentation(vault);
            presentation.navigation = vault_artifact_navigation(vault);
            Some(render_vault_artifact_card(
                base_id.clone(),
                &presentation,
                tokens,
                navigate_snippets,
            ))
        }
        RoutedToolArtifact::ToolCall => None,
    }
}

fn vault_visual_style(
    visual: VaultArtifactVisual,
    t: UiTokens,
) -> (IconName, Hsla, f32, Hsla, f32) {
    use VaultArtifactVisual as V;
    let violet_500: Hsla = rgb(VIOLET_500).into();
    let violet_400: Hsla = rgb(VIOLET_400).into();
    let violet_300: Hsla = rgb(VIOLET_300).into();
    let sky_500: Hsla = rgb(SKY_500).into();
    let sky_400: Hsla = rgb(SKY_400).into();
    let sky_300: Hsla = rgb(SKY_300).into();
    let emerald_500: Hsla = rgb(EMERALD_500).into();
    let emerald_400: Hsla = rgb(EMERALD_400).into();
    let amber_500: Hsla = rgb(AMBER_500).into();
    let amber_400: Hsla = rgb(AMBER_400).into();
    match visual {
        V::NoteCreate => (IconName::NotebookPen, violet_500, 0.12, violet_400, 1.0),
        V::NoteUpdate => (IconName::FilePenLine, violet_500, 0.10, violet_300, 0.90),
        V::NoteRead => (IconName::FileText, violet_500, 0.10, violet_300, 0.80),
        V::NoteList => (IconName::Library, t.muted, 0.30, t.muted_foreground, 0.70),
        V::NoteImport => (IconName::FolderInput, violet_500, 0.12, violet_400, 1.0),
        V::Host => (IconName::Server, emerald_500, 0.12, emerald_400, 1.0),
        V::HostCreate => (IconName::ServerCog, sky_500, 0.12, sky_400, 1.0),
        V::HostImport => (IconName::FolderInput, amber_500, 0.12, amber_400, 1.0),
        V::HostList => (
            IconName::LayoutGrid,
            t.muted,
            0.30,
            t.muted_foreground,
            0.70,
        ),
        V::Snippet | V::SnippetCreate => (IconName::Zap, sky_500, 0.12, sky_400, 1.0),
        V::SnippetUpdate => (IconName::Zap, sky_500, 0.10, sky_300, 0.90),
        V::SnippetList => (
            IconName::SquareTerminal,
            t.muted,
            0.30,
            t.muted_foreground,
            0.70,
        ),
        V::SnippetDeleted | V::ScriptDeleted => {
            (IconName::Trash, t.muted, 0.25, t.muted_foreground, 0.60)
        }
        V::Script | V::ScriptCreate => (IconName::FileCode, violet_500, 0.12, violet_400, 1.0),
        V::ScriptUpdate => (IconName::FileCode, violet_500, 0.10, violet_300, 0.90),
        V::ScriptList | V::ScriptRuns => (
            IconName::ListChecks,
            t.muted,
            0.30,
            t.muted_foreground,
            0.70,
        ),
        V::ScriptRun => (IconName::Play, violet_500, 0.10, violet_300, 0.90),
        V::ScriptAction => (IconName::Pause, violet_500, 0.10, violet_300, 0.90),
        V::SnippetRun => (IconName::Zap, sky_500, 0.10, sky_300, 0.90),
        V::ScriptReference => (IconName::FileCode, violet_500, 0.10, violet_300, 0.90),
        V::Error => (IconName::CircleAlert, t.red(), 0.10, t.red(), 0.80),
    }
}

fn render_vault_artifact_card(
    base_id: ElementId,
    presentation: &VaultArtifactPresentation,
    tokens: &UiTokens,
    navigate: Option<&VaultArtifactNavigate>,
) -> AnyElement {
    let t = *tokens;
    let (icon, wrapper, wrapper_alpha, icon_color, icon_alpha) =
        vault_visual_style(presentation.visual, t);
    let clickable = presentation.clickable;
    let selector = presentation.selector;
    let debug = base_id.to_string();
    let navigate = match (presentation.navigation.clone(), navigate) {
        (Some(target), Some(navigate)) => Some((target, navigate.clone())),
        _ => None,
    };
    let navigable = navigate.is_some();
    let card = div()
        .id(base_id)
        .debug_selector(move || format!("{debug}-{selector}"))
        .w_full()
        .min_w_0()
        .flex()
        .items_center()
        .when(navigable, |el| {
            el.cursor_pointer()
                .hover(move |style| style.bg(t.muted.alpha(0.20)))
        })
        .when(!navigable, |el| el.cursor_default());
    let card = if clickable {
        card.gap(px(10.0))
            .rounded(px(6.0))
            .border_1()
            .border_color(t.border.alpha(0.25))
            .bg(t.muted.alpha(0.10))
            .px(px(10.0))
            .py(px(8.0))
    } else {
        card.gap(px(8.0)).px(px(4.0)).py(px(2.0))
    };
    let card = card.when_some(navigate, |el, (target, navigate)| {
        el.on_click(move |_, window, cx| navigate(target.clone(), window, cx))
    });
    let row = card
        .child(
            div()
                .flex_shrink_0()
                .w(px(32.0))
                .h(px(32.0))
                .rounded(px(6.0))
                .flex()
                .items_center()
                .justify_center()
                .bg(wrapper.alpha(wrapper_alpha))
                .child(
                    Icon::new(icon)
                        .size(px(18.0))
                        .text_color(icon_color.alpha(icon_alpha)),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_left()
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.foreground.alpha(0.85))
                        .child(presentation.title.clone()),
                )
                .when_some(presentation.subtitle.clone(), |el, sub| {
                    el.child(
                        div()
                            .truncate()
                            .text_size(px(11.0))
                            .text_color(t.muted_foreground.alpha(0.6))
                            .child(sub),
                    )
                }),
        );
    if navigable {
        row.child(
            div().flex_shrink_0().child(
                Icon::new(IconName::ChevronRight)
                    .size(px(12.0))
                    .text_color(t.muted_foreground.alpha(0.4)),
            ),
        )
        .into_any_element()
    } else {
        row.into_any_element()
    }
}

/// Navigation target of a vault artifact card, mirroring `navigateVaultArtifact` in
/// `VaultArtifactNavigationContext.tsx`: summaries, script run lists and API references
/// open the Snippets section; snippet, script and run cards open their snippet.
pub fn vault_artifact_navigation(artifact: &VaultToolArtifact) -> Option<VaultArtifactNavigation> {
    match artifact {
        VaultToolArtifact::ScriptRuns { .. } | VaultToolArtifact::ScriptReference => {
            Some(VaultArtifactNavigation::Snippets)
        }
        VaultToolArtifact::Summary { section, .. } => match *section {
            "notes" => Some(VaultArtifactNavigation::Notes),
            "hosts" => Some(VaultArtifactNavigation::Hosts),
            "snippets" | "scripts" => Some(VaultArtifactNavigation::Snippets),
            _ => None,
        },
        VaultToolArtifact::HostsBatch { .. } => Some(VaultArtifactNavigation::Hosts),
        VaultToolArtifact::Note { note_id, .. } => {
            Some(VaultArtifactNavigation::Note(note_id.clone()))
        }
        VaultToolArtifact::Host { host_id, .. } => {
            Some(VaultArtifactNavigation::Host(host_id.clone()))
        }
        VaultToolArtifact::Snippet { snippet_id, .. }
        | VaultToolArtifact::SnippetRun { snippet_id, .. } => {
            Some(VaultArtifactNavigation::Snippet(snippet_id.clone()))
        }
        VaultToolArtifact::Script { script_id, .. }
        | VaultToolArtifact::ScriptRun { script_id, .. } => {
            Some(VaultArtifactNavigation::Snippet(script_id.clone()))
        }
        _ => None,
    }
}

/// Partition consecutive tool results into non-plugin items (which stay inside
/// `ToolCallGroup` when `total > 1`) and hoisted plugin artifacts (`ChatMessageList.tsx:703-726`).
pub fn partition_hoisted_plugin_artifacts<T>(
    items: Vec<(T, RoutedToolArtifact)>,
) -> (Vec<(T, RoutedToolArtifact)>, Vec<(T, PluginToolArtifact)>) {
    let mut non_plugin = Vec::new();
    let mut hoisted = Vec::new();
    for (item, routed) in items {
        match routed {
            RoutedToolArtifact::Plugin(plugin) => hoisted.push((item, plugin)),
            other => non_plugin.push((item, other)),
        }
    }
    (non_plugin, hoisted)
}

#[allow(dead_code)]
pub(super) fn _touch_shared_string(_: SharedString) {}

