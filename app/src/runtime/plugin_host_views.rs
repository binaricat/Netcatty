//! Live plugin pages share immutable frames with their package worker.

use super::sidepanel_runtime::LiveSidePanelController;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{App, Global};
use netcatty_domain::plugin_semantic::SemanticView;
use netcatty_transport::plugin_host::{
    DefaultPluginHostService, HostCommandContribution, HostCommandBinding, HostViewContribution, HostViewSession, HostViewUpdate,
};
use serde_json::json;

use crate::chrome::plugins::remote_surface::HostDrawnPageStatus;
use crate::chrome::vault::sidebar::{
    PluginVaultNavDescriptor, VaultNavSidebarPrefs, PLUGIN_VAULT_NAV_PREFIX,
};

mod activation;
mod menus;
pub(crate) use menus::{has_terminal_menus, menu_icon, menus};
pub(crate) use activation::activate;
pub(crate) mod terminal;
pub(crate) mod overlay;

#[derive(Default)]
pub struct HostViewRegistry {
    terminal: terminal::Catalog,
    overlay: overlay::Catalog,
    commands: Vec<HostCommandContribution>,
    menus: menus::Catalog,
    bindings: Vec<HostCommandBinding>,
    _lifecycle: Option<[gpui_kit::Subscription; 2]>,
    conditions: Option<gpui_kit::Task<()>>,
    service: Option<Arc<DefaultPluginHostService>>,
    controller: Option<Arc<LiveSidePanelController>>,
    profile: Option<std::path::PathBuf>,
    views: HashMap<String, ViewState>,
    versions: HashMap<String, String>,
    locked: bool,
    owner_window: Option<gpui_kit::WindowId>,
    window_hidden: bool,
    environment: Option<environment::Environment>,
}

impl Global for HostViewRegistry {}

pub(crate) fn owns_window(window: gpui_kit::WindowId, cx: &App) -> bool {
    cx.try_global::<HostViewRegistry>()
        .is_some_and(|registry| registry.owner_window == Some(window))
}

#[cfg(all(test, feature = "ui-tests"))]
pub(crate) fn install_offline_owner(window: gpui_kit::WindowId, cx: &mut App) {
    assert!(!cx.has_global::<HostViewRegistry>());
    cx.set_global(HostViewRegistry {
        owner_window: Some(window),
        ..Default::default()
    });
}

type Assistant = gpui_kit::Entity<crate::chrome::plugins::assistant::Assistant>;

// Match Electron PluginViewSessions across all view locations.
const VIEW_CAPACITY: usize = 16;

struct ViewState {
    opened_at: std::time::Instant,
    activation: activation::Pending,
    terminal: Option<terminal::Slot>,
    focus: Option<gpui_kit::WeakFocusHandle>,
    assistant: Option<Assistant>,
    plugin_id: String,
    generation: Rc<()>,
    eviction: Option<gpui_kit::Task<()>>,
    updates_task: Option<gpui_kit::Task<()>>,
    session: Option<HostViewSession>,
    status: HostDrawnPageStatus,
    semantic: Option<Arc<SemanticView>>,
    images: HashMap<String, Option<Arc<gpui_kit::RenderImage>>>,
    image_bytes: usize,
    next_event_id: u64,
}

pub fn controller(
    root: Option<&std::path::Path>,
    cx: &App,
) -> Option<Arc<LiveSidePanelController>> {
    cx.try_global::<HostViewRegistry>()
        .filter(|r| r.profile.as_deref() == root)?
        .controller
        .clone()
}

pub(crate) fn commands(cx: &App) -> &[HostCommandContribution] {
    cx.try_global::<HostViewRegistry>().filter(|r| !r.locked).map_or(&[], |r| &r.commands)
}

pub(crate) fn keybindings(cx: &App) -> &[HostCommandBinding] {
    cx.try_global::<HostViewRegistry>().filter(|r| !r.locked).map_or(&[], |r| &r.bindings)
}

pub(crate) fn command_service(cx: &App) -> Option<Arc<DefaultPluginHostService>> {
    cx.try_global::<HostViewRegistry>().filter(|r| !r.locked)?.service.clone()
}

pub fn invalidate_plugin(id: &str, cx: &mut App) {
    if cx.has_global::<HostViewRegistry>() {
        let registry = cx.global_mut::<HostViewRegistry>();
        registry.menus.remove(id);
        registry.commands.retain(|item| item.plugin_id != id);
        registry.bindings.retain(|item| item.command.plugin_id != id);
        registry.views.retain(|_, view| view.plugin_id != id);
        cx.global_mut::<HostViewRegistry>().overlay.invalidate(Some(id));
        clear_badges(Some(id), cx);
        crate::shell::refresh_plugin_application_menu(cx);
        sync_vault_pages(cx);
        cx.refresh_windows();
    }
}

fn clear_badges(owner: Option<&str>, cx: &mut App) {
    cx.global_mut::<HostViewRegistry>().terminal.badges
        .retain(|_, badge| owner.is_some_and(|id| badge.plugin_id != id));
    if cx.has_global::<VaultNavSidebarPrefs>() {
        for page in &mut cx.global_mut::<VaultNavSidebarPrefs>().plugin_pages {
            if owner.is_none_or(|id| page.plugin_id == id) {
                page.badge = None;
            }
        }
    }
}

fn release_plugin_registry(cx: &mut App) {
    if let Some(service) = command_service(cx) {
        service.set_plugins_locked(true);
    }
    cx.set_global(HostViewRegistry::default());
    crate::shell::refresh_plugin_application_menu(cx);
}

pub fn install(
    owner: gpui_kit::WindowId,
    controller: Arc<LiveSidePanelController>,
    settings: Option<&super::settings_runtime::SettingsRuntime>,
    cx: &mut App,
) {
    let service = controller.plugin_host_service();
    service.set_tokio_handle(crate::tokio_bridge::TokioRuntime::handle(cx));
    if let Some(prefs) = settings.and_then(|rt| rt.settings().extras.get("pluginPrefs")) {
        if let Some(modes) = prefs.get("permissionModes").and_then(|m| m.as_object()) {
            service.restore_permission_modes(
                modes
                    .iter()
                    .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
                    .collect(),
            );
        }
        let debug_logs = prefs
            .get("debugLogs")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let log_level = prefs
            .get("logLevel")
            .and_then(|v| v.as_str())
            .unwrap_or("Info");
        service.configure_logging(debug_logs, log_level);
    }
    // The registry is app-global so settings and other windows can access
    // the primary window's plugin service. Its sessions must not outlive that
    // window. Replacing the registry drops both observers and invalidates
    // pending listings, opens and updates without removing their global.
    let close = cx.on_window_closed(move |cx, id| {
        if id == owner {
            release_plugin_registry(cx);
        }
    });
    let quit = cx.on_app_quit(|cx| {
        release_plugin_registry(cx);
        std::future::ready(())
    });
    cx.set_global(HostViewRegistry {
        owner_window: Some(owner),
        _lifecycle: Some([close, quit]),
        controller: Some(controller),
        profile: settings.map(|s| s.root_dir().to_owned()),
        service: Some(service),
        ..Default::default()
    });
    sync_vault_pages(cx);
}

mod environment;
pub use environment::update_environment;

pub(crate) fn update_viewport(
    id: &str,
    owner: &std::rc::Weak<()>,
    size: gpui_kit::Size<gpui_kit::Pixels>,
    cx: &App,
) {
    let Some(state) = cx
        .try_global::<HostViewRegistry>()
        .and_then(|r| r.views.get(id))
    else {
        return;
    };
    if state.eviction.is_some() || !std::ptr::eq(owner.as_ptr(), Rc::as_ptr(&state.generation)) {
        return;
    }
    if let Some(session) = &state.session {
        session.set_viewport(
            size.width.as_f32().round() as u16,
            size.height.as_f32().round() as u16,
        );
    }
}

/// Update OS window visibility (minimize/hide/show) and re-evaluate parked plugin views.
pub fn set_window_visible(visible: bool, in_vault: bool, locked: bool, cx: &mut App) {
    let Some(registry) = cx.try_global::<HostViewRegistry>() else {
        return;
    };
    let hidden = !visible;
    if registry.window_hidden == hidden {
        return;
    }
    cx.global_mut::<HostViewRegistry>().window_hidden = hidden;
    update_visibility(in_vault, locked, cx);
}

/// A hidden tab retains inputs briefly. Drop its whole session instead of
/// retaining old image and JS heaps indefinitely. Returning cancels the task.
pub fn update_visibility(in_vault: bool, locked: bool, cx: &mut App) {
    let Some(registry) = cx.try_global::<HostViewRegistry>() else {
        return;
    };
    if locked != registry.locked {
        let registry = cx.global_mut::<HostViewRegistry>();
        registry.locked = locked;
        if let Some(service) = &registry.service {
            service.set_plugins_locked(locked);
        }
        if locked {
            registry.views.clear();
            registry.overlay.invalidate(None);
            clear_badges(None, cx);
        }
        crate::shell::refresh_plugin_application_menu(cx);
    }
    if locked || cx.global::<HostViewRegistry>().views.is_empty() {
        return;
    }
    let host_visible = !cx.global::<HostViewRegistry>().window_hidden;
    let active = in_vault
        .then(|| cx.try_global::<VaultNavSidebarPrefs>())
        .flatten()
        .and_then(|p| p.selected_plugin_page())
        .map(|v| v.plugin_view_id.as_str());
    let mut schedule = Vec::new();
    let mut retry_visibility = false;
    let overlay = &cx.global::<HostViewRegistry>().overlay;
    for (id, state) in &cx.global::<HostViewRegistry>().views {
        let visible = host_visible
            && if overlay.contains(id) {
                overlay.active_key() == Some(id.as_str())
            } else {
                state
                    .terminal
                    .as_ref()
                    .map_or(Some(id.as_str()) == active, |slot| slot.visible)
            };
        // Check on every pass so a session that finished opening offscreen
        // also receives the latest selection. The session deduplicates edges.
        if let Some(session) = &state.session {
            retry_visibility |= !session.set_visible(visible);
        }
        if visible == state.eviction.is_some() {
            schedule.push((id.clone(), visible));
        }
    }
    if retry_visibility {
        cx.refresh_windows();
    }
    for (id, visible) in schedule {
        let task = if visible {
            None
        } else {
            let timer = activation::deadline(cx, 300);
            let view = id.clone();
            Some(cx.spawn(async move |cx| {
                timer.await;
                cx.update(|cx| {
                    cx.global_mut::<HostViewRegistry>().views.remove(&view);
                });
            }))
        };
        if let Some(state) = cx.global_mut::<HostViewRegistry>().views.get_mut(&id) {
            if !visible {
                state.assistant = None;
                // Hidden pages keep React state but can reload decoded assets on demand.
                state.images.clear();
                state.image_bytes = 0;
            }
            state.eviction = task;
        }
    }
}

pub fn sync_vault_pages(cx: &mut App) {
    let Some(service) = cx
        .try_global::<HostViewRegistry>()
        .and_then(|registry| registry.service.clone())
    else {
        return;
    };
    let locale = netcatty_ui::i18n::Messages::current(cx).locale();
    let mut changes = service.contribution_changes();
    let scan = cx.background_executor().spawn(async move {
        service.contribution_source().map(|source| (service, source))
    });
    // The registry owns one watcher. Replacing or closing it drops the
    // watcher, including any pending UI update. No package I/O on key changes.
    let task = cx.spawn(async move |cx| {
        let (mut service, mut source) = match scan.await {
            Ok(data) => data,
            Err(error) => {
                eprintln!("[plugin-views] vault pages unavailable: {error}");
                return;
            }
        };
        loop {
            changes.borrow_and_update();
            let catalog;
            (service, source, catalog) = cx.background_executor().spawn(async move {
                let catalog = service.evaluate_contributions(&source, locale);
                (service, source, catalog)
            }).await;
            cx.update(|cx| {
                let registry = cx.global_mut::<HostViewRegistry>();
                registry.menus.update(catalog.menus);
                registry.commands = catalog.commands;
                registry.bindings = catalog.bindings;
                registry.overlay.update(&catalog.views, catalog.palette);
                apply_vault_pages(&catalog.views, cx);
                crate::shell::refresh_plugin_application_menu(cx);
                cx.refresh_windows();
            });
            if changes.changed().await.is_err() {
                break;
            }
            cx.background_executor().timer(std::time::Duration::from_millis(50)).await;
        }
    });
    cx.global_mut::<HostViewRegistry>().conditions = Some(task);
}

impl HostViewRegistry {
    // An open tab keeps its tab entry after its idle session is discarded.
    // Visible views must never lose their inputs to a newer mount.
    fn make_room(&mut self) -> bool {
        if self.views.len() < VIEW_CAPACITY {
            return true;
        }
        let oldest = self.views.iter()
            .filter(|(_, state)| state.eviction.is_some())
            .min_by_key(|(_, state)| state.opened_at)
            .map(|(key, _)| key.clone());
        let Some(key) = oldest else { return false };
        self.views.remove(&key);
        true
    }

    fn reconcile(&mut self, contributions: &[HostViewContribution]) {
        // Dropping a removed or upgraded page closes its session, releases images
        // and ensures that late replies cannot populate a later instance.
        self.views.retain(|id, state| {
            if self.overlay.contains(id) { return true; }
            contributions.iter().any(|view| {
                state.terminal.as_ref().map_or_else(
                    || view.location == "vault-page" && view.view_id == *id,
                    |slot| view.location == "terminal-sidebar" && view.view_id == slot.view_id,
                ) && view.plugin_id == state.plugin_id
                    && self.versions.get(&view.plugin_id) == Some(&view.version)
            })
        });
        self.versions = contributions
            .iter()
            .map(|v| (v.plugin_id.clone(), v.version.clone()))
            .collect();
    }
}

fn apply_vault_pages(contributions: &[HostViewContribution], cx: &mut App) {
    // A locale or unrelated package change does not reset live badges.
    let old = cx.try_global::<VaultNavSidebarPrefs>();
    let versions = &cx.global::<HostViewRegistry>().versions;
    let pages = contributions.iter().filter(|v| v.location == "vault-page").map(|v| {
        let mut page = vault_page_descriptor(v);
        if versions.get(&v.plugin_id) == Some(&v.version) {
            page.badge = old.and_then(|prefs| prefs.plugin_pages.iter()
                .find(|p| p.plugin_id == v.plugin_id && p.plugin_view_id == v.view_id)?.badge.clone());
        }
        page
    }).collect();
    cx.global_mut::<HostViewRegistry>().reconcile(contributions);
    let mut installed: Vec<String> = contributions
        .iter()
        .map(|view| view.plugin_id.clone())
        .collect();
    installed.sort();
    installed.dedup();
    cx.global_mut::<HostViewRegistry>().terminal.update(contributions);
    VaultNavSidebarPrefs::sync_plugin_pages(pages, &installed, cx);
}

fn vault_page_descriptor(view: &HostViewContribution) -> PluginVaultNavDescriptor {
    PluginVaultNavDescriptor {
        nav_id: format!("{PLUGIN_VAULT_NAV_PREFIX}{}", view.view_id),
        label: view.title.clone(),
        plugin_name: view.plugin_name.clone(),
        plugin_id: view.plugin_id.clone(),
        plugin_view_id: view.view_id.clone(),
        icon: crate::chrome::plugins::resolve_plugin_contribution_icon(
            (!view.icon.is_empty()).then_some(view.icon.as_str()),
        ),
        badge: None,
    }
}

/// Open the view's session the first time it is shown. Later calls are no-ops. The
/// store is read off the UI thread, and the session is attached when it is ready.
pub fn ensure_view(plugin_id: &str, view_id: &str, cx: &mut App) {
    ensure_slot(plugin_id, view_id, view_id.to_owned(), format!("vault:{view_id}"), None, json!({}), cx);
}

fn ensure_slot(
    plugin_id: &str,
    view_id: &str,
    key: String,
    instance_id: String,
    terminal: Option<terminal::Slot>,
    params: serde_json::Value,
    cx: &mut App,
) {
    let Some(registry) = cx.try_global::<HostViewRegistry>() else {
        return;
    };
    if registry.locked || registry.views.contains_key(&key) {
        return;
    }
    let Some(service) = registry.service.clone() else {
        return;
    };
    let registry = cx.global_mut::<HostViewRegistry>();
    if !registry.make_room() {
        return;
    }
    let generation = Rc::new(());
    registry.views.insert(
        key.clone(),
        ViewState {
            opened_at: std::time::Instant::now(),
            activation: Default::default(),
            terminal,
            focus: None,
            generation: generation.clone(),
            plugin_id: plugin_id.to_owned(),
            eviction: None,
            assistant: None,
            updates_task: None,
            session: None,
            status: HostDrawnPageStatus::Loading,
            semantic: None,
            images: HashMap::new(),
            image_bytes: 0,
            next_event_id: 1,
        },
    );
    let plugin_id = plugin_id.to_owned();
    let view = view_id.to_owned();
    let opening = cx.background_executor().spawn(async move {
        service.open_host_view(&plugin_id, &view, &instance_id, params)
    });
    cx.spawn(async move |cx| {
        let opened = opening.await;
        cx.update(|cx| attach_session(&key, generation, opened, cx));
    })
    .detach();
}

fn attach_session(
    view_id: &str,
    generation: Rc<()>,
    opened: Result<HostViewSession, netcatty_transport::types::TransportError>,
    cx: &mut App,
) {
    let Some(state) = cx.global_mut::<HostViewRegistry>().views.get_mut(view_id) else {
        return;
    };
    if !Rc::ptr_eq(&state.generation, &generation) {
        return;
    }
    match opened {
        Ok(session) => {
            let updates = session.updates();
            state.session = Some(session);
            activation::attached(state);
            listen_for_updates(view_id, generation, updates, cx);
        }
        Err(error) => {
            state.status = HostDrawnPageStatus::Error(error.to_string());
            activation::attached(state);
        }
    }
    cx.refresh_windows();
}

// A worker may retain its sender after unload. Cancel the receive loop
// with its view instead of waiting for the next update or worker shutdown.
fn listen_for_updates(
    view_id: &str,
    generation: Rc<()>,
    updates: async_channel::Receiver<HostViewUpdate>,
    cx: &mut App,
) {
    let id = view_id.to_owned();
    let task = cx.spawn(async move |cx| {
        while let Ok(update) = updates.recv().await {
            cx.update(|cx| apply_update(&id, &generation, update, cx));
        }
    });
    if let Some(state) = cx.global_mut::<HostViewRegistry>().views.get_mut(view_id) {
        state.updates_task = Some(task);
    }
}

fn apply_update(view_id: &str, generation: &Rc<()>, update: HostViewUpdate, cx: &mut App) {
    let Some(state) = cx.global_mut::<HostViewRegistry>().views.get_mut(view_id) else {
        return;
    };
    if state.session.is_none() || !Rc::ptr_eq(&state.generation, generation) {
        return;
    }
    let parked = state.eviction.is_some();
    match update {
        HostViewUpdate::Semantic(view) => {
            state.semantic = Some(view);
            state.status = HostDrawnPageStatus::Ready;
        }
        HostViewUpdate::Failed(reason) => {
            state.semantic = None;
            state.assistant = None;
            state.updates_task = None;
            state.session = None;
            state.status = HostDrawnPageStatus::Error(reason);
        }
    }
    let cleared = state.session.is_none();
    if cleared {
        state.semantic = None;
        state.images.clear();
        state.image_bytes = 0;
        let owner = state.plugin_id.clone();
        clear_badges(Some(&owner), cx);
    }
    if !parked || cleared {
        cx.refresh_windows();
    }
}

fn active_page(cx: &App) -> Option<(&PluginVaultNavDescriptor, &ViewState)> {
    let page = cx
        .try_global::<VaultNavSidebarPrefs>()?
        .selected_plugin_page()?;
    let registry = cx.try_global::<HostViewRegistry>()?;
    let state = registry.views.get(&page.plugin_view_id)?;
    if registry.locked || state.eviction.is_some() || state.plugin_id != page.plugin_id {
        return None;
    }
    Some((page, state))
}

// Re-rendering or unloading a page must not retain its controls or window.
pub(crate) fn track_workbench(id: &str, focus: gpui_kit::WeakFocusHandle, cx: &mut App) {
    if cx.has_global::<HostViewRegistry>() {
        if let Some(state) = cx.global_mut::<HostViewRegistry>().views.get_mut(id) {
            state.focus = Some(focus);
        }
    }
}

// Remember only the mounted workbench. Its invoking button may disappear
// as soon as the plugin receives a confirmation response.
pub(crate) fn focused_workbench(
    plugin: &str,
    window: &gpui_kit::Window,
    cx: &App,
) -> Option<gpui_kit::WeakFocusHandle> {
    if !owns_window(window.window_handle().window_id(), cx) {
        return None;
    }
    let state = match overlay::active_key(cx) {
        Some(key) => cx.global::<HostViewRegistry>().views.get(key)?,
        None => active_page(cx)?.1,
    };
    let focus = state.focus.as_ref()?.upgrade()?;
    (state.plugin_id == plugin && focus.contains_focused(window, cx)).then(|| focus.downgrade())
}

// Electron inspects the page and its direct children below the DOM mount.
// Read the current tree so a removed workbench immediately loses its shortcut.
fn full_bleed_page(tree: &SemanticView) -> bool {
    let marked = |node: &netcatty_domain::plugin_semantic::Node| {
        node.props["layout"]["pageChrome"] == "full-bleed"
    };
    tree.roots()
        .iter()
        .filter_map(|id| tree.node(id))
        .any(|root| {
            marked(root)
                || root
                    .children
                    .iter()
                    .filter_map(|id| tree.node(id))
                    .any(marked)
        })
}

pub(crate) fn send_workbench_shortcut(
    shortcut: &str,
    neutral: bool,
    window: &mut gpui_kit::Window,
    cx: &mut App,
) -> bool {
    if !owns_window(window.window_handle().window_id(), cx) {
        return false;
    }
    let (key, state) = if let Some(key) = overlay::active_key(cx) {
        let Some(state) = cx.global::<HostViewRegistry>().views.get(key) else { return false };
        (key, state)
    } else if let Some((page, state)) = active_page(cx) {
        (page.plugin_view_id.as_str(), state)
    } else {
        return false;
    };
    let Some(tree) = state.semantic.as_deref() else {
        return false;
    };
    if tree.roots().is_empty() || (neutral && !full_bleed_page(tree)) {
        return false;
    }
    let Some(focus) = state.focus.as_ref().and_then(|f| f.upgrade()) else {
        return false;
    };
    if !focus.is_rendered(window) || !(neutral || focus.contains_focused(window, cx)) {
        return false;
    }
    let id = key.to_owned();
    let owner = Rc::downgrade(&state.generation);
    let sent = send_semantic(
        &id,
        &owner,
        json!({"nodeId":"root","type":"widget","widgetEvent":"workbenchShortcut","detail":{"shortcut":shortcut}}),
        cx,
    ).is_some();
    if sent && neutral {
        window.focus(&focus, cx);
    }
    sent
}

pub(crate) fn active_sidebar_tools(
    cx: &App,
) -> Option<(
    PluginVaultNavDescriptor,
    netcatty_transport::plugin_host::SidebarTools,
)> {
    let (page, state) = active_page(cx)?;
    let tools = state.session.as_ref()?.sidebar_tools();
    tools.snapshot()?;
    Some((page.clone(), tools))
}

pub(crate) fn assistant(view: &str, cx: &App) -> Option<Assistant> {
    cx.try_global::<HostViewRegistry>()?
        .views
        .get(view)?
        .assistant
        .clone()
}

pub(crate) fn set_assistant(view: &str, panel: Option<Assistant>, cx: &mut App) {
    if let Some(state) = cx.global_mut::<HostViewRegistry>().views.get_mut(view) {
        state.assistant = panel;
        cx.refresh_windows();
    }
}

pub fn render_state(view_id: &str, cx: &App) -> HostDrawnPageStatus {
    let Some(registry) = cx.try_global::<HostViewRegistry>() else {
        return HostDrawnPageStatus::Loading;
    };
    match registry.views.get(view_id) {
        Some(state) => state.status.clone(),
        None if registry.views.len() >= VIEW_CAPACITY =>
            HostDrawnPageStatus::Error("Too many open plugin views".into()),
        None => HostDrawnPageStatus::Loading,
    }
}

/// Discard only the failed generation. The next render opens a fresh session.
pub fn retry_failed(view_id: &str, cx: &mut App) {
    let registry = cx.global_mut::<HostViewRegistry>();
    if registry
        .views
        .get(view_id)
        .is_some_and(|s| matches!(s.status, HostDrawnPageStatus::Error(_)))
    {
        registry.views.remove(view_id);
        cx.refresh_windows();
    } else if !registry.views.contains_key(view_id) {
        cx.refresh_windows();
    }
}

pub fn semantic_state(view_id: &str, cx: &App) -> Option<Arc<SemanticView>> {
    cx.try_global::<HostViewRegistry>()?
        .views
        .get(view_id)?
        .semantic
        .clone()
}

// A view ID may be reused immediately after reload. Queued input must belong
// to this mount without keeping its session or rendered tree alive.
pub(crate) fn mount(view_id: &str, cx: &App) -> std::rc::Weak<()> {
    cx.try_global::<HostViewRegistry>()
        .and_then(|registry| registry.views.get(view_id))
        .map(|state| Rc::downgrade(&state.generation))
        .unwrap_or_default()
}

// A parked page still owns its JS state. Let the unmount clear transient
// interaction state without admitting any new input into the hidden page.
fn accepts_input(parked: bool, event: &serde_json::Value) -> bool {
    !parked
        || matches!(
            event["type"].as_str(),
            Some("mouseleave" | "focusout" | "pointercancel")
        )
}

#[test]
fn parked_plugin_only_receives_interaction_cleanup() {
    for kind in ["mouseleave", "focusout", "pointercancel"] {
        assert!(accepts_input(true, &json!({"type": kind})));
    }
    for kind in [
        "mouseenter",
        "focusin",
        "click",
        "pointerup",
        "keydown",
        "widget",
        "",
    ] {
        let event = json!({"type": kind});
        assert!(accepts_input(false, &event));
        assert!(!accepts_input(true, &event));
    }
}

pub(crate) fn send_semantic(
    view_id: &str,
    mount: &std::rc::Weak<()>,
    mut event: serde_json::Value,
    cx: &mut App,
) -> Option<u64> {
    let generation = mount.upgrade()?;
    let state = cx.global_mut::<HostViewRegistry>().views.get_mut(view_id)?;
    if !Rc::ptr_eq(&generation, &state.generation)
        || !accepts_input(state.eviction.is_some(), &event)
    {
        return None;
    }
    let event_id = state.next_event_id;
    event["eventId"] = json!(event_id);
    if !state.session.as_ref()?.send_event(event) {
        state.status = HostDrawnPageStatus::Error("Plugin event queue unavailable".into());
        state.semantic = None;
        state.assistant = None;
        state.updates_task = None;
        state.session = None;
        state.images.clear();
        state.image_bytes = 0;
        cx.refresh_windows();
        return None;
    }
    state.next_event_id += 1;
    Some(event_id)
}

pub fn image(
    view_id: &str,
    source: &str,
    mask: Option<u8>,
    rotate: bool,
    small: bool,
    cx: &mut App,
) -> Option<Arc<gpui_kit::RenderImage>> {
    use crate::chrome::plugins::{
        PLUGIN_ASSET_MAX_PATHS_PER_INSTANCE, PLUGIN_ASSET_MAX_TOTAL_BYTES_PER_INSTANCE,
    };
    let state = cx.global_mut::<HostViewRegistry>().views.get_mut(view_id)?;
    if state.eviction.is_some() {
        return None;
    }
    // An asset path always starts with "asset:". Colored variants cannot
    // collide with a plain asset and share its per-view count and byte limits.
    let variant;
    let cache_key = if mask.is_some() || rotate || small {
        variant = format!("{mask:?}:{rotate}:{small}:{source}");
        &variant
    } else {
        source
    };
    if let Some(image) = state.images.get(cache_key) {
        return image.clone();
    }
    if state.images.len() >= PLUGIN_ASSET_MAX_PATHS_PER_INSTANCE
        || state.image_bytes >= PLUGIN_ASSET_MAX_TOTAL_BYTES_PER_INSTANCE
    {
        return None;
    }
    let generation = state.generation.clone();
    let read = state.session.as_ref()?.image_reader(source);
    let source = cache_key.to_owned();
    let view_id = view_id.to_owned();
    state.images.insert(source.clone(), None);
    let task = cx.background_executor().spawn(async move {
        crate::chrome::plugins::semantic_renderer::decode_image(read()?, mask, rotate, small)
    });
    cx.spawn(async move |cx| {
        if let Some((image, size)) = task.await {
            cx.update(|cx| {
                let Some(state) = cx.global_mut::<HostViewRegistry>().views.get_mut(&view_id)
                else {
                    return;
                };
                if state.session.is_none()
                    || state.eviction.is_some()
                    || !Rc::ptr_eq(&state.generation, &generation)
                {
                    return;
                }
                if state.image_bytes + size > PLUGIN_ASSET_MAX_TOTAL_BYTES_PER_INSTANCE {
                    return;
                }
                if let Some(slot) = state.images.get_mut(&source).filter(|slot| slot.is_none()) {
                    *slot = Some(Arc::new(image));
                    state.image_bytes += size;
                    cx.refresh_windows();
                }
            });
        }
    })
    .detach();
    None
}

#[cfg(test)]
mod tests;

#[cfg(all(test, feature = "ui-tests", target_os = "macos"))]
mod capture_tests;
