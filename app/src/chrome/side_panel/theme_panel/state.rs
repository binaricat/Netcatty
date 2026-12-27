use super::*;

/// Callback signature consumed by `app/src/chrome/side_panel/mod.rs`.
pub type ThemePanelCallback = Rc<dyn Fn(ThemePanelEvent, &mut Window, &mut App)>;

/// Events emitted by `render_theme_side_panel` back to the host side-panel controller.
#[derive(Debug, Clone, PartialEq)]
pub enum ThemePanelEvent {
    SelectTheme(String),
    ResetTheme,
    ToggleFollowAppTheme(bool),
    SelectFontFamily(String),
    ResetFontFamily,
    SetFontSize(f32),
    ResetFontSize,
    SetFontWeight(u16),
    ResetFontWeight,
}

/// Props matching official `ThemeSidePanelProps` (`components/terminal/ThemeSidePanel.tsx:132-153`).
#[derive(Debug, Clone)]
pub struct ThemeSidePanelProps {
    pub tab_id: String,
    pub current_theme_id: String,
    pub global_theme_id: String,
    pub follow_app_terminal_theme: bool,
    pub current_font_family_id: String,
    pub global_font_family_id: String,
    pub current_font_size: f32,
    pub current_font_weight: u16,
    pub can_reset_theme: bool,
    pub can_reset_font_family: bool,
    pub can_reset_font_size: bool,
    pub can_reset_font_weight: bool,
}

/// Active sub-tab inside `ThemeSidePanel` (`components/terminal/ThemeSidePanel.tsx:26`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemePanelTab {
    #[default]
    Theme,
    Font,
    Custom,
}

/// Official 9 font weight options (`ThemeSidePanel.tsx:575-583`).
pub const FONT_WEIGHT_OPTIONS: &[(u16, &str)] = &[
    (100, "100 Thin"),
    (200, "200 ExtraLight"),
    (300, "300 Light"),
    (400, "400 Normal"),
    (500, "500 Medium"),
    (600, "600 SemiBold"),
    (700, "700 Bold"),
    (800, "800 ExtraBold"),
    (900, "900 Black"),
];

pub fn font_weight_label(weight: u16) -> &'static str {
    FONT_WEIGHT_OPTIONS
        .iter()
        .find(|(w, _)| *w == weight)
        .map(|(_, l)| *l)
        .unwrap_or("400 Normal")
}

pub(super) struct ThemePanelControls {
    pub(super) focus: FocusHandle,
    pub(super) weight_bounds: Rc<std::cell::Cell<Bounds<Pixels>>>,
    pub(super) weight_focus: FocusHandle,
    pub(super) theme_list_state: ListState,
    pub(super) theme_list_fingerprint: u64,
    pub(super) theme_list_count: usize,
    pub(super) font_scroll: UniformListScrollHandle,
    pub(super) custom_scroll: UniformListScrollHandle,
}

impl ThemePanelControls {
    pub(super) fn sync_theme_list(&mut self, row_count: usize, fingerprint: u64) -> ListState {
        if self.theme_list_fingerprint != fingerprint || self.theme_list_count != row_count {
            self.theme_list_state
                .reset_with_uniform_height(row_count, px(47.0));
            self.theme_list_fingerprint = fingerprint;
            self.theme_list_count = row_count;
        }
        self.theme_list_state.clone()
    }
}
#[derive(Default)]
pub(super) struct ThemePanelWindows(HashMap<WindowId, WeakEntity<ThemePanelUiState>>);
impl Global for ThemePanelWindows {}
#[derive(Clone, Copy)]
pub(super) struct ThemePanelScope {
    pub(super) window: WindowId,
    pub(super) entity: EntityId,
}
impl ThemePanelScope {
    pub(super) fn mount(tab: &str, window: &mut Window, cx: &mut App) -> Self {
        let input_owner = window.window_handle().window_id();
        let key = SharedString::from(format!("theme-panel-state-{tab}"));
        let id = input_owner;
        let state = window.use_keyed_state(key, cx, |_, cx| {
            let entity = cx.entity_id();
            cx.on_release(move |_, cx| {
                if cx
                    .try_global::<ThemePanelWindows>()
                    .and_then(|r| r.0.get(&id))
                    .is_some_and(|e| e.entity_id() == entity)
                {
                    cx.global_mut::<ThemePanelWindows>().0.remove(&id);
                }
            })
            .detach();
            ThemePanelUiState::default()
        });
        let scope = Self {
            window: id,
            entity: state.entity_id(),
        };
        if scope.state(cx).is_none() {
            cx.default_global::<ThemePanelWindows>()
                .0
                .insert(id, state.downgrade());
        }
        scope
    }
    pub(super) fn state(self, cx: &App) -> Option<Entity<ThemePanelUiState>> {
        cx.try_global::<ThemePanelWindows>()?
            .0
            .get(&self.window)?
            .upgrade()
            .filter(|s| s.entity_id() == self.entity)
    }
    pub(super) fn update(self, cx: &mut App, f: impl FnOnce(&mut ThemePanelUiState)) {
        if let Some(state) = self.state(cx) {
            state.update(cx, |s, _| f(s));
        }
    }
    pub(super) fn current(self, cx: &App) -> ThemePanelUiState {
        self.state(cx)
            .map(|s| s.read(cx).clone())
            .unwrap_or_default()
    }
}

/// Launch the native OS file picker (`cx.prompt_for_paths`) to import an `.itermcolors` file
/// (`ThemeSidePanel.tsx:253-275`, `ThemeCustomizeModal.tsx:403-432`).
pub(super) fn prompt_and_import_itermcolors(
    scope: ThemePanelScope,
    on_event: ThemePanelCallback,
    window: &mut Window,
    cx: &mut App,
) {
    let receiver = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("Import .itermcolors".into()),
    });
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(paths))) = receiver.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let name = crate::theme::terminal_appearance::itermcolors_import_name(&path).to_owned();
            let xml = match cx
                .background_executor()
                .spawn(async move { crate::theme::terminal_appearance::read_itermcolors(&path) })
                .await
            {
                Ok(content) => content,
                Err(err) => {
                    let _ = cx.update(|window, cx| {
                        scope.update(cx, |s| {
                            s.import_status = Some(format!("Read failed: {err}"));
                        });
                        window.refresh();
                    });
                    return;
                }
            };
            let _ = cx.update(|window, cx| {
                if scope.state(cx).is_none() {
                    return;
                }
                match parse_itermcolors(&xml, &name) {
                    Some(parsed) => {
                        let tid = parsed.id.clone();
                        if let Some(handle) = cx.try_global::<AppearanceStoreHandle>().cloned() {
                            if let Err(error) = handle
                                .0
                                .update(cx, |store, cx| store.add_custom_theme(parsed, cx))
                            {
                                scope.update(cx, |s| s.import_status = Some(error));
                                return;
                            }
                        }
                        scope.update(cx, |s| {
                            s.import_status = None;
                            s.active_tab = ThemePanelTab::Theme;
                        });
                        on_event(ThemePanelEvent::SelectTheme(tid), window, cx);
                    }
                    None => {
                        let messages = crate::chrome::i18n::Messages::current(cx);
                        let _response = window.prompt(
                            PromptLevel::Warning,
                            messages.text("terminal.customTheme.importError"),
                            None,
                            &["OK"],
                            cx,
                        );
                    }
                }
                window.refresh();
            });
        })
        .detach();
}

/// Filters, menus and editing drafts for this window and terminal tab.
#[derive(Debug, Clone, Default)]
pub struct ThemePanelUiState {
    pub active_tab: ThemePanelTab,
    pub font_weight_menu_open: bool,
    pub(super) weight_index: usize,
    pub import_status: Option<String>,
    pub editing_modal: Option<CustomThemeModalState>,
}

impl ThemePanelUiState {
    pub fn dismiss_for_window(window: &Window, cx: &mut App) -> bool {
        let input_owner = window.window_handle().window_id();
        let Some(state) = cx
            .try_global::<ThemePanelWindows>()
            .and_then(|r| r.0.get(&input_owner))
            .and_then(|e| e.upgrade())
        else {
            return false;
        };
        state.update(cx, |s, _| s.close_popovers_or_modals())
    }

    /// Enforce official rule (`ThemeSidePanel.tsx:187-192`): when `followAppTerminalTheme`
    /// is enabled, the `Custom` tab is hidden and active tab returns to `Theme`.
    pub fn reconcile_follow_app(&mut self, follow_app: bool) {
        if follow_app && self.active_tab == ThemePanelTab::Custom {
            self.active_tab = ThemePanelTab::Theme;
            self.editing_modal = None;
        }
    }

    /// Toggle font weight dropdown closed on second click.
    pub fn toggle_font_weight_menu(&mut self) {
        self.font_weight_menu_open = !self.font_weight_menu_open;
    }

    /// Close open dropdowns/popovers/modals on outside click or `Esc`.
    pub fn close_popovers_or_modals(&mut self) -> bool {
        if self.font_weight_menu_open {
            self.font_weight_menu_open = false;
            return true;
        }
        if let Some(ref mut modal) = self.editing_modal {
            if modal.open {
                modal.close();
                self.editing_modal = None;
                return true;
            }
        }
        false
    }
}

pub(super) fn builtin_panel_themes(follow_app: bool) -> &'static [&'static RendererTerminalTheme] {
    if follow_app {
        static FOLLOW_APP: OnceLock<Vec<&'static RendererTerminalTheme>> = OnceLock::new();
        FOLLOW_APP
            .get_or_init(|| {
                all_themes()
                    .iter()
                    .filter(|t| is_follow_app_terminal_theme_id(&t.id))
                    .collect()
            })
            .as_slice()
    } else {
        static MANUAL: OnceLock<Vec<&'static RendererTerminalTheme>> = OnceLock::new();
        MANUAL
            .get_or_init(|| user_visible_themes().iter().collect())
            .as_slice()
    }
}

