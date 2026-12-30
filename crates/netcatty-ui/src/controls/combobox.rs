use std::sync::Arc;

use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};

use super::*;

mod suggestions;

pub const COMBOBOX_INITIAL_RENDER_LIMIT: usize = 60;
pub const COMBOBOX_RENDER_LIMIT_STEP: usize = 120;
pub const COMBOBOX_EXPAND_THRESHOLD_PX: f32 = 80.0;
pub const COMBOBOX_RESET_THRESHOLD_PX: f32 = 40.0;

// Wrap the action and value together so a long translated action doesn't
// squeeze the candidate into a column only a few characters wide.
pub(super) fn create_option_text(label: &str, value: &str, t: &UiTokens) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .text_color(t.foreground)
        .child(StyledText::new(format!("{label} {value}")).with_highlights([(
            0..label.len(),
            HighlightStyle { color: Some(t.muted_foreground), ..Default::default() },
        )]))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NcComboboxOption {
    pub value: SharedString,
    pub label: SharedString,
    pub sublabel: Option<SharedString>,
    pub icon: Option<IconName>,
    pub font_family: Option<SharedString>,
}

impl NcComboboxOption {
    pub fn new(value: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            sublabel: None,
            icon: None,
            font_family: None,
        }
    }

    pub fn sublabel(mut self, sublabel: impl Into<SharedString>) -> Self {
        self.sublabel = Some(sublabel.into());
        self
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ComboboxScrollableTarget {
    pub client_height: f32,
    pub scroll_height: f32,
    pub scroll_top: f32,
}

/// Official `components/ui/combobox.tsx:34-44`: normalize DOM wheel `deltaMode` (`0=px, 1=16px, 2=280px`).
pub fn combobox_wheel_delta_to_pixels(delta_y: f32, delta_mode: u8) -> f32 {
    match delta_mode {
        1 => delta_y * 16.0,
        2 => delta_y * 280.0,
        _ => delta_y,
    }
}

/// Official `components/ui/combobox.tsx:61-70`: scroll overflowing option list; returns `false` when not overflowing.
pub fn apply_combobox_wheel_scroll(
    target: &mut ComboboxScrollableTarget,
    delta_y: f32,
    delta_mode: u8,
) -> bool {
    let max_scroll = target.scroll_height - target.client_height;
    if max_scroll <= 0.0 {
        return false;
    }
    let next = (target.scroll_top + combobox_wheel_delta_to_pixels(delta_y, delta_mode))
        .clamp(0.0, max_scroll);
    target.scroll_top = next;
    true
}

// Match String.trim() for pasted values, including BOM but excluding NEXT LINE.
fn trim_query(value: &str) -> &str {
    value.trim_matches(|ch: char| ch == '\u{feff}' || (ch.is_whitespace() && ch != '\u{85}'))
}

fn filter_combobox_option_indices(
    options: &[NcComboboxOption],
    input_value: &str,
    is_searching: bool,
) -> Vec<usize> {
    if !is_searching {
        return (0..options.len()).collect();
    }
    let q = trim_query(input_value).to_lowercase();
    if q.is_empty() {
        return (0..options.len()).collect();
    }
    options
        .iter()
        .enumerate()
        .filter_map(|(i, opt)| {
            (opt.label.to_lowercase().contains(&q)
                || opt.value.to_lowercase().contains(&q)
                || opt
                    .sublabel
                    .as_ref()
                    .is_some_and(|sub| sub.to_lowercase().contains(&q)))
            .then_some(i)
        })
        .collect()
}

/// Official `components/ui/combobox.tsx:46-59`: returns all options while `!is_searching`; once
/// searching, filters trimmed case-insensitively against `label`, `value`, and `sublabel`.
pub fn filter_combobox_options<'a>(
    options: &'a [NcComboboxOption],
    input_value: &str,
    is_searching: bool,
) -> Vec<&'a NcComboboxOption> {
    filter_combobox_option_indices(options, input_value, is_searching)
        .into_iter()
        .map(|i| &options[i])
        .collect()
}

/// Official `components/ui/combobox.tsx:72-82`: wraps arrow navigation across `0..count`; `-1` on empty list.
pub fn get_next_combobox_active_index(current: isize, count: usize, delta: isize) -> isize {
    if count == 0 {
        return -1;
    }
    let n = count as isize;
    if current < 0 {
        return if delta >= 0 { 0 } else { n - 1 };
    }
    (current + delta).rem_euclid(n)
}

/// Official `components/ui/combobox.tsx:101-102`: disabled comboboxes cannot open (`next_open == true`),
/// but closing (`next_open == false`) is always allowed.
pub const fn can_combobox_open(disabled: bool, next_open: bool) -> bool {
    !disabled || !next_open
}

/// Official `components/ui/combobox.tsx:104-114`: grows render limit by `COMBOBOX_RENDER_LIMIT_STEP` up to `total`.
pub fn combobox_next_render_limit(current: usize, total: usize) -> Option<usize> {
    if current >= total {
        return None;
    }
    Some((current + COMBOBOX_RENDER_LIMIT_STEP).min(total))
}

/// Official `components/ui/combobox.tsx:116-127`: expand when scrolled within 80px of bottom and more rows exist.
pub fn should_expand_combobox_window(
    target: &ComboboxScrollableTarget,
    rendered_count: usize,
    total_count: usize,
) -> bool {
    if total_count == 0 || rendered_count >= total_count {
        return false;
    }
    let remaining = target.scroll_height - target.scroll_top - target.client_height;
    remaining <= COMBOBOX_EXPAND_THRESHOLD_PX
}

/// Official `components/ui/combobox.tsx:129-132`: reset a slid window when scrolled near the top (`<= 40px`).
pub fn should_reset_combobox_window(target: &ComboboxScrollableTarget) -> bool {
    target.scroll_top <= COMBOBOX_RESET_THRESHOLD_PX
}

/// Official `components/ui/combobox.tsx:134-155`: slide a bounded window so `active_index` is mounted
/// without mounting the full prefix of a large option list.
pub fn combobox_window_start_for_active_index(
    active_index: isize,
    window_start: usize,
    render_limit: usize,
    total_count: usize,
) -> Option<usize> {
    if active_index < 0 || total_count == 0 || render_limit == 0 {
        return None;
    }
    let idx = active_index as usize;
    if idx >= total_count || total_count <= render_limit {
        return None;
    }
    let window_end = window_start.saturating_add(render_limit);
    if idx >= window_start && idx < window_end {
        return None;
    }
    if idx < window_start {
        Some(idx)
    } else {
        Some(idx.saturating_add(1).saturating_sub(render_limit))
    }
}

/// Official `components/ui/combobox.tsx:330-335`: show inline `+ Create` row when `allow_create` &
/// `is_searching` & trimmed input matches no existing `value` or `label`.
pub fn should_show_combobox_create_option(
    options: &[NcComboboxOption],
    input_value: &str,
    allow_create: bool,
    is_searching: bool,
) -> bool {
    if !allow_create || !is_searching {
        return false;
    }
    let lower = trim_query(input_value).to_lowercase();
    if lower.is_empty() {
        return false;
    }
    !options
        .iter()
        .any(|opt| opt.value.to_lowercase() == lower || opt.label.to_lowercase() == lower)
}

#[derive(Clone)]
struct ComboboxVirtualScroll {
    handle: UniformListScrollHandle,
    was_open: bool,
    last_input: SharedString,
}

/// A picker measures the entire field, including wrapped tags, and attaches its
/// list in window space so a scrolling card cannot crop or displace the list.
#[derive(Clone)]
pub(super) struct PickerAnchor(pub(super) Entity<Bounds<Pixels>>);

impl PickerAnchor {
    pub(super) fn new(id: &ElementId, w: &mut Window, cx: &mut App) -> Self {
        Self(w.use_keyed_state((id.clone(), "anchor-bounds"), cx, |_, _| Bounds::default()))
    }

    pub(super) fn measure(&self, open: bool) -> impl IntoElement {
        let measured = self.0.clone();
        canvas(move |b, _, cx| {
            if b != *measured.read(cx) {
                measured.update(cx, |old, cx| {
                    *old = b;
                    if open { cx.notify(); }
                });
            }
        }, |_, _, _, _| {}).absolute().inset_0()
    }

    pub(super) fn list(&self, panel: Stateful<Div>, layer: NcPortalLayer, cx: &App) -> impl IntoElement {
        let bounds = *self.0.read(cx);
        deferred(anchored().attach(bounds, Anchor::BottomLeft)
            .offset(point(px(0.), px(4.)))
            .snap_to_window_with_margin(px(4.))
            .child(panel.w(bounds.size.width).occlude()))
            .with_priority(layer.priority())
    }
}

/// Full inline editable `Combobox` (`components/ui/combobox.tsx:193-626`) with real `InputState`,
/// leading icon, clear button (`stop_propagation`), incremental render window, `+ Create` row,
/// keyboard navigation (`ArrowUp`/`ArrowDown`/`Enter`/`Escape`), and outside-click + `Escape` dismiss.
#[derive(IntoElement)]
pub struct NcCombobox {
    pub(super) id: ElementId,
    pub(super) input_state: Entity<InputState>,
    pub(super) tokens: UiTokens,
    pub(super) height:f32,
    pub(super) option_icon_badge: Option<Hsla>,
    pub(super) options: Arc<[NcComboboxOption]>,
    pub(super) selected_value: SharedString,
    pub(super) input_text: SharedString,
    pub(super) is_searching: bool,
    pub(super) open: bool,
    pub(super) disabled: bool,
    pub(super) clearable: bool,
    chevron_on_focus: bool,
    suggestion_label: Option<SharedString>,
    pub(super) allow_create: bool,
    pub(super) create_text: SharedString,
    pub(super) empty_text: SharedString,
    pub(super) leading_icon: Option<IconName>,
    pub(super) input_font_family: Option<SharedString>,
    pub(super) aria_label: Option<SharedString>,
    pub(super) active_index: isize,
    pub(super) portal_layer: NcPortalLayer,
    pub(super) on_open_change: Option<ValueHandler<bool>>,
    pub(super) on_select: Option<ValueHandler<SharedString>>,
    pub(super) on_create: Option<ValueHandler<SharedString>>,
    pub(super) on_clear: Option<ClickHandler>,
    pub(super) on_active_change: Option<ValueHandler<isize>>,
}

impl NcCombobox {
    pub fn new(
        id: impl Into<ElementId>,
        input_state: &Entity<InputState>,
        options: Vec<NcComboboxOption>,
        tokens: &UiTokens,
    ) -> Self {
        Self::new_shared(id, input_state, Arc::from(options), tokens)
    }

    /// Construct a combobox backed by a shared option slice to avoid per-frame option cloning.
    pub fn new_shared(
        id: impl Into<ElementId>,
        input_state: &Entity<InputState>,
        options: Arc<[NcComboboxOption]>,
        tokens: &UiTokens,
    ) -> Self {
        Self {
            id: id.into(),
            input_state: input_state.clone(),
            tokens: *tokens,
            height: 40.,
            option_icon_badge: None,
            options,
            selected_value: SharedString::default(),
            input_text: SharedString::default(),
            is_searching: false,
            open: false,
            disabled: false,
            clearable: true,
            chevron_on_focus: false,
            suggestion_label: None,
            allow_create: false,
            create_text: "Create".into(),
            empty_text: "No results found".into(),
            leading_icon: None,
            input_font_family: None,
            aria_label: None,
            active_index: -1,
            portal_layer: NcPortalLayer::Default,
            on_open_change: None,
            on_select: None,
            on_create: None,
            on_clear: None,
            on_active_change: None,
        }
    }

    pub fn option_icon_badge(mut self, color: Hsla) -> Self {
        self.option_icon_badge = Some(color);
        self
    }

    pub fn height(mut self,height:f32)->Self {
        self.height=height;
        self
    }

    pub fn selected(mut self, value: impl Into<SharedString>) -> Self {
        self.selected_value = value.into();
        self
    }

    pub fn input_text(mut self, text: impl Into<SharedString>) -> Self {
        self.input_text = text.into();
        self
    }

    pub fn searching(mut self, is_searching: bool) -> Self {
        self.is_searching = is_searching;
        self
    }

    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Match a native datalist field while it is idle.
    pub fn chevron_on_focus(mut self) -> Self {
        self.chevron_on_focus = true;
        self
    }

    pub fn clearable(mut self, clearable: bool) -> Self {
        self.clearable = clearable;
        self
    }

    pub fn allow_create(mut self, allow: bool) -> Self {
        self.allow_create = allow;
        self
    }

    pub fn create_text(mut self, text: impl Into<SharedString>) -> Self {
        self.create_text = text.into();
        self
    }

    pub fn empty_text(mut self, text: impl Into<SharedString>) -> Self {
        self.empty_text = text.into();
        self
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.leading_icon = Some(icon);
        self
    }

    /// Official `ComboboxProps.inputStyle` font family parity (used by font pickers).
    pub fn input_font_family(mut self, family: impl Into<SharedString>) -> Self {
        self.input_font_family = Some(family.into());
        self
    }

    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = Some(label.into());
        self
    }

    pub fn active_index(mut self, idx: isize) -> Self {
        self.active_index = idx;
        self
    }

    /// Retained for API compatibility; the open dropdown is now viewport-virtualized with
    /// `uniform_list`, so callers no longer need manual scroll-window expansion.
    pub fn scroll_window(
        self,
        _handle: &ScrollHandle,
        _update: impl Fn((usize, usize), &mut Window, &mut App) + 'static,
    ) -> Self {
        self
    }

    /// Retained for API compatibility; the open dropdown is now viewport-virtualized.
    pub fn window(self, _start: usize, _limit: usize) -> Self {
        self
    }

    pub fn in_dialog(mut self) -> Self {
        self.portal_layer = NcPortalLayer::Dialog;
        self
    }

    pub fn on_open_change(
        mut self,
        handler: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(handler));
        self
    }

    pub fn on_select(
        mut self,
        handler: impl Fn(SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }

    pub fn on_create(
        mut self,
        handler: impl Fn(SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_create = Some(Rc::new(handler));
        self
    }

    pub fn on_clear(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_clear = Some(Box::new(handler));
        self
    }

    pub fn on_active_change(
        mut self,
        handler: impl Fn(isize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_active_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for NcCombobox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        let is_open = self.open && !self.disabled;

        let scroll_state = window.use_keyed_state(
            (self.id.clone(), "uniform-scroll"),
            cx,
            |_, _| ComboboxVirtualScroll {
                handle: UniformListScrollHandle::new(),
                was_open: false,
                last_input: SharedString::default(),
            },
        );
        if self.disabled && self.open && scroll_state.read(cx).was_open {
            if let Some(close) = self.on_open_change.clone() {
                window.defer(cx, move |w, cx| close(false, w, cx));
            }
        }
        let uniform_scroll = {
            let (needs_reset, state_changed) = {
                let st = scroll_state.read(cx);
                let reset = (!st.was_open && is_open && self.active_index < 0)
                    || (is_open && self.is_searching && st.last_input != self.input_text);
                let changed = st.was_open != is_open || (is_open && st.last_input != self.input_text);
                (reset, changed)
            };
            if state_changed {
                let next_input = if is_open { self.input_text.clone() } else { SharedString::default() };
                scroll_state.update(cx, |st, _| {
                    if needs_reset {
                        st.handle.scroll_to_item(0, ScrollStrategy::Top);
                    }
                    st.was_open = is_open;
                    st.last_input = next_input;
                });
            }
            scroll_state.read(cx).handle.clone()
        };

        // Short-circuit filtering & option indexing completely when closed.
        let (filtered_indices, show_create): (Arc<[usize]>, bool) = if is_open {
            let indices = filter_combobox_option_indices(
                &self.options,
                &self.input_text,
                self.is_searching,
            );
            let create = should_show_combobox_create_option(
                &self.options,
                &self.input_text,
                self.allow_create,
                self.is_searching,
            );
            (Arc::from(indices), create)
        } else {
            (Arc::from([]), false)
        };
        let selectable_count = filtered_indices.len() + usize::from(show_create);

        let on_open_change = self.on_open_change;
        let on_select = self.on_select;
        let on_create = self.on_create;
        let on_active_change = self.on_active_change;

        let input = Input::new(&self.input_state)
            .appearance(false)
            .p_0().h_full().text_size(px(14.))
            .disabled(self.disabled);

        let show_clear = self.clearable && !self.disabled && !self.input_text.is_empty();
        // Electron's focus-within ring also covers a closed field reached by Tab or autofocus.
        let focused = gpui_kit::Focusable::focus_handle(self.input_state.read(cx), cx).is_focused(window);
        let picker_anchor = PickerAnchor::new(&self.id, window, cx);
        let mut trigger = div()
            .id((self.id.clone(), "trigger"))
            .role(Role::ComboBox)
            .aria_expanded(is_open)
            .aria_value(self.input_text.clone())
            .when_some(self.aria_label.clone(), |el, label| el.aria_label(label))
            .debug_selector({
                let id = self.id.clone();
                move || format!("{id}-trigger")
            })
            .relative()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w_full()
            .h(px(self.height))
            .px(px(12.0))
            .rounded(px(RADIUS_MD))
            .border_1()
            .border_color(if is_open || focused { t.ring } else { t.input })
            .bg(t.background)
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .text_size(px(14.0))
            .text_color(t.foreground)
            .when(self.disabled, |this| this.opacity(0.5).cursor_default())
            .when(!self.disabled, |this| {
                this.hover(move |s| s.bg(t.secondary.alpha(0.5)))
            })
            .when_some(self.leading_icon, |this, icon| {
                this.child(
                    Icon::new(icon)
                        .size(px(14.0))
                        .text_color(t.muted_foreground),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when_some(self.input_font_family, |el, fam| el.font_family(fam))
                    .child(input),
            )
            .when(show_clear, |this| {
                let mut clear_btn = div()
                    .id((self.id.clone(), "clear"))
                    .debug_selector({let id=self.id.clone(); move||format!("{id}-clear")})
                    .w(px(20.0))
                    .h(px(20.0))
                    .rounded(px(4.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_color(t.muted_foreground)
                    .hover(move |s| s.bg(t.muted).text_color(t.foreground))
                    .child(Icon::new(IconName::X).size(px(14.0)));
                if let Some(on_clear) = self.on_clear {
                    let field = self.input_state.clone();
                    clear_btn = clear_btn.on_click(move |ev, window, cx| {
                        cx.stop_propagation();
                        field.read(cx).focus_handle(cx).focus(window, cx);
                        on_clear(ev, window, cx);
                    });
                }
                this.child(clear_btn)
            })
            .when(!self.chevron_on_focus || focused || is_open, |el| el.child({
                let mut chev = div()
                    .id((self.id.clone(), "chevron"))
                    .debug_selector({
                        let id = self.id.clone();
                        move || format!("{id}-chevron")
                    })
                    .size(px(if self.suggestion_label.is_some() { 24. } else { 20. }))
                    .when_some(self.suggestion_label.clone(), suggestions::label_chevron)
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(!self.disabled, |this| this.cursor_pointer())
                    .child(
                        Icon::new(IconName::ChevronDown)
                            .size(px(14.0))
                            .text_color(t.muted_foreground.alpha(0.60)),
                    );
                if let Some(cb) = on_open_change.clone() {
                    let disabled = self.disabled;
                    chev = chev.on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        let next = !is_open;
                        if can_combobox_open(disabled, next) {
                            cb(next, window, cx);
                        }
                    });
                }
                chev
            }));

        if !self.disabled {
            if let Some(open) = on_open_change.clone() {
                trigger = trigger.on_click(move |_, win, cx| open(!is_open, win, cx));
            }
        }

        if !self.disabled {
            let open_cb = on_open_change.clone();
            let select_cb = on_select.clone();
            let create_cb = on_create.clone();
            let active_cb = on_active_change.clone();
            let active_idx = self.active_index;
            let trimmed_input = SharedString::from(trim_query(&self.input_text).to_string());
            let disabled = self.disabled;
            let field = self.input_state.clone();
            let key_options = self.options.clone();
            let key_filtered = filtered_indices.clone();
            let key_scroll = uniform_scroll.clone();
            let allow_create = self.allow_create;
            let is_searching = self.is_searching;
            let raw_input = self.input_text.clone();
            trigger = trigger.capture_key_down(move |ev, window, cx| {
                if field.read(cx).is_composing() {
                    return;
                }
                match ev.keystroke.key.as_str() {
                    "down" | "up" => {
                        cx.stop_propagation();
                        let delta = if ev.keystroke.key == "down" { 1 } else { -1 };
                        let (count, create_visible) = if is_open {
                            (selectable_count, show_create)
                        } else {
                            if can_combobox_open(disabled, true) {
                                if let Some(cb) = &open_cb {
                                    cb(true, window, cx);
                                }
                            }
                            let filtered_len =
                                filter_combobox_options(&key_options, &raw_input, is_searching)
                                    .len();
                            let create = should_show_combobox_create_option(
                                &key_options,
                                &raw_input,
                                allow_create,
                                is_searching,
                            );
                            (filtered_len + usize::from(create), create)
                        };
                        let next = get_next_combobox_active_index(active_idx, count, delta);
                        if next >= 0 {
                            let target = (next as usize).saturating_sub(usize::from(create_visible));
                            key_scroll.scroll_to_item(target, ScrollStrategy::Nearest);
                        }
                        if let Some(cb) = &active_cb {
                            cb(next, window, cx);
                        }
                    }
                    "enter" => {
                        if !is_open {
                            return;
                        }
                        cx.stop_propagation();
                        let create = show_create && active_idx <= 0;
                        let option = if active_idx >= 0 {
                            let display_index = active_idx as usize;
                            display_index
                                .checked_sub(usize::from(show_create))
                                .and_then(|i| key_filtered.get(i))
                                .and_then(|&opt_idx| key_options.get(opt_idx))
                                .map(|opt| opt.value.clone())
                        } else if key_filtered.len() == 1 {
                            key_options.get(key_filtered[0]).map(|opt| opt.value.clone())
                        } else {
                            None
                        };
                        if create {
                            if let Some(cb) = &create_cb {
                                cb(trimmed_input.clone(), window, cx);
                            }
                        } else if let (Some(value), Some(cb)) = (option, &select_cb) {
                            cb(value, window, cx);
                        } else {
                            return;
                        }
                        if let Some(cb) = &open_cb {
                            cb(false, window, cx);
                        }
                    }
                    "escape" => {
                        if is_open {
                            cx.stop_propagation();
                            if let Some(cb) = &open_cb {
                                cb(false, window, cx);
                            }
                        }
                    }
                    _ => {}
                }
            });
        }

        let popover = is_open.then(|| {
            let mut list_panel = div()
                .id((self.id.clone(), "popover"))
                .role(Role::ListBox)
                .when_some(self.aria_label.clone(), |el, label| el.aria_label(label))
                .debug_selector({
                    let id = self.id.clone();
                    move || format!("{id}-list")
                })
                .max_h(px(280.0))
                .p(px(4.0))
                .rounded(px(RADIUS_MD))
                .border_1()
                .border_color(t.border.alpha(0.60))
                .bg(t.popover)
                .text_color(t.popover_foreground)
                .shadow(t.shadow_md())
                .flex()
                .flex_col()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());

            if filtered_indices.is_empty() && !show_create {
                list_panel = list_panel.child(
                    div()
                        .w_full()
                        .py(px(16.0))
                        .px(px(8.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(13.0))
                        .text_color(t.muted_foreground)
                        .child(self.empty_text),
                );
            } else {
                if show_create {
                    let is_active = self.active_index == 0;
                    let candidate = SharedString::from(trim_query(&self.input_text).to_string());
                    let create_cb = on_create.clone();
                    let hover_cb = on_active_change.clone();
                    let open_cb = on_open_change.clone();
                    list_panel = list_panel.child(
                        div()
                            .id((self.id.clone(), "create-opt"))
                            .role(Role::ListBoxOption)
                            .aria_label(format!("{} {}", self.create_text, candidate))
                            .aria_selected(false)
                            .aria_position_in_set(1).aria_size_of_set(selectable_count)
                            .when(is_active, |el| el.aria_active_descendant())
                            .debug_selector({
                                let id = self.id.clone();
                                move || format!("{id}-create")
                            })
                            .w_full()
                            .flex_shrink_0()
                            .px(px(12.0))
                            .py(px(10.0))
                            .rounded(px(RADIUS_MD))
                            .cursor_pointer()
                            .when(is_active, |this| this.bg(t.list_item_active_bg()))
                            .hover(move |s| s.bg(t.list_item_hover_bg()))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .text_size(px(13.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.primary)
                            .on_hover(move |entered, w, cx| {
                                if *entered {
                                    if let Some(cb) = &hover_cb {
                                        cb(0, w, cx);
                                    }
                                }
                            })
                            .child(Icon::new(IconName::Plus).size(px(16.0)))
                            // Leave room for matching options in the 280px popover.
                            .child(create_option_text(&self.create_text, &candidate, &t)
                                .id((self.id.clone(), "create-text"))
                                .max_h(px(160.))
                                .overflow_y_scroll())
                            .on_click(move |_, window, cx| {
                                cx.stop_propagation();
                                if let Some(cb) = &create_cb {
                                    cb(candidate.clone(), window, cx);
                                }
                                if let Some(cb) = &open_cb {
                                    cb(false, window, cx);
                                }
                            }),
                    );
                    if !filtered_indices.is_empty() {
                        list_panel = list_panel.child(
                            div()
                                .w_full()
                                .flex_shrink_0()
                                .h(px(1.0))
                                .my(px(4.0))
                                .bg(t.border.alpha(0.60)),
                        );
                    }
                }

                if !filtered_indices.is_empty() {
                    let has_sublabel = filtered_indices.iter().any(|&i| self.options[i].sublabel.is_some());
                    let has_badge = self.option_icon_badge.is_some()
                        && filtered_indices.iter().any(|&i| self.options[i].icon.is_some());
                    let row_height = if self.suggestion_label.is_some() { 56.0 } else if has_sublabel || has_badge { 52.0 } else { 40.0 };
                    let max_list_h = if show_create { 222.0 } else { 272.0 };
                    let total_h = (filtered_indices.len() as f32) * row_height;
                    let list_h = total_h.min(max_list_h);
                    let overflows = total_h > max_list_h;

                    let (options, indices, combo_id) = (self.options.clone(), filtered_indices.clone(), self.id.clone());
                    let (selected_value, active_index, option_icon_badge) =
                        (self.selected_value.clone(), self.active_index, self.option_icon_badge);
                    let (sel_cb_base, open_cb_base, hover_cb_base) =
                        (on_select.clone(), on_open_change.clone(), on_active_change.clone());

                    let suggestion = self.suggestion_label.is_some();
                    let vlist = uniform_list((self.id.clone(), "virtual-options"), indices.len(), move |range, _, _| {
                        range
                            .map(|idx| {
                                let opt = &options[indices[idx]];
                                let abs_idx = idx as isize;
                                let display_idx = abs_idx + isize::from(show_create);
                                let is_selected = selected_value == opt.value;
                                let is_active = active_index == display_idx;
                                let val = opt.value.clone();
                                let (hover_cb, sel_cb, open_cb) = (hover_cb_base.clone(), sel_cb_base.clone(), open_cb_base.clone());
                                let id = combo_id.clone();
                                div()
                                    .id((combo_id.clone(), SharedString::from(format!("opt-{abs_idx}"))))
                                    .role(Role::ListBoxOption)
                                    .aria_label(opt.label.clone())
                                    .when_some(opt.sublabel.clone(), |el, sub| el.aria_description(sub))
                                    .aria_selected(is_selected)
                                    .aria_position_in_set(display_idx as usize + 1)
                                    .aria_size_of_set(selectable_count)
                                    .when(is_active, |el| el.aria_active_descendant())
                                    .debug_selector(move || format!("{id}-opt-{abs_idx}"))
                                    .w_full().h(px(row_height)).px(px(12.0)).rounded(px(RADIUS_MD))
                                    .cursor_pointer().flex().flex_row().items_center().gap(px(12.0)).text_size(px(13.5))
                                    .on_hover(move |entered, w, cx| {
                                        if *entered { if let Some(cb) = &hover_cb { cb(display_idx, w, cx); } }
                                    })
                                    .when(is_selected, |this| this.bg(t.list_item_active_bg()))
                                    .when(is_active && !is_selected, |this| this.bg(t.list_item_hover_bg()))
                                    .hover(move |s| s.bg(t.list_item_hover_bg()))
                                    .when_some(opt.icon, |this, ic| {
                                        if let Some(color) = option_icon_badge {
                                            this.child(
                                                div().size(px(32.)).flex_shrink_0().rounded(px(6.))
                                                    .bg(color.alpha(0.15)).flex().items_center().justify_center()
                                                    .child(Icon::new(ic).size(px(16.)).text_color(color)),
                                            )
                                        } else {
                                            this.child(Icon::new(ic).size(px(14.)).text_color(t.muted_foreground))
                                        }
                                    })
                                    .child(
                                        div().flex_1().min_w_0().flex().flex_col()
                                            .child(
                                                div().text_color(t.popover_foreground).text_size(px(14.))
                                                    .font_weight(FontWeight::MEDIUM).truncate()
                                                    .when_some(opt.font_family.clone(), |el, family| el.font_family(family))
                                                    .child(opt.label.clone()),
                                            )
                                            .when_some(opt.sublabel.clone(), |this, sub| {
                                                this.child(
                                                    div().text_size(px(if suggestion { 12. } else { 11.5 })).text_color(t.muted_foreground).truncate().child(sub),
                                                )
                                            }),
                                    )
                                    .when(is_selected, |this| {
                                        this.child(Icon::new(IconName::Check).size(px(15.0)).text_color(t.primary))
                                    })
                                    .map(|row| suggestions::bind_option(row, suggestion, val, sel_cb, open_cb))
                            })
                            .collect()
                    })
                    .track_scroll(&uniform_scroll)
                    .w_full()
                    .h(px(list_h));

                    if overflows {
                        let (thumb_bg, thumb_hover) = (t.muted_foreground.alpha(0.35), t.muted_foreground.alpha(0.55));
                        list_panel = list_panel.child(
                            div().relative().w_full().h(px(list_h)).child(vlist).child(
                                Scrollbar::vertical(&uniform_scroll)
                                    .mode(ScrollbarMode::Always)
                                    .styles(move |styles| {
                                        styles
                                            .track(|s| s.bg(Hsla::transparent_black()))
                                            .thumb(move |s| s.bg(thumb_bg).width(px(4.)))
                                            .thumb_hover(move |s| s.bg(thumb_hover))
                                            .thumb_active(move |s| s.bg(thumb_hover))
                                    }),
                            ),
                        );
                    } else {
                        list_panel = list_panel.child(vlist);
                    }
                }
            }

            if let Some(close_cb) = on_open_change.clone() {
                let close_esc = close_cb.clone();
                let bounds = picker_anchor.0.clone();
                list_panel = list_panel
                    .on_mouse_down_out(move |event, window, cx| {
                        if !bounds.read(cx).contains(&event.position) {
                            close_cb(false, window, cx);
                        }
                    })
                    .on_key_down(move |ev, window, cx| {
                        if ev.keystroke.key == "escape" {
                            cx.stop_propagation();
                            close_esc(false, window, cx);
                        }
                    });
            }

            picker_anchor.list(list_panel, self.portal_layer, cx)
        });

        div()
            .relative()
            .w_full()
            .child(picker_anchor.measure(is_open))
            .child(trigger)
            .when_some(popover, |this, pop| this.child(pop))
    }
}
