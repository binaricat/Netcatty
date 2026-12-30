use super::*;
use gpui_kit::assets::IconName;
use gpui_kit::base::input::{InputBaseState, InputEditorStyle, InputModeKind};
use gpui_kit::component::Icon;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use netcatty_forms::{NcInput, NcInputSize, NcMultilineTextarea};
use std::cell::Cell;

mod checkbox;
#[cfg(test)]
mod checkbox_tests;
mod controlled_edit;
#[cfg(test)]
mod history_tests;
mod length;
#[cfg(test)]
mod search_tests;
mod select_menu;
#[cfg(test)]
mod select_tests;
mod selection;

struct Field<T: 'static> {
    input: Entity<T>,
    edits: Rc<length::Edits>,
    selection: Option<Rc<selection::Binding>>,
    _subscription: Subscription,
}

// The component installs its palette during layout. The native text element
// reads the placeholder ink later, during prepaint. Interpose only between
// those two steps, keeping its own caret, hit testing, IME and accessibility.
struct FieldElement<M: InputModeKind> {
    field: AnyElement,
    input: Entity<InputBaseState<M>>,
    ink: Option<Hsla>,
    limit: Option<usize>,
}

impl<M: InputModeKind> Element for FieldElement<M> {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        w: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        use gpui_kit::component::ActiveTheme as _;
        let id = self.field.request_layout(w, cx);
        if let Some(ink) = self.ink.filter(|_| self.input.read(cx).text().len() == 0) {
            // These fields are plain inputs, never code editors. Retain the
            // component's other control colors even for transparent hints.
            let theme = cx.theme();
            let style = InputEditorStyle {
                foreground: theme.foreground,
                muted_foreground: ink,
                background: theme.input_background(),
                border: theme.border,
                selection: theme.selection,
                caret: theme.caret,
                ..Default::default()
            };
            self.input
                .update(cx, |state, _| state.set_editor_style(style));
        }
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        self.field.prepaint(w, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        length::capture_edit_actions(&self.input, self.limit, w, cx);
        self.field.paint(w, cx);
        length::install_filter(&self.input, self.limit, w, cx);
    }
}

// A removed input never renders again to unregister itself. The window
// holds a strong reference until focused_input checks for a stale entry.
// Only blur the disappearing field, never the control that replaced it.
fn release_field<T: Focusable + 'static>(field: &mut Field<T>, window: &mut Window, cx: &mut App) {
    crate::ui_bridge::release_removed_input(Focusable::focus_handle(field.input.read(cx),cx),window,cx);
}

pub(super) fn field(
    mut frame: Div,
    order: &interaction::Order,
    node: &Node,
    key: SharedString,
    send: SendEvent,
    t: &UiTokens,
    ack: u64,
    sharp: bool,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let p = &node.props;
    let value = string(p, "value");
    let placeholder = string(p, "placeholder");
    let hint = p["placeholderRgba"]
        .as_u64()
        .filter(|_| !placeholder.is_empty())
        .and_then(|n| u32::try_from(n).ok())
        .map(|n| Hsla::from(rgba(n)));
    let limit = p["maxLength"].as_u64().map(|v| v as usize);
    let read_only = p["readOnly"] == true;
    let disabled = p["disabled"] == true || (!read_only && !listens(node, "change"));
    let submit = listens(node, "submit");
    let multiline = node.kind == "Textarea";
    let accessible = p["layout"]["ariaLabel"].as_str();
    // Explicit CSS boxes draw their own background, padding and border.
    let framed = p["layout"]["radiusPx"].is_number() || p["layout"]["backgroundRgba"].is_number();
    let custom_radius = if sharp {
        Some(layout::effective_radius(p, true, 0.0))
    } else {
        layout::resolve_radius(p)
    };
    let masked = node.kind == "Input" && p["type"] == "password";
    let search = node.kind == "Input" && p["type"] == "search" && !disabled && !read_only;
    // Keep a pending edit or a preedit across ordinary rerenders. An
    // acknowledged external reset or a change in secrecy starts fresh.
    macro_rules! bind {
        ($ty:ty, $init:expr) => {{
            let dispatch = send.clone();
            let binding=window.use_keyed_state(key.clone(),cx,|window,cx| {
                let input=cx.new(|cx| $init(<$ty>::new(window,cx)).placeholder(placeholder.to_owned()).default_value(value.to_owned()));
                let edits = Rc::new(length::Edits::default());
                let last = edits.clone();
                let subscription = window.subscribe(&input, cx, move |input, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Blur) {
                        // The resulting Change owns the single publication.
                        last.finish_composition(&input, window, cx);
                        // Reveal the start of a clipped value after editing,
                        // without changing the selection or textarea scroll.
                        if !multiline && input.read(cx).scroll_offset().x != px(0.) {
                            input.update(cx, |s, cx| {
                                s.set_scroll_offset(gpui_kit::point(px(0.), px(0.)), cx)
                            });
                        }
                        return;
                    }
                    if input.read(cx).is_composing() { return; }
                    let (kind, value) = match event {
                        InputEvent::Change => {
                            let Some(value) = last.commit(&input, window, cx) else { return; };
                            ("input", value)
                        }
                        InputEvent::PressEnter { .. } if submit => ("submit", input.read(cx).value()),
                        _ => return,
                    };
                    let mut event = json!({"type": kind, "value": value.as_ref()});
                    if multiline { selection::annotate(input.read(cx), &mut event); }
                    if let Some(id) = dispatch(event, cx) { last.pending.set(id); }
                });
                cx.on_release_in(window, release_field::<$ty>).detach();
                Field {input,edits,selection:multiline.then(Default::default),_subscription:subscription}
            });
            let field=binding.read(cx);
            let input=field.input.clone();
            let edits = field.edits.clone();
            let selection = field.selection.clone();
            // CSS padding belongs to the clickable field, including the space
            // behind decorative icons. Reuse the editor's own focus target.
            if !disabled && framed {
                let focus = Focusable::focus_handle(input.read(cx), cx).downgrade();
                frame = frame.on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    // A nested resize grip owns the drag and preserves focus.
                    if w.default_prevented() || w.captured_hitbox().is_some() {
                        return;
                    }
                    if let Some(handle) = focus.upgrade().filter(|h| !h.is_focused(w)) {
                        handle.focus(w, cx);
                    }
                });
            }
            if !disabled && p["layout"]["tabIndex"].is_number() {
                let focus=Focusable::focus_handle(input.read(cx),cx);
                let weak=input.downgrade();
                let retained = p.get("retainedKeys").map(selection::Retained::from);
                order.field(node, &key, focus, move |action, cx| {
                    let Some(input) = weak.upgrade() else { return false };
                    match action {
                        interaction::FieldAction::IsComposing => input.read(cx).is_composing(),
                        interaction::FieldAction::SelectionFocus(focus) => {
                            if multiline {
                                input.update(cx, |s, cx| s.set_selection_focus(focus, cx));
                            }
                            multiline
                        }
                        interaction::FieldAction::Key(key, event) => {
                            if multiline { selection::annotate(input.read(cx), event); }
                            multiline && retained.is_some_and(|keys| keys.contains(key))
                        }
                        interaction::FieldAction::ClearSearch { window: w, before } => {
                            if !search || input.read(cx).text().len() == 0 { return false; }
                            let previous = input.read(cx).value();
                            before(previous.as_ref(), cx);
                            input.update(cx, |s, cx| s.clean(w, cx));
                            true
                        }
                    }
                }, send.clone(), window, cx);
            }
            let state=input.read(cx);
            let changed = if state.is_composing() {
                edits.changed(value)
            } else {
                state.text() != value
            };
            let mode_changed = state.presentation().is_masked() != masked;
            let reset = mode_changed || (ack >= edits.pending.get() && changed);
            let edit = multiline && edits.edit.take(p) && !read_only && !disabled
                && !state.is_composing() && state.is_editable()
                && limit.is_none_or(|max| value.encode_utf16().count() <= max);
            if reset {
                input.update(cx, |state, cx| {
                    if edit {
                        edits.edit.apply(state, value, window, cx);
                    } else {
                        edits.edit.reset();
                        state.set_value(value.to_owned(), window, cx);
                    }
                });
            }
            edits.sync(limit, input.read(cx).text(), reset);
            if let Some(binding) = &selection {
                binding.sync(&input, node, disabled, ack >= edits.pending.get(), &send, window, cx);
            }
            if input.read(cx).presentation().placeholder().as_ref() != placeholder {
                input.update(cx, |state, cx| state.set_placeholder(placeholder.to_owned(), window, cx));
            }
            (input, selection, ack >= edits.pending.get())
        }}
    }
    let size = number(p, "fontSize", 12.);
    let editor = if node.kind == "Textarea" {
        let (input, binding, current) = bind!(TextareaState, |s: TextareaState| s);
        if let Some(binding) = binding {
            binding.present(&input, node, current, window, cx);
        }
        let h = (number(p, "rows", 3.) * 20. + 16.).clamp(48., 1024.);
        let field = if framed {
            let lines = number(p, "rows", 2.).clamp(1., 50.);
            // A definite parent height already includes padding and borders.
            // Only use intrinsic row sizing for auto-height controls.
            let definite = !p["layout"]["height"].is_null();
            let leading = number(p, "lineHeight", (size * 1.2).round());
            // The component applies its own padding even with appearance off.
            // The CSS frame already owns the inset. Use the zero vertical
            // padding preset and extend the editor by its horizontal inset.
            use gpui_kit::component::{Sizable, Size as ControlSize};
            let preset = ControlSize::XSmall;
            let textarea = Textarea::new(&input)
                .when_some(accessible, |d, name| d.aria_label(name.to_owned()))
                .with_size(preset)
                .text_size(px(size))
                .line_height(px(leading))
                .h(relative(1.))
                .appearance(false)
                .text_color(t.foreground)
                .bordered(false)
                .readonly(read_only)
                .disabled(disabled);
            div()
                .mx(-preset.input_px())
                .when(definite, |d| d.h_full())
                .when(!definite, |d| d.h(px(lines * leading)))
                .text_size(px(12.))
                .child(textarea)
                .into_any_element()
        } else if let Some(radius) = custom_radius {
            let textarea = Textarea::new(&input)
                .when_some(accessible, |d, name| d.aria_label(name.to_owned()))
                .appearance(false)
                .text_color(t.foreground)
                .bordered(false)
                .readonly(read_only)
                .disabled(disabled)
                .h(px(h));
            div()
                .w_full()
                .min_h(px(h))
                .h(px(h))
                .px(px(10.))
                .py(px(7.))
                .rounded(px(radius))
                .border_1()
                .border_color(layout::hairline_strong(t))
                .bg(t.background)
                .text_size(px(12.))
                .text_color(t.foreground)
                .when(disabled, |d| d.opacity(0.5))
                .child(textarea)
                .into_any_element()
        } else {
            NcMultilineTextarea::new(&input, t)
                .when_some(accessible, |d, name| d.aria_label(name.to_owned()))
                .min_h(h)
                .h(h)
                .readonly(read_only)
                .disabled(disabled)
                .into_any_element()
        };
        FieldElement {
            field,
            input,
            ink: hint,
            limit,
        }
        .into_any_element()
    } else {
        let field_type = string(p, "type");
        let (input, _, _) = bind!(InputState, |s: InputState| s.masked(masked));
        let cleanable = search && !input.read(cx).is_composing();
        if input.read(cx).presentation().is_masked() != masked {
            input.update(cx, |s, cx| s.set_masked(masked, window, cx));
        }
        let field = if framed {
            let layout = &p["layout"];
            let height = number(layout, "height", number(layout, "minHeight", 28.));
            let padding = number(layout, "pt", 0.) + number(layout, "pb", 0.);
            let edges = match string(layout, "border") {
                "all" => 2.,
                "top" | "bottom" => 1.,
                _ => 0.,
            };
            let border = edges * number(layout, "borderWidthPx", 1.);
            let inner_h = (height - padding - border).max(1.);
            Input::new(&input)
                .when_some(accessible, |d, name| d.aria_label(name.to_owned()))
                .cleanable(cleanable)
                .appearance(false)
                .text_color(t.foreground)
                // Input::h only sizes multiline controls. Clamp the single-line
                // frame or its native preferred height shifts the caret down.
                .min_h(px(inner_h))
                .max_h(px(inner_h))
                .px(px(0.))
                .py(px(0.))
                // Chromium reserves a cancel decoration even before typing.
                // Keep the inset inside the clickable frame. A populated
                // field already gets a suffix from the native input.
                .when(cleanable && input.read(cx).text().len() == 0, |d| {
                    d.pr(px(size.min(inner_h)))
                })
                .line_height(px(inner_h.min(number(p, "lineHeight", 18.))))
                .text_size(px(size))
                .readonly(read_only)
                .disabled(disabled)
                .into_any_element()
        } else if let Some(radius) = custom_radius.or_else(|| read_only.then_some(5.)) {
            let (h, px_pad, font_sz, icon_sz) = match string(p, "size") {
                "xs" => (24.0, 7.0, 11.5, 12.0),
                "md" => (32.0, 10.0, 12.5, 13.0),
                _ => (28.0, 8.0, 12.0, 12.0),
            };
            let inner = Input::new(&input)
                .when_some(accessible, |d, name| d.aria_label(name.to_owned()))
                .cleanable(cleanable)
                .appearance(false)
                .text_color(t.foreground)
                .h_full()
                .p_0()
                .text_size(px(font_sz))
                .readonly(read_only)
                .disabled(disabled);
            div()
                .w_full()
                .h(px(h))
                .px(px(px_pad))
                .rounded(px(radius))
                .border_1()
                .border_color(layout::hairline_strong(t))
                .bg(t.background)
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .text_size(px(font_sz))
                .text_color(t.foreground)
                .when(field_type == "number", |d| {
                    d.font_family(crate::theme::MONO_FONT_FAMILY)
                })
                .when(disabled, |d| d.opacity(0.5))
                .when(field_type == "search", |d| {
                    d.child(
                        Icon::new(IconName::Search)
                            .size(px(icon_sz))
                            .text_color(t.muted_foreground.alpha(0.75)),
                    )
                })
                .child(div().flex_1().min_w_0().h_full().child(inner))
                .into_any_element()
        } else {
            let input_size = match string(p, "size") {
                "xs" => NcInputSize::Inline,
                "md" => NcInputSize::Sm,
                _ => NcInputSize::Toolbar,
            };
            let mut control = NcInput::new(&input, t)
                .when_some(accessible, |d, name| d.aria_label(name.to_owned()))
                .size(input_size)
                .cleanable(cleanable)
                .disabled(disabled);
            if field_type == "search" {
                control = control.leading_icon(IconName::Search);
            } else if field_type == "number" {
                control = control.monospace(true);
            }
            control.into_any_element()
        };
        FieldElement {
            field,
            input,
            ink: hint,
            limit,
        }
        .into_any_element()
    };
    // In a compressed horizontal track fixed insets can leave less room
    // than a single glyph. Let symmetric empty space yield to the editor.
    // Asymmetric insets may belong to an icon and must stay reserved.
    let layout = &p["layout"];
    let inset = number(layout, "pl", 0.);
    if framed && !multiline && !search && inset > 0. && inset == number(layout, "pr", 0.) {
        let spacer = || div().w(px(inset)).min_w_0().flex_shrink_1();
        return frame
            .px(px(0.))
            .flex()
            .flex_row()
            .child(spacer())
            .child(
                div()
                    .min_w_0()
                    .max_w(relative(1.))
                    .flex_basis(px(size * 1.5))
                    .flex_grow(1.)
                    .flex_shrink_0()
                    .child(editor),
            )
            .child(spacer());
    }
    frame.child(editor)
}

// Bind to the existing semantic focus stop, not another nested tab stop.
pub(super) fn bind_select(el: Div, key: &SharedString, w: &mut Window, cx: &mut App) -> Div {
    let state = select_menu::state(key, w, cx);
    el.on_key_down(move |e, w, cx| {
        let m = e.keystroke.modifiers;
        if !m.platform
            && !m.control
            && !m.shift
            && matches!(
                e.keystroke.key.as_str(),
                "space" | "enter" | "return" | "down" | "up"
            )
            && state.read(cx).is_none()
        {
            w.prevent_default();
            cx.stop_propagation();
            select_menu::toggle(&state, w, cx);
        }
    })
}

// Authored borderless selects already paint their own background on
// the wrapper. Keep the entire face interactive without a second inset.
pub(super) fn styled_select(layout: &Value) -> bool {
    (layout["border"] == "all" && layout["borderRgba"].is_number())
        || (layout["backgroundRgba"].is_number() && layout["radiusPx"].is_number())
}

pub(super) fn select(
    p: &Value,
    key: SharedString,
    send: SendEvent,
    t: &UiTokens,
    sharp: bool,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let selected = string(p, "value");
    let placeholder_str = string(p, "placeholder");
    let mut label = placeholder_str;
    let mut is_placeholder = selected.is_empty();
    let disabled = p["disabled"] == true;
    let open = select_menu::state(&key, window, cx);
    if disabled && open.read(cx).is_some() {
        select_menu::close(&open, window, cx);
    }
    let bounds_state =
        window.use_keyed_state(SharedString::from(format!("{key}:bounds")), cx, |_, _| {
            Rc::new(Cell::new(Bounds::<Pixels>::default()))
        });
    let trigger_bounds = bounds_state.read(cx).clone();
    let expanded = open.read(cx).is_some();
    let mut options = Vec::new();
    for o in p["options"].as_array().into_iter().flatten() {
        let name = string(o, "label");
        if string(o, "value") == selected {
            label = name;
            is_placeholder = false;
        }
        if expanded {
            let mut item = NcSelectOption::new(string(o, "value").to_owned(), name.to_owned())
                .disabled(o["disabled"] == true);
            if let Some(group) = o["group"].as_str() {
                item = item.description(group.to_owned());
            }
            options.push(item);
        }
    }
    let layout = &p["layout"];
    let framed = styled_select(layout);
    let edges = if layout["border"] == "all" {
        2. * number(layout, "borderWidthPx", 1.)
    } else {
        0.
    };
    let height = if framed {
        (number(layout, "height", number(layout, "minHeight", 28.)) - edges).max(1.)
    } else {
        match string(p, "size") {
            "xs" => 24.,
            "md" => 34.,
            _ => 28.,
        }
    };
    let explicit_width = !layout["width"].is_null();
    let font_size = px(number(p, "fontSize", 12.));
    let control_font = p["controlFont"] == true && layout["monospace"] != true;
    // An auto-sized select reserves space for the widest option, including
    // unselected entries. Bound shaping work on large plugin-provided lists.
    let mut option_width = px(0.);
    if framed && !explicit_width {
        let mut style = window.text_style();
        style.font_weight = FontWeight::NORMAL;
        if control_font {
            style.font_family = layout::CONTROL_FONT.into();
        } else if layout["monospace"] == true {
            style.font_family = crate::theme::MONO_FONT_FAMILY.into();
        }
        for option in p["options"].as_array().into_iter().flatten().take(64) {
            let name = string(option, "label");
            if name.is_empty() || name.len() > 256 || name.contains(['\n', '\r']) {
                continue;
            }
            let line = window.text_system().shape_line(
                name.to_owned().into(),
                font_size,
                &[style.to_run(name.len())],
                None,
            );
            option_width = option_width.max(line.width);
        }
    }
    // Native browser selects reserve 20px for the arrow and round the
    // longest label to a device pixel. Never clip an unmeasured selection.
    let measured_control = control_font
        && option_width > px(0.)
        && !is_placeholder
        && label.len() <= 256
        && !label.contains(['\n', '\r'])
        && p["options"].as_array().is_some_and(|opts| opts.len() <= 64);
    if measured_control {
        let scale = window.scale_factor();
        option_width = px((option_width.as_f32() * scale).ceil() / scale);
    }
    let border_col = if expanded {
        t.ring
    } else {
        layout::hairline_strong(t)
    };
    let bg_col = layout::subtle_surface(t);
    let hover_bg = t.muted.alpha(if t.is_dark { 0.52 } else { 0.65 });
    let text_col = if is_placeholder {
        t.muted_foreground
    } else {
        t.foreground
    };

    let trigger_radius = layout::effective_radius(p, sharp, 5.0);
    let start = number(layout, "pl", 9.);
    let end = number(layout, "pr", 9.);
    let measure_bounds = trigger_bounds.clone();
    let popup = expanded.then(|| open.downgrade());
    let mut trigger = div()
        .debug_selector(|| {
            format!(
                "plugin-select-{}",
                p["options"].as_array().map_or(0, Vec::len)
            )
        })
        .id(key.clone())
        .role(Role::ComboBox)
        .aria_label(layout["ariaLabel"].as_str().unwrap_or(label).to_owned())
        .when(layout["ariaLabel"].is_string(), |d| {
            d.aria_value(label.to_owned())
        })
        .aria_expanded(expanded)
        .relative()
        .h(px(height))
        .px(px(9.))
        .when(!framed, |d| {
            d.rounded(px(trigger_radius))
                .border_1()
                .border_color(border_col)
                .bg(bg_col)
        })
        // Browser selects place the arrow against the border. The authored
        // right inset is before the arrow; the left includes 4px of chrome.
        .when(framed, |d| d.pl(px(start + 4.)).pr(px(1.)))
        .when(framed, |d| d.font_weight(FontWeight::NORMAL))
        .when(control_font, |d| d.font_family(layout::CONTROL_FONT))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(if framed { end + 2. } else { 6. }))
        .text_size(font_size)
        .when(!framed, |d| d.font_weight(FontWeight::MEDIUM))
        .text_color(text_col)
        .when(explicit_width, |d| d.w_full())
        .when(disabled, |d| d.opacity(0.5).cursor_default())
        .when(!disabled, |d| {
            d.cursor_pointer().hover(move |s| s.bg(hover_bg))
        })
        .child(
            canvas(
                move |bounds, window, cx| {
                    let moved = measure_bounds.replace(bounds) != bounds;
                    if let Some(popup) = popup {
                        if !window.content_mask().bounds.intersects(&bounds) {
                            // Releasing the menu may restore the trigger's focus.
                            // Defer that until prepaint has finished.
                            window.defer(cx, move |window, cx| {
                                if let Some(state) = popup.upgrade() {
                                    select_menu::close(&state, window, cx);
                                }
                            });
                        } else if moved {
                            // Position is read from the preceding layout pass.
                            window.refresh();
                        }
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
        .child(if explicit_width {
            // A source select clips its value at the arrow. The unstyled
            // native variant still uses an ellipsis for long selections.
            div()
                .flex_1()
                .min_w_0()
                .when(framed, |d| d.whitespace_nowrap().overflow_hidden())
                .when(!framed, |d| d.truncate())
                .child(label.to_owned())
        } else {
            div()
                .flex_none()
                .min_w(option_width)
                .when(measured_control, |d| d.w(option_width))
                .whitespace_nowrap()
                .child(label.to_owned())
        })
        .child(if framed {
            select_menu::chevron(t.foreground)
        } else {
            Icon::new(IconName::ChevronDown)
                .size(px(13.))
                .text_color(t.muted_foreground.alpha(0.75))
                .into_any_element()
        });

    if !disabled {
        let toggle = open.clone();
        trigger = trigger.on_click(move |_, w, cx| select_menu::toggle(&toggle, w, cx));
    }

    let menu = expanded.then(|| {
        select_menu::panel(
            &open,
            SharedString::from(format!("{key}:menu")),
            trigger_bounds,
            window.viewport_size(),
            options,
            selected,
            t,
            send,
            cx,
        )
    });

    div()
        .relative()
        .when(explicit_width, |d| d.w_full())
        .child(accessibility::finish(trigger))
        .when_some(menu, |d, m| d.child(m))
        .into_any_element()
}

pub(super) fn toggle(
    surface: &mut Div,
    node: &Node,
    key: SharedString,
    send: SendEvent,
    t: &UiTokens,
    ack: u64,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = &node.props;
    let local = window.use_keyed_state(key.clone(), cx, |_, _| None::<(u64, bool)>);
    let value = local
        .read(cx)
        .filter(|(id, _)| *id > ack)
        .map(|(_, v)| v)
        .unwrap_or(p["checked"] == true);
    let change = move |v: bool, _: &mut Window, cx: &mut App| {
        if let Some(id) = send(json!({"type":"change","checked":v}), cx) {
            local.update(cx, |slot, cx| {
                *slot = Some((id, v));
                cx.notify();
            });
            cx.refresh_windows();
        }
    };
    let disabled = p["disabled"] == true;
    let label = string(p, "label").to_owned();
    if node.kind == "Checkbox" {
        // Tab order and focus belong to the source element. Its nested
        // checkbox handles pointer clicks only. Use the framework's paired
        // press/release so repeats or a focus change cannot double-toggle.
        if !disabled && p["layout"]["tabIndex"].is_number() && listens(node, "change") {
            let toggle = change.clone();
            surface.interactivity().on_click(move |event, w, cx| {
                if matches!(event, ClickEvent::Keyboard(k) if k.button == KeyboardButton::Space) {
                    cx.stop_propagation();
                    toggle(!value, w, cx);
                }
            });
        }
        let side = number(&p["layout"], "width", 0.);
        let mut tokens = *t;
        let sized = side > 0. && number(&p["layout"], "height", 0.) == side;
        if sized && t.is_dark {
            // Preserve the contrast of a dark native checkbox on a dark panel.
            tokens.input = gpui_kit::rgb(0x858585).into();
            tokens.background = gpui_kit::rgb(0x3b3b3b).into();
        }
        let mut control = NcCheckbox::new(key, value, &tokens);
        if let Some(name) = p["layout"]["ariaLabel"].as_str() {
            control = control.aria_label(name.to_owned());
        }
        if sized {
            control = control.native_checkbox(side.clamp(1., 64.), t.primary);
        }
        // A plain browser checkbox uses the platform accent, independent
        // of the app's theme color. Preserve unsized SDK controls as-is.
        let accent = p["accentRgba"]
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .or_else(|| sized.then_some(if t.is_dark { 0x99c8ffff } else { 0x0075ffff }));
        if let Some(accent) = accent {
            let (fill, mark) = checkbox::checked_colors(accent, t.is_dark, disabled);
            control = control.checked_colors(fill.into(), mark.into());
        }
        if !label.is_empty() {
            control = control.label(label);
        }
        control
            .disabled(disabled)
            .on_change(change)
            .into_any_element()
    } else {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(12.5))
            .text_color(t.foreground)
            .child(
                NcSwitch::new(key, value, t)
                    .disabled(disabled)
                    .on_change(change),
            )
            .when(!label.is_empty(), |d| d.child(label))
            .into_any_element()
    }
}
