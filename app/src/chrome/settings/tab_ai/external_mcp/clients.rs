//! Client-specific stdio setup. Configuration carries an opaque profile ID.
//! Only a copy or install action activates discovery for this profile.
use super::*;
use crate::chrome::side_panel::ai_chat::agent_discovery::SearchPaths;
use crate::runtime::{
    mcp_clients::{Client, Setup, Status},
    mcp_skill,
};
use std::path::PathBuf;
use uuid::Uuid;

const TABS: [(Client, &str); 5] = [
    (Client::Codex, "codex"),
    (Client::Claude, "claude"),
    (Client::Grok, "grok"),
    (Client::Cursor, "cursor"),
    (Client::Other, "other"),
];

#[derive(Clone, Copy, PartialEq)]
enum Format {
    Command,
    Snippet,
    Prompt,
}

pub(crate) struct Controls {
    pub(crate) tabs: [FocusHandle; TABS.len()],
    pub(crate) panel: FocusHandle,
    pub(crate) install: FocusHandle,
    pub(crate) manual: FocusHandle,
    pub(crate) details: FocusHandle,
    pub(crate) refresh: FocusHandle,
    pub(crate) copy: HashMap<&'static str, FocusHandle>,
    pub(crate) dismiss: FocusHandle,
    pub(super) scroll: ScrollHandle,
    selection: Option<(Client, Format)>,
}

impl Controls {
    pub(super) fn new(cx: &App) -> Self {
        Self {
            tabs: TABS.map(|_| cx.focus_handle()),
            panel: cx.focus_handle(),
            install: cx.focus_handle(),
            manual: cx.focus_handle(),
            details: cx.focus_handle(),
            refresh: cx.focus_handle(),
            copy: ["mcp-client-code", "mcp-launcher", "mcp-discovery"]
                .map(|id| (id, cx.focus_handle()))
                .into(),
            dismiss: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            selection: None,
        }
    }

    pub(super) fn remember(&mut self, state: &State) {
        self.selection = Some((state.client, state.format));
    }

    pub(in crate::chrome::settings) fn reset_selection(&mut self) {
        self.selection = None;
    }
}

pub(in crate::chrome::settings) struct State {
    setup: Setup,
    client: Client,
    status: Option<Status>,
    request: Uuid,
    refreshing: bool,
    // Explicit refresh checks all installable clients, even on the manual tabs.
    refreshed: Vec<(Client, Status, bool)>,
    manual: bool,
    details: bool,
    format: Format,
    installing: bool,
    installed: bool,
    skill_conflict: bool,
}

fn current(view: &mut SettingsWindowView) -> Option<&mut State> {
    match view.state.mcp_dialog.as_mut()? {
        Dialog::Clients(state) => Some(state),
        _ => None,
    }
}

fn active_profile(view: &SettingsWindowView) -> Option<Uuid> {
    let runtime = view.settings_runtime.as_ref()?;
    crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(runtime.root_dir().into())
        .ok()?.client_profile()
}

pub(super) fn setup(view: &SettingsWindowView) -> Setup {
    let profile = active_profile(view).unwrap_or_else(Uuid::new_v4);
    let executable = std::env::current_exe().ok();
    #[cfg(target_os = "linux")]
    let executable = executable.map(|exe| match (std::env::var_os("APPDIR"), std::env::var_os("APPIMAGE")) {
        (Some(dir), Some(image)) => {
            crate::runtime::mcp_clients::client_executable(&exe, dir.as_ref(), image.as_ref())
        }
        _ => exe,
    });
    let executable = executable
        .and_then(|p| p.into_os_string().into_string().ok())
        .unwrap_or_default();
    Setup {
        executable,
        profile: profile.to_string(),
    }
}

pub(super) fn open(
    view: &mut SettingsWindowView,
    w: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    let f = &mut view.mcp_focus.client_controls;
    let (client, format) = f.selection.unwrap_or((Client::Codex, Format::Command));
    let selected = TABS.iter().position(|t| t.0 == client).unwrap();
    w.focus(&f.tabs[selected], cx);
    f.scroll = ScrollHandle::new();
    view.state.mcp_dialog = Some(Dialog::Clients(State {
        setup: setup(view),
        client,
        status: None,
        request: Uuid::new_v4(),
        refreshing: false,
        refreshed: Vec::new(),
        manual: false,
        details: false,
        format,
        installing: false,
        installed: false,
        skill_conflict: false,
    }));
    probe(view, Action::Inspect, cx);
}

fn prepare(view: &mut SettingsWindowView, cx: &mut Context<SettingsWindowView>) -> bool {
    let Some(state) = current(view) else {
        return false;
    };
    let Ok(id) = state.setup.profile.parse() else {
        return false;
    };
    let ok = !state.setup.executable.is_empty()
        && view.settings_runtime.as_mut().is_some_and(|r| {
            r.enable_client_profile(id, &TokioRuntime::handle(cx))
                .is_ok()
        });
    if !ok {
        current(view).unwrap().status = Some(Status::Error);
        cx.notify();
    }
    ok
}

fn binary(client: Client) -> Option<&'static str> {
    match client {
        Client::Codex => Some("codex"),
        Client::Claude => Some("claude"),
        Client::Grok => Some("grok"),
        _ => None,
    }
}

async fn inspect(
    paths: SearchPaths,
    setup: Setup,
    client: Client,
    home: PathBuf,
    install: bool,
) -> (Status, bool) {
    let Some(command) = binary(client) else {
        return (Status::Missing, false);
    };
    #[cfg(unix)]
    let Some((path, _)) = paths.resolve(command, "").await else {
        return (Status::Missing, false);
    };
    #[cfg(unix)]
    let cli = PathBuf::from(path);
    #[cfg(windows)]
    let Some(cli) = paths.mcp_executable(command, &home).await else {
        return (Status::Missing, false);
    };
    #[cfg(windows)]
    let status = setup.windows_status(client, &home).await;
    #[cfg(unix)]
    let status = setup.check(client, &cli).await;
    if !matches!(status, Status::Ready | Status::Configured) {
        return (status, false);
    }
    let root = home.clone();
    let skill = tokio::task::spawn_blocking(move || mcp_skill::check(client, &root))
        .await
        .unwrap_or(Status::Error);
    if !matches!(skill, Status::Configured | Status::Ready) {
        return (skill, skill == Status::Conflict);
    }
    if !install {
        return (
            if status == Status::Configured && skill == Status::Configured {
                Status::Configured
            } else {
                Status::Ready
            },
            false,
        );
    }
    if status == Status::Ready {
        let added = setup.add(client, &cli).await;
        if added != Status::Configured {
            return (added, false);
        }
    }
    let result = tokio::task::spawn_blocking(move || mcp_skill::install(client, &home))
        .await
        .unwrap_or(Status::Error);
    (result, result == Status::Conflict)
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Inspect,
    Refresh,
    Install,
}

fn probe(view: &mut SettingsWindowView, action: Action, cx: &mut Context<SettingsWindowView>) {
    let install = action == Action::Install;
    let refresh = action == Action::Refresh;
    let Some(state) = current(view) else { return };
    if state.installing || state.refreshing || (!refresh && binary(state.client).is_none()) {
        return;
    }
    if install
        && (state.status != Some(Status::Ready) || !shared().is_running() || !prepare(view, cx))
    {
        return;
    }
    let clients = if refresh {
        vec![Client::Codex, Client::Claude, Client::Grok]
    } else {
        vec![current(view).unwrap().client]
    };
    let jobs: Vec<_> = clients
        .into_iter()
        .map(|client| (client, SearchPaths::current(cx)))
        .collect();
    #[cfg(any(test, feature = "ui-tests"))]
    let home = view
        .settings_runtime
        .as_ref()
        .map(|r| r.root_dir().to_owned());
    #[cfg(not(any(test, feature = "ui-tests")))]
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    // Another settings window may have activated a profile since opening.
    // Use the settings directory (not the CLI's home) and never create an ID.
    let active_profile = if refresh { active_profile(view) } else { None };
    let state = current(view).unwrap();
    if let Some(profile) = active_profile {
        state.setup.profile = profile.to_string();
    }
    let Some(home) = home.filter(|p| p.is_absolute()) else {
        state.status = Some(Status::Error);
        return;
    };
    let request = Uuid::new_v4();
    state.request = request;
    state.status = None;
    state.installed = false;
    state.installing = install;
    state.skill_conflict = false;
    state.refreshing = refresh;
    state.refreshed.clear();
    let setup = state.setup.clone();
    let job = TokioRuntime::spawn(cx, async move {
        let mut pending = tokio::task::JoinSet::new();
        for (client, paths) in jobs {
            let lookup = inspect(paths, setup.clone(), client, home.clone(), install);
            pending.spawn(async move {
                let (status, conflict) = lookup.await;
                (client, status, conflict)
            });
        }
        let mut results = Vec::new();
        while let Some(result) = pending.join_next().await {
            if let Ok(row) = result {
                results.push(row);
            }
        }
        results
    });
    cx.spawn(async move |weak, cx| {
        let results = job.await.unwrap_or_default();
        let _ = weak.update(cx, |view, cx| {
            let Some(state) = current(view).filter(|s| s.request == request) else {
                return;
            };
            let (_, status, conflict) = results
                .iter()
                .find(|r| r.0 == state.client)
                .copied()
                .unwrap_or((state.client, Status::Error, false));
            if refresh {
                state.refreshed = results;
            }
            state.refreshing = false;
            state.status = binary(state.client).map(|_| status);
            state.installing = false;
            state.installed = install && status == Status::Configured;
            state.skill_conflict = conflict;
            cx.notify();
        });
    })
    .detach();
    cx.notify();
}

fn snippet(setup: &Setup, client: Client) -> String {
    let args = ["--mcp-stdio", "--client-profile", &setup.profile];
    if matches!(client, Client::Codex | Client::Grok) {
        format!(
            "[mcp_servers.netcatty-external]\ncommand = {}\nargs = {}",
            json!(setup.executable),
            json!(args)
        )
    } else {
        serde_json::to_string_pretty(
            &json!({"mcpServers":{"netcatty-external":{"command":setup.executable,"args":args}}}),
        )
        .unwrap()
    }
}

fn manual(state: &State) -> String {
    match state.format {
        Format::Command => state.setup.command(state.client),
        Format::Snippet => snippet(&state.setup, state.client),
        Format::Prompt => format!(
            "Configure the user-level stdio MCP server netcatty-external in this client. Merge the configuration below without removing other servers. Stop if a different server already has that name. Install the supplied Netcatty skill only if supported and no unrelated skill would be replaced. Do not install dependencies, access the network, or change project files. Verify the entry with the client and report the files changed and restart steps.\n\n{}\n\n{}",
            snippet(&state.setup, state.client),
            mcp_skill::CONTENT
        ),
    }
}

fn status_key(state: &State) -> &'static str {
    match state.status {
        None => "ai.externalMcp.status.checking",
        Some(Status::Ready) => "ai.externalMcp.status.notConfigured",
        Some(Status::Conflict) => "ai.externalMcp.status.conflict",
        Some(Status::Error) => "ai.externalMcp.status.error",
        Some(Status::Configured) => "ai.externalMcp.status.configured",
        Some(Status::Missing) => match state.client {
            Client::Codex => "ai.externalMcp.status.codexNotFound",
            Client::Claude => "ai.externalMcp.status.claudeNotFound",
            _ => "ai.externalMcp.status.grokNotFound",
        },
    }
}

fn select_tab(
    view: &mut SettingsWindowView,
    idx: usize,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    let focus = view.mcp_focus.client_controls.tabs[idx].clone();
    let Some(state) = current(view) else { return };
    if state.installing {
        return;
    }
    window.focus(&focus, cx);
    let client = TABS[idx].0;
    if state.client == client {
        return;
    }
    state.client = client;
    state.status = None;
    if !state.refreshing {
        state.request = Uuid::new_v4();
    }
    state.installed = false;
    state.skill_conflict = false;
    state.format = if binary(client).is_some() {
        Format::Command
    } else {
        Format::Snippet
    };
    if let Some((_, status, conflict)) = state.refreshed.iter().find(|r| r.0 == client) {
        state.status = Some(*status);
        state.skill_conflict = *conflict;
    } else if !state.refreshing {
        probe(view, Action::Inspect, cx);
    }
    view.open_select_id = None;
    view.mcp_copy_feedback = None;
    view.mcp_block_copy_failed = None;
    cx.notify();
}

fn disclosure(
    id: &'static str,
    label: &'static str,
    expanded: bool,
    focus: &FocusHandle,
    ui: &netcatty_ui::tokens::UiTokens,
    cx: &mut Context<SettingsWindowView>,
) -> Div {
    // Tailwind space-y-3 leaves a 12px margin beneath a closed summary.
    div().mt(px(4.)).when(!expanded, |d| d.pb(px(12.))).w_full().child(
        div()
            .id(id)
            .debug_selector(move || format!("{id}-toggle"))
            .track_focus(focus)
            .role(gpui_kit::Role::Button)
            .aria_label(label)
            .aria_expanded(expanded)
            .w_full()
            .cursor_pointer()
            .text_color(ui.foreground)
            .text_size(px(14.))
            .line_height(px(20.))
            .font_weight(FontWeight::MEDIUM)
            .flex().items_center().gap(px(5.))
            .child(div().w(px(10.)).text_size(px(10.)).child(if expanded { "▼" } else { "▶" }))
            .child(label)
            .on_click(cx.listener(move |view, _, w, cx| {
                if let Some(state) = current(view) {
                    if id == "mcp-manual" {
                        state.manual = !state.manual;
                        w.focus(&view.mcp_focus.client_controls.manual, cx);
                    } else {
                        state.details = !state.details;
                        w.focus(&view.mcp_focus.client_controls.details, cx);
                    }
                    cx.notify();
                }
            })),
    )
}

pub(super) fn render(
    state: &State,
    view: &SettingsWindowView,
    tab: &mut dialog_order::TabOrder,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let f = &view.mcp_focus.client_controls;
    let active_tab = TABS.iter().position(|t| t.0 == state.client).unwrap();
    let labels = netcatty_ui::i18n::Messages::current(cx);
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let mut tabs = div()
        .id("mcp-client-tabs")
        .role(gpui_kit::Role::TabList)
        .aria_label(labels.text("ai.externalMcp.clientConfiguration"))
        .flex()
        .flex_wrap()
        .gap(px(0.))
        .p(px(4.))
        .rounded(px(9.))
        .bg(ui.muted);
    for (idx, (client, name)) in TABS.into_iter().enumerate() {
        let active = state.client == client;
        let key = match client {
            Client::Codex => "ai.externalMcp.client.codex",
            Client::Claude => "ai.externalMcp.client.claude",
            Client::Grok => "ai.externalMcp.client.grok",
            Client::Cursor => "ai.externalMcp.client.cursor",
            Client::Other => "ai.externalMcp.client.other",
        };
        tabs = tabs.child(
            div()
                .id(SharedString::from(format!("mcp-tab-{name}")))
                .role(gpui_kit::Role::Tab)
                .aria_selected(active)
                .aria_label(labels.text(key))
                .debug_selector(move || format!("mcp-tab-{name}"))
                .capture_key_down(cx.listener(
                    move |view, event: &gpui_kit::KeyDownEvent, w, cx| {
                        let Some(next) = netcatty_ui::controls::TabAxis::Horizontal
                            .target(event, idx, TABS.len()) else { return };
                        select_tab(view, next, w, cx);
                        w.prevent_default();
                        cx.stop_propagation();
                    },
                ))
                .child(
                    NcButton::new(SharedString::from(format!("mcp-select-{name}")), &ui)
                        .variant(if active {
                            NcButtonVariant::Outline
                        } else {
                            NcButtonVariant::Ghost
                        })
                        .size(NcButtonSize::Sm)
                        .text_colors(
                            if active {
                                ui.foreground
                            } else {
                                ui.muted_foreground
                            },
                            ui.foreground,
                        )
                        .height(px(32.))
                        .font_size(px(14.))
                        .disabled(state.installing)
                        .label(labels.text(key))
                        .track_focus(&f.tabs[idx])
                        .on_click(cx.listener(move |view, _, w, cx| select_tab(view, idx, w, cx))),
                ),
        );
    }
    let mut body = div()
        .debug_selector(|| "mcp-connection-details".into())
        .w_full()
        .flex()
        .flex_col()
        .gap(px(12.))
        .text_size(px(12.))
        .line_height(px(20.))
        .text_color(ui.muted_foreground)
        .child(labels.text("ai.externalMcp.clientConfiguration.description"))
        .child(tab.row(
            div().mt(px(-4.)).mb(px(-4.)).child(tabs),
            std::slice::from_ref(&f.tabs[active_tab]),
        ))
        .pb(px(if state.details { 6. } else { 0. }));
    let panel = div()
        .id("mcp-client-panel")
        .role(gpui_kit::Role::TabPanel)
        .track_focus(&f.panel);
    let mut panel_actions = vec![f.panel.clone()];
    if binary(state.client).is_some() {
        let (add, added) = match state.client {
            Client::Codex => ("ai.externalMcp.addToCodex", "ai.externalMcp.codexAdded"),
            Client::Claude => ("ai.externalMcp.addToClaude", "ai.externalMcp.claudeAdded"),
            _ => ("ai.externalMcp.addToGrok", "ai.externalMcp.grokAdded"),
        };
        let enabled = state.status == Some(Status::Ready)
            && shared().is_running()
            && !state.setup.executable.is_empty();
        let label = status_key(state);
        if enabled {
            panel_actions.push(f.install.clone());
        }
        body = body.child(
            tab.row(
                div().child(
                    panel
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .debug_selector(move || format!("mcp-state-{label}"))
                                .when(
                                    matches!(state.status, Some(Status::Conflict | Status::Error)),
                                    |el| el.text_color(ui.destructive),
                                )
                                .when(matches!(state.status, Some(Status::Missing)), |el| {
                                    el.text_color(rgb(0xf59e0b))
                                })
                                .when(matches!(state.status, Some(Status::Configured)), |el| {
                                    el.text_color(rgb(0x10b981))
                                })
                                .child(labels.text(label)),
                        )
                        .child(
                            div().debug_selector(|| "mcp-install-client".into()).child(
                                NcButton::new("mcp-add", &ui)
                                    .track_focus(&f.install)
                                    .accessibility_label(labels.text(add))
                                    .size(NcButtonSize::Sm)
                                    .font_size(px(14.))
                                    .disabled(!enabled)
                                    .label(labels.text(add))
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        probe(view, Action::Install, cx)
                                    })),
                            ),
                        ),
                ),
                &panel_actions,
            ),
        );
        if state.installed {
            body = body.child(labels.text(added))
        }
        if state.status == Some(Status::Conflict) {
            body = body.child(if state.skill_conflict {
                "netcatty-mcp/SKILL.md"
            } else {
                labels.text("ai.externalMcp.conflict.description")
            });
        }
    } else {
        body = body.child(tab.row(
            div().child(panel.child(labels.text(if state.client == Client::Cursor {
                "ai.externalMcp.cursor.description"
            } else {
                "ai.externalMcp.other.description"
            }))),
            &panel_actions,
        ));
    }
    body = body.child(tab.row(
        disclosure(
            "mcp-manual",
            labels.text("ai.toolSettings.manualSetup"),
            state.manual,
            &f.manual,
            &ui,
            cx,
        ),
        std::slice::from_ref(&f.manual),
    ));
    if state.manual {
        let mut options = Vec::new();
        if binary(state.client).is_some() {
            options.push(("command", labels.text("ai.externalMcp.cliCommand")));
        }
        options.push(("snippet", labels.text("ai.externalMcp.configSnippet")));
        if state.client == Client::Other {
            options.push(("prompt", labels.text("ai.externalMcp.universalSetupPrompt")));
        }
        let (id, label) = match state.format {
            Format::Command => ("command", "ai.externalMcp.cliCommand"),
            Format::Snippet => ("snippet", "ai.externalMcp.configSnippet"),
            Format::Prompt => ("prompt", "ai.externalMcp.universalSetupPrompt"),
        };
        let formats = div()
            .debug_selector(move || format!("mcp-format-{id}"))
            .flex()
            .items_center()
            .justify_between()
            .flex_wrap()
            .text_color(ui.foreground)
            .text_size(px(14.))
            .child(labels.text("ai.toolSettings.format"))
            .child(render_select_dropdown(
                "mcp-format",
                view,
                &tokens,
                id,
                &options,
                98.,
                |view, value, _, cx| {
                    if let Some(state) = current(view) {
                        state.format = match value.as_ref() {
                            "command" => Format::Command,
                            "prompt" => Format::Prompt,
                            _ => Format::Snippet,
                        };
                        view.mcp_copy_feedback = None;
                    }
                    cx.notify();
                },
                cx,
            ));
        let code = manual(state);
        let copy = std::slice::from_ref(&f.copy["mcp-client-code"]);
        let copy = if code.is_empty() { &[] } else { copy };
        body = body
            .child(tab.row(
                div().child(formats),
                &[view.select_trigger("mcp-format", cx)],
            ))
            .child(
                tab.row(
                    div().line_height(px(16.)).child(
                        super::super::tools_section::copyable_code_block(
                            "mcp-client-code",
                            Some(labels.text(label)),
                            code.clone(),
                            view,
                            cx,
                            move |view, cx| {
                                (current(view).is_some_and(|state| manual(state) == code)
                                    && prepare(view, cx))
                                .then(|| code.clone())
                            },
                        ),
                    ),
                    copy,
                ),
            );
    }
    body = body.child(tab.row(
        disclosure(
            "mcp-details",
            labels.text("ai.toolSettings.connectionDetails"),
            state.details,
            &f.details,
            &ui,
            cx,
        ),
        std::slice::from_ref(&f.details),
    ));
    if state.details {
        let refreshing = state.refreshing
            || state.installing
            || (binary(state.client).is_some() && state.status.is_none());
        body = body.child(
            tab.row(
                div().child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(ui.foreground)
                                .child(labels.text("ai.externalMcp.discovery")),
                        )
                        .child(
                            div().debug_selector(|| "mcp-client-refresh".into()).child(
                                NcButton::new("mcp-refresh", &ui)
                                    .track_focus(&f.refresh)
                                    .accessibility_label(labels.text("ai.externalMcp.refresh"))
                                    .size(NcButtonSize::Sm)
                                    .icon(IconName::RefreshCw)
                                    .icon_size(px(14.))
                                    .variant(NcButtonVariant::Outline)
                                    .label(labels.text("ai.externalMcp.refresh"))
                                    .disabled(refreshing)
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        probe(view, Action::Refresh, cx);
                                        cx.notify();
                                    })),
                            ),
                        ),
                ),
                if refreshing {
                    &[]
                } else {
                    std::slice::from_ref(&f.refresh)
                },
            ),
        );
        for (id, key, value) in [
            (
                "mcp-launcher",
                "ai.externalMcp.launcher",
                state.setup.executable.clone(),
            ),
            (
                "mcp-discovery",
                "ai.externalMcp.discovery",
                format!("--mcp-stdio --client-profile {}", state.setup.profile),
            ),
        ] {
            let empty = value.is_empty();
            body =
                body.child(tab.row(
                    div().line_height(px(16.)).child(
                        super::super::tools_section::copyable_code_block(
                            id,
                            Some(labels.text(key)),
                            value.clone(),
                            view,
                            cx,
                            move |view, cx| {
                                (id == "mcp-launcher" || prepare(view, cx)).then(|| value.clone())
                            },
                        ),
                    ),
                    if empty {
                        &[]
                    } else {
                        std::slice::from_ref(&f.copy[id])
                    },
                ));
        }
        if !shared().is_running() {
            body = body.child(
                div()
                    .text_color(rgb(0xf59e0b))
                    .child(labels.text("ai.externalMcp.enableForLauncher")),
            );
        }
    }
    body.into_any_element()
}

#[cfg(test)]
impl SettingsWindowView {
    pub(crate) fn capture_client_example(&mut self) {
        // Fixed, non-user paths in screenshots. The normal CLI arguments,
        // command quoting, wrapping and controls still come from the renderer.
        let state = current(self).unwrap();
        state.setup.executable = "/fixture/app".into();
        state.setup.profile = Uuid::nil().to_string();
    }
}
