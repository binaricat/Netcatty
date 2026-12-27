use super::*;

/// Map `app`'s resolved `NetcattyTokens` 1:1 into `netcatty_ui::UiTokens`.
#[allow(dead_code)]
pub fn to_ui_tokens(t: &NetcattyTokens) -> UiTokens {
    UiTokens {
        plugin_security_contrast: t.plugin_security_contrast(),
        is_dark: t.resolved_mode == ResolvedThemeMode::Dark,
        background: t.background,
        foreground: t.foreground,
        card: t.card,
        card_foreground: t.card_foreground,
        popover: t.popover,
        popover_foreground: t.popover_foreground,
        primary: t.primary,
        primary_foreground: t.primary_foreground,
        secondary: t.secondary,
        secondary_foreground: t.secondary_foreground,
        muted: t.muted,
        muted_foreground: t.muted_foreground,
        accent: t.accent,
        accent_foreground: t.accent_foreground,
        destructive: t.destructive,
        destructive_foreground: t.destructive_foreground,
        border: t.border,
        input: t.input,
        ring: t.ring,
    }
}

// ---------------------------------------------------------------------------
// Global Input Registry (Single-Line InputState + Multi-Line TextareaState + EditorState)
// ---------------------------------------------------------------------------

/// Window-local registry of lazily-created `InputState` (single-line), `TextareaState`
/// (true multi-line preserving `\n`), and `EditorState` (Monaco-grade code editor)
/// handles keyed by stable hierarchical string keys within each window.
///
/// Every registered input subscribes to `InputEvent::Change` and triggers
/// `cx.refresh_windows()`, so live search boxes and dynamic forms that read
/// [`UiInputRegistry::value`] during render update immediately on every keystroke.
#[derive(Default)]
pub struct UiInputRegistry {
    pub(super) inputs: HashMap<String, Entity<InputState>>,
    pub(super) textareas: HashMap<String, Entity<TextareaState>>,
    pub(super) editors: HashMap<String, Entity<EditorState>>,
    pub(super) subscriptions: HashMap<String, Subscription>,
}

/// Number inputs in the original forms commit the decimal integer prefix of a valid number.
/// The settings page maps empty and zero to its minimum; the host form retains invalid edits.
pub(crate) fn bounded_integer_edit(
    raw: &str,
    previous: u32,
    range: &std::ops::RangeInclusive<u32>,
    empty_to_min: bool,
) -> u32 {
    let minimum = *range.start();
    let parsed = raw
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
        .and_then(|_| {
            let integer = raw.split(['.', 'e', 'E']).next()?;
            integer.parse::<i64>().ok()
        });
    let value = match parsed {
        Some(0) | None if empty_to_min => Some(minimum),
        Some(n) => u32::try_from(n).ok(),
        None => None,
    };
    value.filter(|n| range.contains(n)).unwrap_or(previous)
}

/// Shared text field for bounded SSH timing values, with browser-style arrow stepping.
pub(crate) fn bounded_integer_control(
    id: &'static str,
    input: &Entity<InputState>,
    range: std::ops::RangeInclusive<u32>,
    label: &'static str,
    width: f32,
    size: NcInputSize,
    tokens: &UiTokens,
) -> Stateful<Div> {
    let field = input.clone();
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .w(px(width))
        .capture_key_down(move |event: &KeyDownEvent, window, cx| {
            if !field.focus_handle(cx).is_focused(window) {
                return;
            }
            let Some(value) = field.read(cx).value().parse::<u32>().ok() else {
                return;
            };
            let next = match event.keystroke.key.as_str() {
                "up" => value.saturating_add(1),
                "down" => value.saturating_sub(1),
                _ => return,
            }
            .clamp(*range.start(), *range.end());
            if next != value {
                field.update(cx, |f, cx| {
                    f.set_value(next.to_string(), window, cx);
                    cx.emit(InputEvent::Change);
                });
            }
            window.prevent_default();
            cx.stop_propagation();
        })
        .child(NcInput::new(input, tokens).size(size).aria_label(label))
}

impl UiInputRegistry {
    /// Move only this form's entities and subscriptions between the visible and
    /// parked surface. Other registered controls remain available to their owners.
    pub(crate) fn exchange_host_form(parked: &mut Self, owner: gpui_kit::WindowId, cx: &mut App) {
        fn exchange<T>(live: &mut HashMap<String, T>, parked: &mut HashMap<String, T>) {
            let is_form_key = |key: &String| ["host-aside.", "serial-aside.", "host-authenticator-draft."]
                .iter().any(|prefix| key.starts_with(prefix));
            let keys: Vec<_> = live.keys().filter(|key| is_form_key(key)).cloned().collect();
            let mut outgoing = HashMap::new();
            for key in keys {
                if let Some(value) = live.remove(&key) { outgoing.insert(key, value); }
            }
            live.extend(std::mem::replace(parked, outgoing));
        }
        Self::init(cx);
        let live = WindowState::<Self>::get_mut(owner, cx);
        exchange(&mut live.inputs, &mut parked.inputs);
        exchange(&mut live.textareas, &mut parked.textareas);
        exchange(&mut live.editors, &mut parked.editors);
        exchange(&mut live.subscriptions, &mut parked.subscriptions);
    }
    /// Register an empty `UiInputRegistry` global on `cx`. Safe to call multiple times.
    pub fn init(cx: &mut App) {
        WindowState::<Self>::init(cx);
    }

    pub(super) fn ensure_with(
        key: &str,
        initial: &str,
        placeholder: &str,
        masked: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<InputState> {
        let input_owner = window.window_handle().window_id();
        Self::init(cx);
        if let Some(existing) = WindowState::<Self>::get_mut(input_owner, cx).inputs.get(key).cloned() {
            return existing;
        }
        let placeholder_owned = placeholder.to_string();
        let initial_owned = initial.to_string();
        let entity = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder(placeholder_owned);
            if masked {
                state = state.masked(true);
            }
            if !initial_owned.is_empty() {
                state.set_value(initial_owned, window, cx);
            }
            state
        });
        let subscription = cx.subscribe(&entity, |_entity, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.refresh_windows();
            }
        });
        let registry = WindowState::<Self>::get_mut(input_owner, cx);
        registry.inputs.insert(key.to_string(), entity.clone());
        registry.subscriptions.insert(key.to_string(), subscription);
        entity
    }

    /// Return the existing single-line `Entity<InputState>` for `key`, or create one
    /// seeded with `initial` and `placeholder`.
    pub fn ensure(
        key: &str,
        initial: &str,
        placeholder: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<InputState> {
        Self::ensure_with(key, initial, placeholder, false, window, cx)
    }

    /// Keep a controlled numeric field on its last accepted value, including after Select All + Delete.
    pub fn ensure_bounded_integer(
        key: &str,
        initial: &str,
        range: std::ops::RangeInclusive<u32>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<InputState> {
        let input_owner = window.window_handle().window_id();
        let input = Self::ensure(key, initial, "", window, cx);
        let subscription_key = format!("{key}.integer");
        if !WindowState::<Self>::get_mut(input_owner, cx)
            .subscriptions
            .contains_key(&subscription_key)
        {
            let mut last = initial.parse().unwrap_or(*range.start());
            let sub = window.subscribe(&input, cx, move |input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    let raw = input.read(cx).value().to_string();
                    last = bounded_integer_edit(&raw, last, &range, false);
                    let accepted = last.to_string();
                    if raw != accepted {
                        input.update(cx, |field, cx| field.set_value(accepted, window, cx));
                    }
                }
            });
            WindowState::<Self>::get_mut(input_owner, cx)
                .subscriptions
                .insert(subscription_key, sub);
        }
        input
    }

    /// Return the existing masked single-line `Entity<InputState>` for `key`, or create one.
    pub fn ensure_masked(
        key: &str,
        initial: &str,
        placeholder: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<InputState> {
        Self::ensure_with(key, initial, placeholder, true, window, cx)
    }

    /// Observe user edits for a registered control for as long as its form keeps the input.
    pub(crate) fn on_input_change(
        key: &str,
        window: &mut Window,
        cx: &mut App,
        mut on_change: impl FnMut(&Entity<InputState>, &mut App) + 'static,
    ) {
        let owner = window.window_handle().window_id();
        let Some(input) = Self::input(owner, key, cx) else { return; };
        let subscription = window.subscribe(&input, cx, move |input, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                on_change(&input, cx);
            }
        });
        WindowState::<Self>::get_mut(owner, cx).subscriptions.insert(format!("{key}.edit"), subscription);
    }

    /// Return the existing true multi-line `Entity<TextareaState>` for `key` (preserves `\n`!),
    /// or create one with soft wrap enabled and seeded with `initial` and `placeholder`.
    pub fn ensure_textarea(
        key: &str,
        initial: &str,
        placeholder: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<TextareaState> {
        let input_owner = window.window_handle().window_id();
        Self::init(cx);
        if let Some(existing) = WindowState::<Self>::get_mut(input_owner, cx).textareas.get(key).cloned() {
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
        let registry = WindowState::<Self>::get_mut(input_owner, cx);
        registry.textareas.insert(key.to_string(), entity.clone());
        registry.subscriptions.insert(key.to_string(), subscription);
        entity
    }

    /// Return the existing Monaco-grade `Entity<EditorState>` for `key` (preserves `\n`,
    /// syntax highlighting, line numbers, soft wrap, auto-close brackets, folding, search/replace),
    /// or create one seeded with `initial` and `language` (e.g. `"markdown"`, `"bash"`, `"rust"`).
    pub fn ensure_code_editor(
        key: &str,
        initial: &str,
        language: &str,
        line_number: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<EditorState> {
        let input_owner = window.window_handle().window_id();
        Self::init(cx);
        if let Some(existing) = WindowState::<Self>::get_mut(input_owner, cx).editors.get(key).cloned() {
            return existing;
        }
        let lang_owned = language.to_string();
        let initial_owned = initial.to_string();
        let entity = cx.new(|cx| {
            let mut state = EditorState::new(window, cx)
                .language(lang_owned)
                .line_number(line_number)
                .soft_wrap(true)
                .searchable(true)
                .replaceable(true)
                .auto_close(true)
                .folding(true)
                .tab_size(TabSize {
                    tab_size: 2,
                    hard_tabs: false,
                });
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
        let registry = WindowState::<Self>::get_mut(input_owner, cx);
        registry.editors.insert(key.to_string(), entity.clone());
        registry.subscriptions.insert(key.to_string(), subscription);
        entity
    }

    /// Retrieve the initialized field when a richer control uses the same editor.
    pub fn input(owner:gpui_kit::WindowId,key:&str,cx:&App)->Option<Entity<InputState>>{
        WindowState::<Self>::get(owner, cx)?.inputs.get(key).cloned()
    }

    /// Forget exact field names. A session ID may be a prefix of another open ID.
    pub(crate) fn remove_inputs(owner: gpui_kit::WindowId, keys: impl IntoIterator<Item = String>, cx: &mut App) {
        if let Some(registry) = WindowState::<Self>::get_existing_mut(owner, cx) {
            for key in keys {
                registry.inputs.remove(&key);
                registry.subscriptions.remove(&key);
            }
        }
    }

    /// Drop the inputs and observers under `prefix`; the next render seeds them from current data.
    pub fn forget_prefix(owner: gpui_kit::WindowId, prefix: &str, cx: &mut App) {
        let registry = WindowState::<Self>::get_mut(owner, cx);
        registry.inputs.retain(|key, _| !key.starts_with(prefix));
        registry.subscriptions.retain(|key, _| !key.starts_with(prefix));
    }

    /// Read the current text value of `key` from whichever state store holds it
    /// (`InputState`, `TextareaState`, or `EditorState`), preserving `\n`.
    pub fn value(owner: gpui_kit::WindowId, key: &str, cx: &App) -> String {
        let Some(registry) = WindowState::<Self>::get(owner, cx) else {
            return String::new();
        };
        if let Some(entity) = registry.inputs.get(key) {
            return entity.read(cx).value().to_string();
        }
        if let Some(entity) = registry.textareas.get(key) {
            return entity.read(cx).value().to_string();
        }
        if let Some(entity) = registry.editors.get(key) {
            return entity.read(cx).value().to_string();
        }
        String::new()
    }

    /// Whether `key` is currently registered in any state store.
    pub fn contains(owner: gpui_kit::WindowId, key: &str, cx: &App) -> bool {
        WindowState::<Self>::get(owner, cx).is_some_and(|registry| {
            registry.inputs.contains_key(key)
                || registry.textareas.contains_key(key)
                || registry.editors.contains_key(key)
        })
    }

    /// Programmatically replace the text value of `key` if it exists (preserves `\n` on
    /// `TextareaState` and `EditorState`).
    pub fn set_value(key: &str, value: &str, window: &mut Window, cx: &mut App) {
        let input_owner = window.window_handle().window_id();
        let value_owned = value.to_string();
        if let Some(entity) = WindowState::<Self>::get(input_owner, cx)
            .and_then(|registry| registry.inputs.get(key).cloned())
        {
            entity.update(cx, |state, cx| {
                state.set_value(value_owned, window, cx);
            });
            return;
        }
        if let Some(entity) = WindowState::<Self>::get(input_owner, cx)
            .and_then(|registry| registry.textareas.get(key).cloned())
        {
            entity.update(cx, |state, cx| {
                state.set_value(value_owned, window, cx);
            });
            return;
        }
        if let Some(entity) = WindowState::<Self>::get(input_owner, cx)
            .and_then(|registry| registry.editors.get(key).cloned())
        {
            entity.update(cx, |state, cx| {
                state.set_value(value_owned, window, cx);
            });
        }
    }

    /// Toggle the password mask state on an existing single-line input `key`.
    pub fn set_masked(key: &str, masked: bool, window: &mut Window, cx: &mut App) {
        let input_owner = window.window_handle().window_id();
        let Some(entity) = WindowState::<Self>::get(input_owner, cx)
            .and_then(|registry| registry.inputs.get(key).cloned())
        else {
            return;
        };
        entity.update(cx, |state, cx| {
            state.set_masked(masked, window, cx);
        });
    }

    /// Focus an existing input / textarea / code editor `key` in `window`.
    pub fn focus(key: &str, window: &mut Window, cx: &mut App) {
        let input_owner = window.window_handle().window_id();
        if let Some(entity) = WindowState::<Self>::get(input_owner, cx)
            .and_then(|registry| registry.inputs.get(key).cloned())
        {
            entity.update(cx, |state, cx| {
                state.focus(window, cx);
            });
            return;
        }
        if let Some(entity) = WindowState::<Self>::get(input_owner, cx)
            .and_then(|registry| registry.textareas.get(key).cloned())
        {
            entity.update(cx, |state, cx| {
                state.focus(window, cx);
            });
            return;
        }
        if let Some(entity) = WindowState::<Self>::get(input_owner, cx)
            .and_then(|registry| registry.editors.get(key).cloned())
        {
            entity.update(cx, |state, cx| {
                state.focus(window, cx);
            });
        }
    }

    /// Move the editor and its change subscription together, including selection and undo history.
    pub fn move_textarea(owner: gpui_kit::WindowId, from: &str, to: &str, cx: &mut App) {
        if let Some(registry) = WindowState::<Self>::get_existing_mut(owner, cx) {
            if let Some(field) = registry.textareas.remove(from) {
                registry.textareas.insert(to.to_owned(), field);
                if let Some(subscription) = registry.subscriptions.remove(from) {
                    registry.subscriptions.insert(to.to_owned(), subscription);
                }
            }
        }
    }

    pub fn remove_textarea(owner: gpui_kit::WindowId, key: &str, cx: &mut App) {
        if let Some(registry) = WindowState::<Self>::get_existing_mut(owner, cx) {
            registry.textareas.remove(key);
            registry.subscriptions.remove(key);
        }
    }

    /// Remove every registered input/textarea/editor whose key starts with `prefix`.
    pub fn remove_prefix(owner: gpui_kit::WindowId, prefix: &str, cx: &mut App) {
        if let Some(registry) = WindowState::<Self>::get_existing_mut(owner, cx) {
            registry.inputs.retain(|k, _| !k.starts_with(prefix));
            registry.textareas.retain(|k, _| !k.starts_with(prefix));
            registry.editors.retain(|k, _| !k.starts_with(prefix));
            registry.subscriptions.retain(|k, _| !k.starts_with(prefix));
        }
    }
}

// ---------------------------------------------------------------------------
// Zero-Plumbing RenderOnce Input / True Multi-Line Textarea / Code Editor Wrappers
// ---------------------------------------------------------------------------

/// Zero-plumbing single-line `NcInput` backed by [`UiInputRegistry`].
#[derive(IntoElement)]
#[allow(dead_code)]
pub struct NcRegisteredInput {
    pub(super) key: SharedString,
    pub(super) initial: SharedString,
    pub(super) placeholder: SharedString,
    pub(super) aria_label: Option<SharedString>,
    pub(super) tokens: UiTokens,
    pub(super) size: NcInputSize,
    pub(super) leading_icon: Option<IconName>,
    pub(super) trailing: Option<AnyElement>,
    pub(super) monospace: bool,
    pub(super) disabled: bool,
    pub(super) error: bool,
    pub(super) cleanable: bool,
    pub(super) masked: bool,
    pub(super) mask_toggle: bool,
}

#[allow(dead_code)]
impl NcRegisteredInput {
    pub fn new(
        key: impl Into<SharedString>,
        initial: impl Into<SharedString>,
        placeholder: impl Into<SharedString>,
        tokens: &UiTokens,
    ) -> Self {
        Self {
            key: key.into(),
            initial: initial.into(),
            placeholder: placeholder.into(),
            aria_label: None,
            tokens: *tokens,
            size: NcInputSize::Default,
            leading_icon: None,
            trailing: None,
            monospace: false,
            disabled: false,
            error: false,
            cleanable: false,
            masked: false,
            mask_toggle: false,
        }
    }

    pub fn size(mut self, size: NcInputSize) -> Self {
        self.size = size;
        self
    }

    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = Some(label.into());
        self
    }

    pub fn leading_icon(mut self, icon: IconName) -> Self {
        self.leading_icon = Some(icon);
        self
    }

    pub fn trailing(mut self, element: impl IntoElement) -> Self {
        self.trailing = Some(element.into_any_element());
        self
    }

    pub fn monospace(mut self, monospace: bool) -> Self {
        self.monospace = monospace;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn error(mut self, error: bool) -> Self {
        self.error = error;
        self
    }

    pub fn cleanable(mut self, cleanable: bool) -> Self {
        self.cleanable = cleanable;
        self
    }

    pub fn masked(mut self, masked: bool) -> Self {
        self.masked = masked;
        self
    }

    pub fn mask_toggle(mut self, mask_toggle: bool) -> Self {
        self.mask_toggle = mask_toggle;
        self
    }
}

