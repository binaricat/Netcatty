use super::*;
use netcatty_domain::FileVaultStore;

/// Plugin-contributed Vault navigation page descriptor for sidebar rendering.
#[derive(Debug, Clone)]
pub struct PluginVaultNavDescriptor {
    pub nav_id: String,
    pub label: String,
    pub plugin_name: String,
    pub plugin_id: String,
    pub plugin_view_id: String,
    pub icon: IconName,
    pub badge: Option<PluginViewBadgeDisplay>,
}

// ---------------------------------------------------------------------------
// Drag & Context Menu State + Disk Persistence (`VaultNavSidebarPrefs`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(super) struct VaultNavDragPayload {
    pub(super) item_id: String,
    pub(super) label: String,
    pub(super) from_popover: bool,
    pub(super) bg: Hsla,
    pub(super) fg: Hsla,
    pub(super) border: Hsla,
}

impl Render for VaultNavDragPayload {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(target_os = "macos")]
        if !self.from_popover {
            let id = _window.window_handle().window_id();
            let prefs = _cx.global::<VaultNavSidebarPrefs>();
            if prefs.drag_owner != Some(id)
                && !prefs.active_drop.as_ref().is_some_and(|drop| drop.window == id)
            {
                return div();
            }
        }
        div()
            .px(px(10.0))
            .py(px(5.0))
            .rounded(px(RADIUS_MD))
            .bg(self.bg)
            .border_1()
            .border_color(self.border)
            .text_size(px(12.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(self.fg)
            .child(self.label.clone())
    }
}

#[derive(Debug, Clone)]
pub struct VaultNavContextMenuState {
    pub item_id: String,
    pub label: String,
    pub index_in_visible: usize,
    pub visible_len: usize,
    pub locked: bool,
    pub can_hide: bool,
    pub x: f32,
    pub y: f32,
    pub viewport: (f32, f32),
    pub highlight: Option<usize>,
    pub focus: FocusHandle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum VaultNavCtxAction {
    Hide,
    MoveUp,
    MoveDown,
    Customize,
    Reset,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultNavDropIndicator {
    pub target_id: String,
    pub position: VaultNavDropPosition,
    pub window: WindowId,
}

/// Global preferences & interactive state for `VaultNavSidebar` and `VaultNavCustomizePopover`.
#[derive(Clone)]
pub struct VaultNavSidebarPrefs {
    pub config: VaultNavConfig,
    pub customize_open: bool,
    pub context_menu: Option<VaultNavContextMenuState>,
    pub active_drop: Option<VaultNavDropIndicator>,
    pub dragged_item: Option<String>,
    pub(super) drag_owner: Option<WindowId>,
    pub(super) customize_drag: bool,
    pub plugin_pages: Vec<PluginVaultNavDescriptor>,
    pub selected_plugin_nav_id: Option<String>,
    pub(super) storage_path_override: Option<PathBuf>,
    pub(super) loaded_from_disk: bool,
}

impl Default for VaultNavSidebarPrefs {
    fn default() -> Self {
        Self {
            config: VaultNavConfig::default(),
            customize_open: false,
            context_menu: None,
            active_drop: None,
            dragged_item: None,
            drag_owner: None,
            customize_drag: false,
            plugin_pages: Vec::new(),
            selected_plugin_nav_id: None,
            storage_path_override: None,
            loaded_from_disk: false,
        }
    }
}

impl Global for VaultNavSidebarPrefs {}

pub(super) fn nav_config_disk_path(override_path: Option<&PathBuf>) -> Option<PathBuf> {
    if let Some(p) = override_path {
        return Some(p.clone());
    }
    if cfg!(test) {
        return None;
    }
    #[cfg(feature = "ui-tests")]
    if let Some(profile) = std::env::var_os("NETCATTY_UI_TEST_PROFILE") {
        return Some(PathBuf::from(profile).join("vault-nav-config.json"));
    }
    netcatty_domain::profile_directory::profile_directory()
        .map(|dir| dir.join("vault-nav-config.json"))
}

pub(super) fn load_nav_config_from_disk(
    active_plugin_ids: &[String],
    override_path: Option<&PathBuf>,
) -> Option<VaultNavConfig> {
    let path = nav_config_disk_path(override_path)?;
    let raw = match path.parent().and_then(FileVaultStore::desktop_nav) {
        Some(result) => result.ok()??,
        None => std::fs::read_to_string(path).ok()?,
    };
    let val: serde_json::Value = serde_json::from_str(&raw).ok()?;
    Some(parse_nav_config(&val, active_plugin_ids))
}

fn parse_nav_config(val: &serde_json::Value, active_plugin_ids: &[String]) -> VaultNavConfig {
    let order: Vec<String> = val
        .get("order")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    let hidden: Vec<String> = val
        .get("hidden")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    normalize_vault_nav_config(
        &order,
        &hidden,
        active_plugin_ids,
        &ReconcileVaultNavOptions {
            prune_missing_plugins: Some(false),
            ..Default::default()
        },
    )
}

pub(super) fn save_nav_config_to_disk(config: &VaultNavConfig, override_path: Option<&PathBuf>) {
    let Some(path) = nav_config_disk_path(override_path) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let payload = serde_json::json!({
        "order": config.order,
        "hidden": config.hidden,
    });
    if let Some(root) = path.parent().filter(|p| FileVaultStore::desktop_profile_attached(p)) {
        let _ = FileVaultStore::save_desktop_nav(root, &payload);
        return;
    }
    if let Ok(bytes) = serde_json::to_string_pretty(&payload) {
        let _ = std::fs::write(path, bytes);
    }
}

impl VaultNavSidebarPrefs {
    pub(super) fn active_plugin_ids(&self) -> Vec<String> {
        self.plugin_pages.iter().map(|p| p.nav_id.clone()).collect()
    }

    pub fn selected_plugin_page(&self) -> Option<&PluginVaultNavDescriptor> {
        let nav_id = self.selected_plugin_nav_id.as_deref()?;
        if !self.visible_ids().iter().any(|id| id == nav_id) {
            return None;
        }
        self.plugin_pages.iter().find(|p| p.nav_id == nav_id)
    }

    pub(crate) fn apply_desktop_layout(value: &serde_json::Value, cx: &mut App) {
        Self::ensure_loaded(cx);
        let prefs = cx.global::<Self>();
        if nav_config_disk_path(prefs.storage_path_override.as_ref())
            .is_some_and(|path| path.parent().is_some_and(FileVaultStore::desktop_profile_attached)
                || path.try_exists().unwrap_or(true))
        {
            return;
        }
        let config = parse_nav_config(value, &prefs.active_plugin_ids());
        if prefs.config != config {
            cx.global_mut::<Self>().config = config;
            cx.refresh_windows();
        }
    }

    #[cfg(test)]
    /// Bind an explicit profile-scoped config file (used by isolated tests and profile dirs).
    pub fn bind_storage_path(path: PathBuf, cx: &mut App) {
        if !cx.has_global::<Self>() {
            cx.set_global(Self::default());
        }
        let plugin_ids = cx.global::<Self>().active_plugin_ids();
        let loaded = load_nav_config_from_disk(&plugin_ids, Some(&path));
        let prefs = cx.global_mut::<Self>();
        prefs.storage_path_override = Some(path);
        prefs.config = loaded.unwrap_or_else(|| create_default_vault_nav_config(&plugin_ids));
        prefs.loaded_from_disk = true;
        cx.refresh_windows();
    }

    /// Sync active plugin vault pages and badges, reconciling order/hidden config and
    /// falling back to a visible section if the selected plugin page was removed or hidden.
    pub fn sync_plugin_pages(
        pages: Vec<PluginVaultNavDescriptor>,
        installed_plugin_ids: &[String],
        cx: &mut App,
    ) {
        Self::ensure_loaded(cx);
        {
            let prefs = cx.global_mut::<Self>();
            prefs.plugin_pages = pages;
            let active_ids = prefs.active_plugin_ids();
            let owner_map: HashMap<String, String> = prefs
                .plugin_pages
                .iter()
                .map(|p| (p.nav_id.clone(), p.plugin_id.clone()))
                .collect();
            prefs.config = reconcile_vault_nav_config(
                &prefs.config,
                &active_ids,
                &ReconcileVaultNavOptions {
                    prune_missing_plugins: Some(true),
                    installed_plugin_ids,
                    plugin_owner_by_nav_id: Some(&owner_map),
                },
            );
            if let Some(selected) = prefs.selected_plugin_nav_id.clone() {
                let visible = get_visible_vault_nav_ids(&prefs.config, &active_ids);
                if !visible.iter().any(|id| id == &selected) {
                    let fb = resolve_fallback_vault_section(&selected, &visible);
                    prefs.selected_plugin_nav_id =
                        is_plugin_vault_nav_id(&fb).then_some(fb);
                }
            }
        }
        cx.refresh_windows();
    }

    pub(super) fn ensure_loaded(cx: &mut App) {
        if !cx.has_global::<Self>() {
            let mut prefs = Self::default();
            if let Some(disk_cfg) = load_nav_config_from_disk(&[], None) {
                prefs.config = disk_cfg;
            }
            prefs.loaded_from_disk = true;
            cx.set_global(prefs);
            return;
        }
        let needs_load = !cx.global::<Self>().loaded_from_disk;
        if !needs_load {
            let (plugin_ids, override_path) = {
                let g = cx.global::<Self>();
                (g.active_plugin_ids(), g.storage_path_override.clone())
            };
            if let Some(disk) = load_nav_config_from_disk(&plugin_ids, override_path.as_ref()) {
                let prefs = cx.global_mut::<Self>();
                if prefs.config.order != disk.order || prefs.config.hidden != disk.hidden {
                    prefs.config = disk;
                    cx.refresh_windows();
                }
            }
        }
        if needs_load {
            let (plugin_ids, override_path) = {
                let g = cx.global::<Self>();
                (g.active_plugin_ids(), g.storage_path_override.clone())
            };
            let loaded = load_nav_config_from_disk(&plugin_ids, override_path.as_ref());
            let prefs = cx.global_mut::<Self>();
            if let Some(cfg) = loaded {
                prefs.config = cfg;
            }
            prefs.loaded_from_disk = true;
        }
    }

    pub fn snapshot(cx: &App) -> Self {
        cx.try_global::<Self>().cloned().unwrap_or_default()
    }

    // Navigation preferences are shared, mounted plugin controls and selection
    // belong only to the window that installed the plugin host.
    pub(crate) fn for_window(window: gpui_kit::WindowId, cx: &App) -> Self {
        let mut prefs = Self::snapshot(cx);
        if !crate::runtime::plugin_host_views::owns_window(window, cx) {
            prefs.plugin_pages.clear();
            prefs.selected_plugin_nav_id = None;
        }
        prefs
    }

    pub fn open_customize_popover(cx: &mut App) {
        Self::ensure_loaded(cx);
        let prefs = cx.global_mut::<Self>();
        prefs.context_menu = None;
        prefs.active_drop = None;
        prefs.customize_open = true;
        cx.refresh_windows();
    }

    pub fn open_context_menu(menu: VaultNavContextMenuState, cx: &mut App) {
        Self::ensure_loaded(cx);
        let prefs = cx.global_mut::<Self>();
        prefs.customize_open = false;
        prefs.active_drop = None;
        prefs.context_menu = Some(menu);
        cx.refresh_windows();
    }

    pub fn close_context_menu(cx: &mut App) {
        if cx.has_global::<Self>() {
            let prefs = cx.global_mut::<Self>();
            if prefs.context_menu.take().is_some() {
                cx.refresh_windows();
            }
        }
    }

    pub(crate) fn close_popover(input_owner: gpui_kit::WindowId, cx: &mut App) -> bool {
        let mut closed = crate::chrome::vault::VaultUiOverlayState::close_all_overlays(input_owner, cx);
        if cx.has_global::<Self>() {
            let prefs = cx.global_mut::<Self>();
            if prefs.context_menu.take().is_some() {
                closed = true;
            }
            if prefs.customize_open {
                prefs.customize_open = false;
                if prefs.customize_drag { prefs.clear_drag(); }
                closed = true;
            }
            if closed {
                cx.refresh_windows();
                return true;
            }
        }
        closed
    }

    /// Update visibility for `item_id` and return the fallback section ID if `active_id`
    /// is now hidden (`VaultNavSidebar.test.tsx:154-166,309-317`).
    pub fn set_item_visible(
        item_id: &str,
        visible: bool,
        active_id: &str,
        cx: &mut App,
    ) -> Option<String> {
        Self::ensure_loaded(cx);
        let fallback = {
            let prefs = cx.global_mut::<Self>();
            let plugin_ids = prefs.active_plugin_ids();
            prefs.config =
                set_vault_nav_item_visibility(&prefs.config, item_id, visible, &plugin_ids);
            prefs.context_menu = None;
            save_nav_config_to_disk(&prefs.config, prefs.storage_path_override.as_ref());
            if !visible && active_id == item_id {
                let visible_ids = get_visible_vault_nav_ids(&prefs.config, &plugin_ids);
                let fb = resolve_fallback_vault_section(active_id, &visible_ids);
                if prefs.selected_plugin_nav_id.as_deref() == Some(item_id) {
                    prefs.selected_plugin_nav_id = is_plugin_vault_nav_id(&fb).then(|| fb.clone());
                }
                Some(fb)
            } else {
                None
            }
        };
        cx.refresh_windows();
        fallback
    }

    pub(super) fn begin_drag(item_id: &str, owner: WindowId, customize: bool, cx: &mut App) {
        Self::ensure_loaded(cx);
        let prefs = cx.global_mut::<Self>();
        prefs.drag_owner = Some(owner);
        prefs.customize_drag = customize;
        prefs.dragged_item = Some(item_id.to_string());
        prefs.active_drop = None;
    }

    pub(super) fn clear_drag(&mut self) {
        self.drag_owner = None;
        self.customize_drag = false;
        self.dragged_item = None;
        self.active_drop = None;
    }

    pub fn cancel_drag(window: &mut Window, cx: &mut App) -> bool {
        let owner = window.window_handle().window_id();
        if cx.try_global::<Self>().and_then(|prefs| prefs.drag_owner) != Some(owner) {
            return false;
        }
        cx.global_mut::<Self>().clear_drag();
        let stopped = cx.stop_active_drag(window);
        // The drop indicator is shared, but GPUI only refreshes the source window.
        cx.refresh_windows();
        stopped
    }

    pub fn set_context_menu_highlight(index: Option<usize>, cx: &mut App) {
        if let Some(menu) = cx.global_mut::<Self>().context_menu.as_mut() {
            if menu.highlight != index {
                menu.highlight = index;
                cx.refresh_windows();
            }
        }
    }

    pub fn update_drop_target(
        window: WindowId,
        target_id: &str,
        bounds: Bounds<Pixels>,
        pointer: Point<Pixels>,
        cx: &mut App,
    ) {
        Self::ensure_loaded(cx);
        let prefs = cx.global_mut::<Self>();
        let current = prefs.active_drop.clone();
        let is_self = prefs.dragged_item.as_deref() == Some(target_id);
        // Every row receives the move. Only the previous target may clear its indicator.
        let next = if !is_self && bounds.contains(&pointer) {
            Some(VaultNavDropIndicator {
                target_id: target_id.to_string(),
                position: if pointer.y < bounds.center().y {
                    VaultNavDropPosition::Before
                } else {
                    VaultNavDropPosition::After
                },
                window,
            })
        } else if current.as_ref().is_some_and(|d| d.window == window && d.target_id == target_id) {
            None
        } else {
            current.clone()
        };
        if next != current {
            prefs.active_drop = next;
            cx.refresh_windows();
        }
    }

    pub fn reorder_item(
        dragged_id: &str,
        target_id: &str,
        position: VaultNavDropPosition,
        cx: &mut App,
    ) {
        Self::ensure_loaded(cx);
        {
            let prefs = cx.global_mut::<Self>();
            prefs.config = reorder_vault_nav_items(&prefs.config, dragged_id, target_id, position);
            prefs.clear_drag();
            save_nav_config_to_disk(&prefs.config, prefs.storage_path_override.as_ref());
        }
        cx.refresh_windows();
    }

    pub fn move_item(
        item_id: &str,
        direction: VaultNavMoveDirection,
        visible_only_scope: bool,
        cx: &mut App,
    ) {
        Self::ensure_loaded(cx);
        {
            let prefs = cx.global_mut::<Self>();
            let plugin_ids = prefs.active_plugin_ids();
            let scope = if visible_only_scope {
                get_visible_vault_nav_ids(&prefs.config, &plugin_ids)
            } else {
                get_manageable_vault_nav_ids(&prefs.config, &plugin_ids)
            };
            prefs.config = move_vault_nav_item(&prefs.config, item_id, direction, Some(&scope));
            prefs.context_menu = None;
            save_nav_config_to_disk(&prefs.config, prefs.storage_path_override.as_ref());
        }
        cx.refresh_windows();
    }

    pub fn reset_defaults(cx: &mut App) {
        Self::ensure_loaded(cx);
        {
            let prefs = cx.global_mut::<Self>();
            let plugin_ids = prefs.active_plugin_ids();
            prefs.config = reset_vault_nav_config(&plugin_ids);
            prefs.context_menu = None;
            prefs.active_drop = None;
            save_nav_config_to_disk(&prefs.config, prefs.storage_path_override.as_ref());
        }
        cx.refresh_windows();
    }

    #[cfg(test)]
    pub fn is_visible(&self, section: VaultNavSection) -> bool {
        if is_locked_vault_nav_id(section.id()) {
            return true;
        }
        !self.config.hidden.iter().any(|h| h == section.id())
    }

    pub fn is_customized(&self) -> bool {
        let plugin_ids = self.active_plugin_ids();
        is_custom_vault_nav_config(&self.config, &plugin_ids)
    }

    pub fn visible_ids(&self) -> Vec<String> {
        let plugin_ids = self.active_plugin_ids();
        get_visible_vault_nav_ids(&self.config, &plugin_ids)
    }

    pub fn manageable_ids(&self) -> Vec<String> {
        let plugin_ids = self.active_plugin_ids();
        get_manageable_vault_nav_ids(&self.config, &plugin_ids)
    }

    pub fn can_hide(&self, id: &str) -> bool {
        let plugin_ids = self.active_plugin_ids();
        can_hide_vault_nav_item(&self.config, id, &plugin_ids)
    }
}
