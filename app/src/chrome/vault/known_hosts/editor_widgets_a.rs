use super::*;

pub(super) const KH_SEARCH_PREFIX: &str = "vault.known_hosts.search.";

// ---------------------------------------------------------------------------
// Shared reactive input & multi-line editor helpers for Vault subpages
// ---------------------------------------------------------------------------

/// Global registry for true multi-line `TextareaState` and Monaco-grade `EditorState`
/// instances used by Vault forms and Notes.
///
/// Unlike single-line `InputState` (which strips `\n`), both `TextareaState` and
/// `EditorState` preserve all newlines, soft-wrapping, selection, and multi-line editing.
#[derive(Default)]
pub(super) struct VaultEditorRegistry {
    pub(super) textareas: HashMap<String, Entity<TextareaState>>,
    pub(super) editors: HashMap<String, Entity<EditorState>>,
    pub(super) block_editors: HashMap<String, Entity<BlockEditorState>>,
    pub(super) subscriptions: HashMap<String, Subscription>,
}

pub(super) struct VaultMarkdownInitialized;
impl Global for VaultMarkdownInitialized {}

pub(in crate::chrome::vault) fn watch_textarea_edits(
    owner: gpui_kit::WindowId,
    key: &str,
    cx: &mut App,
    on_edit: impl Fn() + 'static,
) -> Option<Subscription> {
    let textarea = WindowState::<VaultEditorRegistry>::get(owner, cx)?.textareas.get(key)?.clone();
    Some(cx.subscribe(&textarea, move |_, event: &InputEvent, _| {
        if matches!(event, InputEvent::Change) {
            on_edit();
        }
    }))
}

// Hold only a few image-heavy parses while the reader is mounted. Avoid
// retaining editors (selection, focus, undo history and stale subscriptions).
#[derive(Default)]
struct ReadingImages(std::collections::VecDeque<netcatty_ui::markdown_editor::ParsedMarkdown>);

impl ReadingImages {
    fn get(&mut self, source: &str) -> Option<&netcatty_ui::markdown_editor::ParsedMarkdown> {
        const LIMIT: usize = 1024 * 1024;
        if !(32 * 1024..=LIMIT).contains(&source.len()) || !source.contains("data:image/") {
            return None;
        }
        let entry = if let Some(i) = self.0.iter().position(|entry| entry.source() == source) {
            self.0.remove(i)?
        } else {
            let parsed = netcatty_ui::markdown_editor::ParsedMarkdown::new(source.to_owned().into()).ok()?;
            while self.0.len() >= 3
                || self.0.iter().map(|entry| entry.source().len()).sum::<usize>() + source.len() > LIMIT
            {
                self.0.pop_back()?;
            }
            parsed
        };
        self.0.push_front(entry);
        self.0.front()
    }
}

impl VaultEditorRegistry {
    pub(super) fn contains_textarea(owner: gpui_kit::WindowId, key: &str, cx: &App) -> bool {
        WindowState::<Self>::get(owner, cx)
            .is_some_and(|reg| reg.textareas.contains_key(key))
    }

    pub(super) fn contains_editor(owner: gpui_kit::WindowId, key: &str, cx: &App) -> bool {
        WindowState::<Self>::get(owner, cx)
            .is_some_and(|reg| reg.editors.contains_key(key))
    }

    pub(super) fn contains_block_editor(owner: gpui_kit::WindowId, key: &str, cx: &App) -> bool {
        WindowState::<Self>::get(owner, cx)
            .is_some_and(|reg| reg.block_editors.contains_key(key))
    }

    pub(super) fn ensure_textarea(
        key: &str,
        initial: &str,
        placeholder: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<TextareaState> {
        let owner = window.window_handle().window_id();
        if let Some(existing) = WindowState::<Self>::get_mut(owner, cx).textareas.get(key).cloned() {
            return existing;
        }
        let placeholder_owned = placeholder.to_string();
        let initial_owned = initial.to_string();
        let entity = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx)
                .placeholder(placeholder_owned)
                .soft_wrap(true);
            if !initial_owned.is_empty() {
                state = state.default_value(initial_owned);
            }
            state
        });
        let subscription = cx.subscribe(&entity, |_entity, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.refresh_windows();
            }
        });
        let reg = WindowState::<Self>::get_mut(owner, cx);
        reg.textareas.insert(key.to_string(), entity.clone());
        reg.subscriptions.insert(key.to_string(), subscription);
        entity
    }

    pub(super) fn ensure_code_editor(
        key: &str,
        initial: &str,
        placeholder: &str,
        language: &str,
        line_numbers: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<EditorState> {
        let owner = window.window_handle().window_id();
        if let Some(existing) = WindowState::<Self>::get_mut(owner, cx).editors.get(key).cloned() {
            return existing;
        }
        let placeholder_owned = placeholder.to_string();
        let initial_owned = initial.to_string();
        // Notes use a plain textarea in Electron. Keep code-specific editing
        // features for the shared snippet editor only.
        let code_features = language != "plaintext";
        let lang_owned = language.to_string();
        let entity = cx.new(|cx| {
            let mut state = EditorState::new(window, cx)
                .language(lang_owned)
                .line_number(line_numbers)
                // Electron's `NoteSourceEditor` textarea is `whitespace-pre overflow-auto`:
                // long lines scroll horizontally instead of wrapping.
                .soft_wrap(false)
                .scroll_beyond_last_line(Some(0))
                .cursor_surrounding_lines(Some(0))
                .searchable(true)
                .replaceable(true)
                .auto_close(code_features)
                .folding(code_features)
                .tab_size(TabSize {
                    tab_size: 2,
                    hard_tabs: false,
                })
                .placeholder(placeholder_owned);
            if !initial_owned.is_empty() {
                state = state.default_value(initial_owned);
            }
            state
        });
        let subscription = cx.subscribe(&entity, |_entity, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.refresh_windows();
            }
        });
        let reg = WindowState::<Self>::get_mut(owner, cx);
        reg.editors.insert(key.to_string(), entity.clone());
        reg.subscriptions.insert(key.to_string(), subscription);
        entity
    }

    pub(super) fn ensure_block_editor(
        key: &str,
        initial: &str,
        readonly: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<BlockEditorState> {
        let owner = window.window_handle().window_id();
        if !cx.has_global::<VaultMarkdownInitialized>() {
            netcatty_ui::init_markdown_editor(cx);
            cx.set_global(VaultMarkdownInitialized);
        }
        let images = (readonly && key.starts_with("vault.notes.body.")).then(|| {
            window.use_keyed_state("notes-reading-images", cx, |_, _| {
                Rc::new(std::cell::RefCell::new(ReadingImages::default()))
            })
        });
        if let Some(existing) = WindowState::<Self>::get_mut(owner, cx).block_editors.get(key).cloned() {
            if existing.read(cx).is_readonly() != readonly {
                existing.update(cx, |s, cx| s.set_readonly(readonly, cx));
            }
            return existing;
        }
        let images = images.map(|images| images.read(cx).clone());
        let entity = cx.new(|cx| {
            let mut state = images.and_then(|images| {
                let mut images = images.borrow_mut();
                BlockEditorState::from_parsed(images.get(initial)?, window, cx).ok()
            }).unwrap_or_else(|| BlockEditorState::new(window, cx).with_source(initial));
            if readonly {
                state.set_readonly(true, cx);
            }
            state
        });
        let subscription = cx.subscribe(&entity, |_entity, event: &BlockEditorEvent, cx| {
            if matches!(event, BlockEditorEvent::Changed { .. }) {
                cx.refresh_windows();
            }
        });
        let reg = WindowState::<Self>::get_mut(owner, cx);
        if key.starts_with("vault.notes.body.") {
            let stale: Vec<String> = reg
                .block_editors
                .keys()
                .filter(|k| k.starts_with("vault.notes.body.") && k.as_str() != key)
                .cloned()
                .collect();
            for old_key in stale {
                reg.block_editors.remove(&old_key);
                reg.subscriptions.remove(&old_key);
            }
        }
        reg.block_editors.insert(key.to_string(), entity.clone());
        reg.subscriptions.insert(key.to_string(), subscription);
        entity
    }

    pub(super) fn value(owner: gpui_kit::WindowId, key: &str, cx: &App) -> Option<String> {
        let reg = WindowState::<Self>::get(owner, cx)?;
        if let Some(block) = reg.block_editors.get(key) {
            return Some(block.read(cx).source());
        }
        if let Some(editor) = reg.editors.get(key) {
            return Some(editor.read(cx).value().to_string());
        }
        if let Some(ta) = reg.textareas.get(key) {
            return Some(ta.read(cx).value().to_string());
        }
        None
    }

    pub(super) fn get_editor(owner: gpui_kit::WindowId, key: &str, cx: &App) -> Option<Entity<EditorState>> {
        WindowState::<Self>::get(owner, cx)
            .and_then(|reg| reg.editors.get(key).cloned())
    }

    pub(super) fn get_block_editor(owner: gpui_kit::WindowId, key: &str, cx: &App) -> Option<Entity<BlockEditorState>> {
        WindowState::<Self>::get(owner, cx)
            .and_then(|reg| reg.block_editors.get(key).cloned())
    }

    pub(super) fn remove_prefix(owner: gpui_kit::WindowId, prefix: &str, cx: &mut App) {
        if let Some(reg) = WindowState::<Self>::get_existing_mut(owner, cx) {
            reg.textareas.retain(|k, _| !k.starts_with(prefix));
            reg.editors.retain(|k, _| !k.starts_with(prefix));
            reg.block_editors.retain(|k, _| !k.starts_with(prefix));
            reg.subscriptions.retain(|k, _| !k.starts_with(prefix));
        }
    }
}

/// Remove every registered single-line, textarea, code-editor, and markdown-editor state under `prefix`.
#[allow(dead_code)]
pub(in crate::chrome::vault) fn remove_vault_editor_prefix(input_owner: gpui_kit::WindowId, prefix: &str, cx: &mut App) {
    UiInputRegistry::remove_prefix(input_owner, prefix, cx);
    VaultEditorRegistry::remove_prefix(input_owner, prefix, cx);
}

/// Lookup an active `Entity<EditorState>` by key (e.g. for Source Mode Markdown toolbar wrapping).
#[allow(dead_code)]
pub(in crate::chrome::vault) fn get_code_editor_entity(input_owner: gpui_kit::WindowId, key: &str, cx: &App) -> Option<Entity<EditorState>> {
    VaultEditorRegistry::get_editor(input_owner, key, cx)
}

/// Lookup an active `Entity<BlockEditorState>` by key (e.g. for Live Preview Markdown toolbar commands).
#[allow(dead_code)]
pub(in crate::chrome::vault) fn get_block_editor_entity(input_owner: gpui_kit::WindowId, key: &str, cx: &App) -> Option<Entity<BlockEditorState>> {
    VaultEditorRegistry::get_block_editor(input_owner, key, cx)
}

/// Read live text from `VaultEditorRegistry` or `UiInputRegistry` if registered;
/// otherwise fall back to `fallback`.
pub(in crate::chrome::vault) fn live_input_value(input_owner: gpui_kit::WindowId, key: &str, fallback: &str, cx: &App) -> String {
    if let Some(val) = VaultEditorRegistry::value(input_owner, key, cx) {
        return val;
    }
    if UiInputRegistry::contains(input_owner, key, cx) {
        UiInputRegistry::value(input_owner, key, cx)
    } else {
        fallback.to_string()
    }
}

/// Full-window transparent deferred backdrop at `Z_POPOVER` that dismisses an open
/// dropdown/popover on any outside left or right click (including second-click outside
/// the menu panel) without propagating click events underneath.
pub(in crate::chrome::vault) fn render_popover_dismiss_backdrop(
    id: impl Into<ElementId>,
    on_dismiss: impl Fn(&mut Window, &mut App) + Clone + 'static,
) -> AnyElement {
    let on_left = on_dismiss.clone();
    let on_right = on_dismiss;
    deferred(
        div()
            .id(id.into())
            .absolute()
            .inset_0()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
                on_left(window, cx);
            })
            .on_mouse_down(MouseButton::Right, move |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
                on_right(window, cx);
            }),
    )
    .with_priority(Z_POPOVER)
    .into_any_element()
}

/// Official `vaultHeaderIconButtonClass` (`h-10 w-10` with `16px` icon + `10px` chevron).
pub(in crate::chrome::vault) fn vault_header_icon_chevron_btn(
    id: impl Into<ElementId>,
    icon: IconName,
    ui: &UiTokens,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let hover_bg = netcatty_ui::vault::toolbar_fill(ui.foreground, true);
    let fg = ui.foreground;
    div()
        .id(id.into())
        .w(px(40.0))
        .h(px(40.0))
        .rounded(px(RADIUS_MD))
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(2.0))
        .cursor_pointer()
        .text_color(ui.muted_foreground)
        .hover(move |s| s.bg(hover_bg).text_color(fg))
        .on_click(on_click)
        .child(Icon::new(icon).size(px(16.0)))
        .child(Icon::new(IconName::ChevronDown).size(px(10.0)))
}

pub(in crate::chrome::vault) type LiveTextCallback = Rc<dyn Fn(String, &mut Window, &mut App) + 'static>;

/// Helper to build a `LiveTextCallback` that dispatches an action to view `V`.
pub(in crate::chrome::vault) fn view_text_callback<V, A>(
    cx: &Context<V>,
    on_action: impl Fn(&mut V, A, &mut Window, &mut Context<V>) + Clone + 'static,
    build_action: impl Fn(String) -> A + 'static,
) -> LiveTextCallback
where
    V: 'static,
    A: 'static,
{
    let weak = cx.entity().downgrade();
    Rc::new(move |val: String, window: &mut Window, cx: &mut App| {
        if let Some(view) = weak.upgrade() {
            let action = build_action(val);
            let cb = on_action.clone();
            view.update(cx, |v, cx| cb(v, action, window, cx));
        }
    })
}

/// Real editable single-line `NcInput` backed by `UiInputRegistry`, with optional
/// once-attached `InputEvent::Change` and `InputEvent::PressEnter` callbacks.
#[derive(IntoElement)]
pub(in crate::chrome::vault) struct VaultLiveInput {
    pub(super) key: SharedString,
    pub(super) initial: SharedString,
    pub(super) placeholder: SharedString,
    pub(super) tokens: UiTokens,
    pub(super) size: NcInputSize,
    pub(super) leading_icon: Option<IconName>,
    pub(super) trailing: Option<AnyElement>,
    typography: Option<(f32, f32)>,
    pub(super) monospace: bool,
    pub(super) disabled: bool,
    pub(super) error: bool,
    borderless: bool,
    pub(super) cleanable: bool,
    pub(super) masked: bool,
    pub(super) mask_toggle: bool,
    pub(super) on_change: Option<LiveTextCallback>,
    pub(super) on_submit: Option<LiveTextCallback>,
}

#[allow(dead_code)]
impl VaultLiveInput {
    pub(in crate::chrome::vault) fn new(
        key: impl Into<SharedString>,
        initial: impl Into<SharedString>,
        placeholder: impl Into<SharedString>,
        tokens: &UiTokens,
    ) -> Self {
        Self {
            key: key.into(),
            initial: initial.into(),
            placeholder: placeholder.into(),
            tokens: *tokens,
            size: NcInputSize::Sm,
            leading_icon: None,
            trailing: None,
            typography: None,
            monospace: false,
            disabled: false,
            error: false,
            borderless: false,
            cleanable: false,
            masked: false,
            mask_toggle: false,
            on_change: None,
            on_submit: None,
        }
    }

    pub(in crate::chrome::vault) fn size(mut self, size: NcInputSize) -> Self {
        self.size = size;
        self
    }

    pub(in crate::chrome::vault) fn leading_icon(mut self, icon: IconName) -> Self {
        self.leading_icon = Some(icon);
        self
    }

    pub(in crate::chrome::vault) fn trailing(mut self, el: impl IntoElement) -> Self {
        self.trailing = Some(el.into_any_element());
        self
    }

    pub(in crate::chrome::vault) fn typography(mut self, font_px: f32, inset_px: f32) -> Self {
        self.typography = Some((font_px, inset_px));
        self
    }

    pub(in crate::chrome::vault) fn monospace(mut self, monospace: bool) -> Self {
        self.monospace = monospace;
        self
    }

    pub(in crate::chrome::vault) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub(in crate::chrome::vault) fn error(mut self, error: bool) -> Self {
        self.error = error;
        self
    }

    pub(in crate::chrome::vault) fn borderless(mut self) -> Self {
        self.borderless = true;
        self
    }

    pub(in crate::chrome::vault) fn cleanable(mut self, cleanable: bool) -> Self {
        self.cleanable = cleanable;
        self
    }

    pub(in crate::chrome::vault) fn masked(mut self, masked: bool) -> Self {
        self.masked = masked;
        self
    }

    pub(in crate::chrome::vault) fn mask_toggle(mut self, mask_toggle: bool) -> Self {
        self.mask_toggle = mask_toggle;
        self
    }

    pub(in crate::chrome::vault) fn on_change(mut self, cb: LiveTextCallback) -> Self {
        self.on_change = Some(cb);
        self
    }

    pub(in crate::chrome::vault) fn on_submit(mut self, cb: LiveTextCallback) -> Self {
        self.on_submit = Some(cb);
        self
    }
}

impl RenderOnce for VaultLiveInput {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let input_owner = window.window_handle().window_id();
        let existed = UiInputRegistry::contains(input_owner, &self.key, cx);
        let state = if self.masked {
            UiInputRegistry::ensure_masked(&self.key, &self.initial, &self.placeholder, window, cx)
        } else {
            UiInputRegistry::ensure(&self.key, &self.initial, &self.placeholder, window, cx)
        };
        if state.read(cx).presentation().placeholder() != &self.placeholder {
            state.update(cx, |input, cx| input.set_placeholder(self.placeholder, window, cx));
        }

        if !existed && (self.on_change.is_some() || self.on_submit.is_some()) {
            let wh = window.window_handle();
            let on_change = self.on_change;
            let on_submit = self.on_submit;
            cx.subscribe(&state, move |entity, event: &InputEvent, cx| match event {
                InputEvent::Change => {
                    if let Some(cb) = on_change.clone() {
                        let val = entity.read(cx).value().to_string();
                        cx.defer(move |cx| {
                            let _ = wh.update(cx, |_, window, cx| {
                                cb(val, window, cx);
                            });
                        });
                    }
                }
                InputEvent::PressEnter { shift: false, .. } => {
                    if let Some(cb) = on_submit.clone() {
                        let val = entity.read(cx).value().to_string();
                        cx.defer(move |cx| {
                            let _ = wh.update(cx, |_, window, cx| {
                                cb(val, window, cx);
                            });
                        });
                    }
                }
                _ => {}
            })
            .detach();
        }

        let mut input = NcInput::new(&state, &self.tokens)
            .size(self.size)
            .monospace(self.monospace)
            .disabled(self.disabled)
            .error(self.error)
            .borderless(self.borderless)
            .cleanable(self.cleanable)
            .mask_toggle(self.mask_toggle);

        if let Some((font, inset)) = self.typography {
            input = input.font_size(px(font)).padding_x(px(inset));
        }
        if let Some(icon) = self.leading_icon {
            input = input.leading_icon(icon);
        }
        if let Some(trailing) = self.trailing {
            input = input.trailing(trailing);
        }
        input
    }
}


#[cfg(test)]
#[::core::prelude::v1::test]
fn notes_reading_image_cache_matches_content_and_evicts_old_pages() {
    let mut cache = ReadingImages::default();
    assert!(cache.get("short").is_none());
    let source = |i| format!("Page {i}\n\n![demo](data:image/png;base64,{})", "a".repeat(35_000));
    for i in 0..4 {
        assert_eq!(cache.get(&source(i)).unwrap().source(), source(i));
    }
    assert_eq!(cache.0.len(), 3);
    assert_eq!(cache.0.back().unwrap().source(), source(1));
    assert_eq!(cache.get(&source(2)).unwrap().source(), source(2));
    assert_eq!(cache.0.len(), 3);
    assert_eq!(cache.0.front().unwrap().source(), source(2));
}
