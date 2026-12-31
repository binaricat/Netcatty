use super::*;

/// Real editable multi-line `NcTextarea` backed by `UiInputRegistry`, with optional
/// once-attached `InputEvent::Change` callback.
#[derive(IntoElement)]
pub(in crate::chrome::vault) struct VaultLiveTextarea {
    pub(super) key: SharedString,
    pub(super) initial: SharedString,
    pub(super) placeholder: SharedString,
    pub(super) tokens: UiTokens,
    pub(super) min_h_px: f32,
    resize_grip: Option<&'static str>,
    pub(super) max_h_px: Option<f32>,
    typography: Option<(f32, f32, f32)>,
    pub(super) monospace: bool,
    pub(super) disabled: bool,
    pub(super) error: bool,
    pub(super) on_change: Option<LiveTextCallback>,
}

#[allow(dead_code)]
impl VaultLiveTextarea {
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
            min_h_px: 96.0,
            resize_grip: None,
            max_h_px: None,
            typography: None,
            monospace: false,
            disabled: false,
            error: false,
            on_change: None,
        }
    }

    pub(in crate::chrome::vault) fn resize_vertical(mut self, selector:&'static str, height:f32)->Self {
        self.resize_grip=Some(selector);
        self.min_h(height)
    }

    pub(in crate::chrome::vault) fn min_h(mut self, height_px: f32) -> Self {
        self.min_h_px = height_px.max(40.0);
        self
    }

    pub(in crate::chrome::vault) fn max_h(mut self, height_px: f32) -> Self {
        self.max_h_px = Some(height_px.max(self.min_h_px));
        self
    }

    pub(in crate::chrome::vault) fn typography(mut self, font_px: f32, inset_x: f32, inset_y: f32) -> Self {
        self.typography = Some((font_px, inset_x, inset_y));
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

    pub(in crate::chrome::vault) fn on_change(mut self, cb: LiveTextCallback) -> Self {
        self.on_change = Some(cb);
        self
    }
}

impl RenderOnce for VaultLiveTextarea {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let existed = VaultEditorRegistry::contains_textarea(window.window_handle().window_id(), &self.key, cx);
        let state = VaultEditorRegistry::ensure_textarea(
            &self.key,
            &self.initial,
            &self.placeholder,
            window,
            cx,
        );

        if !existed {
            if let Some(on_change) = self.on_change {
                let wh = window.window_handle();
                cx.subscribe(&state, move |entity, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        let val = entity.read(cx).value().to_string();
                        let cb = on_change.clone();
                        cx.defer(move |cx| {
                            let _ = wh.update(cx, |_, window, cx| {
                                cb(val, window, cx);
                            });
                        });
                    }
                })
                .detach();
            }
        }

        let mut area = NcMultilineTextarea::new(&state, &self.tokens)
            .min_h(self.min_h_px)
            .monospace(self.monospace)
            .disabled(self.disabled)
            .error(self.error);
        if let Some((font, x, y)) = self.typography {
            area = area.font_size(font).padding_x(x).padding_y(y);
        }
        if let Some(selector) = self.resize_grip {
            return super::textarea_resize::resizable(self.key,selector,area,self.min_h_px,self.tokens.muted_foreground,window,cx);
        }
        if let Some(max_h) = self.max_h_px {
            area = area.max_h(max_h);
        }
        area.into_any_element()
    }
}

#[derive(IntoElement)]
pub(in crate::chrome::vault) struct VaultLiveCodeEditor {
    pub(super) key: SharedString,
    pub(super) initial: SharedString,
    pub(super) placeholder: SharedString,
    pub(super) language: SharedString,
    pub(super) tokens: UiTokens,
    pub(super) line_numbers: bool,
    pub(super) bordered: bool,
    pub(super) full_height: bool,
    pub(super) min_h_px: Option<f32>,
    pub(super) font_size_px: f32,
    pub(super) font_family: SharedString,
    pub(super) readonly: bool,
    pub(super) on_change: Option<LiveTextCallback>,
}

#[allow(dead_code)]
impl VaultLiveCodeEditor {
    pub(in crate::chrome::vault) const LINE_HEIGHT_PX: f32 = 24.0;
    pub(in crate::chrome::vault) const DEFAULT_FONT_SIZE_PX: f32 = 13.0;

    pub(in crate::chrome::vault) fn new(
        key: impl Into<SharedString>,
        initial: impl Into<SharedString>,
        placeholder: impl Into<SharedString>,
        language: impl Into<SharedString>,
        tokens: &UiTokens,
    ) -> Self {
        Self {
            key: key.into(),
            initial: initial.into(),
            placeholder: placeholder.into(),
            language: language.into(),
            tokens: *tokens,
            line_numbers: true,
            bordered: false,
            full_height: true,
            min_h_px: None,
            font_size_px: Self::DEFAULT_FONT_SIZE_PX,
            font_family: MONO_FONT_FAMILY.into(),
            readonly: false,
            on_change: None,
        }
    }

    pub(in crate::chrome::vault) fn line_numbers(mut self, show: bool) -> Self {
        self.line_numbers = show;
        self
    }

    pub(in crate::chrome::vault) fn bordered(mut self, bordered: bool) -> Self {
        self.bordered = bordered;
        self
    }

    pub(in crate::chrome::vault) fn min_h(mut self, height_px: f32) -> Self {
        self.min_h_px = Some(height_px.max(80.0));
        self.full_height = false;
        self
    }

    pub(in crate::chrome::vault) fn font_size(mut self, size_px: f32) -> Self {
        self.font_size_px = size_px.clamp(10.0, 32.0);
        self
    }

    pub(in crate::chrome::vault) fn font_family(mut self, family: SharedString) -> Self {
        self.font_family = family;
        self
    }

    pub(in crate::chrome::vault) fn readonly(mut self, readonly: bool) -> Self {
        self.readonly = readonly;
        self
    }

    pub(in crate::chrome::vault) fn on_change(mut self, cb: LiveTextCallback) -> Self {
        self.on_change = Some(cb);
        self
    }
}

impl RenderOnce for VaultLiveCodeEditor {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let existed = VaultEditorRegistry::contains_editor(window.window_handle().window_id(), &self.key, cx);
        let state = VaultEditorRegistry::ensure_code_editor(
            &self.key,
            &self.initial,
            &self.placeholder,
            &self.language,
            self.line_numbers,
            window,
            cx,
        );

        if !existed {
            if let Some(on_change) = self.on_change {
                let wh = window.window_handle();
                cx.subscribe(&state, move |entity, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        let val = entity.read(cx).value().to_string();
                        let cb = on_change.clone();
                        cx.defer(move |cx| {
                            let _ = wh.update(cx, |_, window, cx| {
                                cb(val, window, cx);
                            });
                        });
                    }
                })
                .detach();
            }
        }

        use gpui_kit::base::input::{EditorLineNumberRenderer, InputEditorStyle, RopeExt};
        use gpui_kit::component::input::{Editor, GutterStyle};
        use gpui_kit::component::Sizable as _;

        let t = self.tokens;
        let digits = state.read(cx).text().lines_len().max(1).ilog10() as usize + 1;
        let column = px((digits as f32 * 9.0 + 24.0).max(48.0));
        let number_color = t.muted_foreground.alpha(0.4);
        let number_inset = px(12.0 + 1.0);
        let text_inset = px(16.0);
        let fold_slot = if self.language.as_ref() == "plaintext" { px(0.) } else { px(18.) };
        let gutter = GutterStyle::default()
            .with_line_number_font_family(MONO_FONT_FAMILY)
            .with_line_number_font_size(px(14.0))
            .with_line_number_color(number_color)
            .with_active_line_number_color(number_color)
            .with_gap(number_inset + text_inset - fold_slot);
        let (numbers, _) = gutter.measure_line_numbers(digits.clamp(3, 9), &window.text_style(), window);
        let input = gpui_kit::component::Size::Small;
        let left = column - number_inset - numbers - input.input_px().min(px(6.0));
        let editor = Editor::new(&state)
            .with_size(input)
            .appearance(false)
            .bordered(self.bordered)
            .readonly(self.readonly)
            .font_family(self.font_family)
            .text_color(t.foreground)
            .line_height(px(Self::LINE_HEIGHT_PX))
            .text_size(px(self.font_size_px))
            .gutter_style(gutter)
            .h(relative(1.0));
        div()
            .relative()
            .w_full()
            .when(self.full_height, |el| el.flex_1().min_h_0().h_full())
            .when_some(self.min_h_px, |el, height| el.min_h(px(height)))
            .pl(left.max(px(0.0)))
            .pr(text_inset - input.input_px())
            .pt(px(12.0) - input.input_py())
            .overflow_hidden()
            .bg(t.background)
            .child(
                canvas(
                    move |_, _, cx| {
                        state.update(cx, |editor, cx| {
                            editor.set_editor_style(InputEditorStyle {
                                highlight_styles: gpui_kit::component::Theme::global(cx).highlight_theme.clone(),
                                foreground: t.foreground,
                                muted_foreground: t.muted_foreground,
                                background: t.background,
                                editor_gutter_background: Some(t.background),
                                selection: t.primary.alpha(0.3),
                                caret: t.foreground,
                                ..Default::default()
                            });
                        });
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .child(editor)
            .when(self.line_numbers, |el| {
                el.child(
                    div()
                        .absolute()
                        .left(column - px(1.0))
                        .top_0()
                        .bottom_0()
                        .w(px(1.0))
                        .bg(t.border.alpha(0.5)),
                )
            })
    }
}

/// Notes Live Preview and Reading share a projection, but only Live Preview subscribes to edits.
#[derive(IntoElement)]
pub(in crate::chrome::vault) struct VaultLiveMarkdownEditor {
    pub(super) key: SharedString,
    pub(super) initial: SharedString,
    pub(super) tokens: UiTokens,
    pub(super) readonly: bool,
    pub(super) font_size_px: f32,
    scroll_top: Pixels,
    scroll_bottom: Pixels,
    pub(super) code_font_size_px: f32,
    pub(super) code_font_family: SharedString,
    pub(super) on_change: Option<LiveTextCallback>,
}

impl VaultLiveMarkdownEditor {
    pub(in crate::chrome::vault) fn new(
        key: impl Into<SharedString>,
        initial: impl Into<SharedString>,
        tokens: &UiTokens,
    ) -> Self {
        Self {
            key: key.into(),
            initial: initial.into(),
            tokens: *tokens,
            readonly: false,
            font_size_px: 14.0,
            scroll_top: px(0.),
            scroll_bottom: px(0.),
            code_font_size_px: VaultLiveCodeEditor::DEFAULT_FONT_SIZE_PX,
            code_font_family: MONO_FONT_FAMILY.into(),
            on_change: None,
        }
    }

    pub(in crate::chrome::vault) fn readonly(mut self, readonly: bool) -> Self {
        self.readonly = readonly;
        self
    }

    pub(in crate::chrome::vault) fn font_size(mut self, size_px: f32) -> Self {
        self.font_size_px = size_px;
        self
    }

    pub(in crate::chrome::vault) fn scroll_insets(mut self, top: Pixels, bottom: Pixels) -> Self {
        self.scroll_top = top;
        self.scroll_bottom = bottom;
        self
    }

    pub(in crate::chrome::vault) fn code_font_size(mut self, size_px: f32) -> Self {
        self.code_font_size_px = size_px;
        self
    }

    pub(in crate::chrome::vault) fn code_font_family(mut self, family: SharedString) -> Self {
        self.code_font_family = family;
        self
    }

    pub(in crate::chrome::vault) fn on_change(mut self, cb: LiveTextCallback) -> Self {
        self.on_change = Some(cb);
        self
    }
}

impl RenderOnce for VaultLiveMarkdownEditor {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let existed = VaultEditorRegistry::contains_block_editor(window.window_handle().window_id(), &self.key, cx);
        let state = VaultEditorRegistry::ensure_block_editor(
            &self.key,
            &self.initial,
            self.readonly,
            window,
            cx,
        );

        if !existed {
            if let Some(on_change) = self.on_change {
                let wh = window.window_handle();
                cx.subscribe(&state, move |entity, event: &BlockEditorEvent, cx| {
                    if matches!(event, BlockEditorEvent::Changed { .. }) {
                        let val = entity.read(cx).source();
                        let cb = on_change.clone();
                        cx.defer(move |cx| {
                            let _ = wh.update(cx, |_, window, cx| {
                                cb(val, window, cx);
                            });
                        });
                    }
                })
                .detach();
            }
        }

        super::super::notes::typography::render_preview(
            state,
            self.initial,
            self.tokens,
            self.font_size_px,
            self.code_font_size_px,
            self.code_font_family,
            window,
            cx,
        )
        // Transfer the disappearing header's height to the scrollable content.
        // This keeps the text under the pointer and the scroll range unchanged.
        .pt(self.scroll_top)
        .pb(self.scroll_bottom)
    }
}

/// The Vault title soft-wraps. The terminal sidebar keeps a single line.
#[derive(IntoElement)]
pub(in crate::chrome::vault) struct VaultBorderlessTitleInput {
    compact: bool,
    pub(super) key: SharedString,
    pub(super) initial: SharedString,
    pub(super) placeholder: SharedString,
    pub(super) tokens: UiTokens,
    pub(super) readonly: bool,
    pub(super) on_change: Option<LiveTextCallback>,
}

#[allow(dead_code)]
impl VaultBorderlessTitleInput {
    pub(in crate::chrome::vault) fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }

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
            compact: false,
            readonly: false,
            on_change: None,
        }
    }

    pub(in crate::chrome::vault) fn readonly(mut self, readonly: bool) -> Self {
        self.readonly = readonly;
        self
    }

    pub(in crate::chrome::vault) fn on_change(mut self, cb: LiveTextCallback) -> Self {
        self.on_change = Some(cb);
        self
    }
}

// Leave a few words on the last line without inserting hard breaks or
// increasing the number of lines. Use the unconstrained slot on every resize.
fn title_inset(text: SharedString, width: Pixels, window: &Window) -> Pixels {
    let em = px(24.);
    if width < em * 8. || text.is_empty() || text.len() > 512 {
        return px(0.);
    }
    let mut run = window.text_style().to_run(text.len());
    run.font.weight = FontWeight::SEMIBOLD;
    let measure = |width| {
        let lines = window.text_system().shape_text(
            text.clone(), em, std::slice::from_ref(&run), Some(width), None,
        ).ok()?;
        let line = lines.first()?;
        Some((line.wrap_boundaries().len(), line.position_for_index(text.len(), em)?.x))
    };
    if let Some((wraps @ 1..=2, last)) = measure(width).filter(|(_, last)| *last < em * 3.) {
        let inset = (em * 6. / wraps as f32).min(width * 0.25);
        if measure(width - inset).is_some_and(|(n, end)| n == wraps && end > last) {
            return inset;
        }
    }
    px(0.)
}

impl RenderOnce for VaultBorderlessTitleInput {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if !self.compact {
            use gpui_kit::component::Sizable as _;
            let key = self.key.clone();
            let field = window.use_keyed_state(key, cx, |window, cx| {
                let field = cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .placeholder(self.placeholder.clone())
                        .soft_wrap(true)
                        .auto_grow(1, 6)
                        .default_value(self.initial.clone())
                });
                if let Some(change) = self.on_change {
                    window.subscribe(&field, cx, move |field, event: &InputEvent, window, cx| {
                        if matches!(event, InputEvent::Change) {
                            let title = field.read(cx).value().to_string();
                            change(title, window, cx);
                        }
                    }).detach();
                }
                field
            });
            let field = field.read(cx).clone();
            let composing = field.clone();
            let paste = field.downgrade();
            // Textarea adds its own insets even without a border. Align the
            // first baseline with the actions and the left edge with the body.
            let preset = gpui_kit::component::Size::Medium;
            let slot = window.use_keyed_state("notes-title-slot", cx, |_, _| {
                std::cell::Cell::new(px(0.))
            });
            let inset = title_inset(field.read(cx).value().to_string().into(), slot.read(cx).get(), window);
            return div().relative()
                .child(canvas(move |bounds, w, cx| {
                    if slot.read(cx).replace(bounds.size.width) != bounds.size.width {
                        w.on_next_frame(|w, _| w.refresh());
                    }
                }, |_, _, _, _| {}).absolute().inset_0())
                .child(div().ml(-preset.input_px()).mr(inset - preset.input_px()).my(-preset.input_py())
                .capture_action(move |_: &gpui_kit::base::input::Enter, _, cx| {
                    if !composing.read(cx).is_composing() {
                        cx.stop_propagation();
                    }
                })
                .child(gpui_kit::component::input::Textarea::new(&field)
                    .with_size(preset).appearance(false).readonly(self.readonly)
                    .text_size(px(24.)).font_weight(FontWeight::SEMIBOLD)
                    .text_color(self.tokens.foreground).line_height(px(32.)).p_0()
                    .on_paste(move |item, w, cx| {
                        let Some(text) = item.text() else { return false; };
                        if !text.contains(['\r', '\n']) { return false; }
                        let Some(field) = paste.upgrade() else { return false; };
                        field.update(cx, |state, cx| {
                            state.replace_text_in_range(None, &text.lines().collect::<Vec<_>>().join(" "), w, cx);
                        });
                        true
                    })))
                .into_any_element();
        }

        let input_owner = window.window_handle().window_id();
        let existed = UiInputRegistry::contains(input_owner, &self.key, cx);
        let state: Entity<InputState> =
            UiInputRegistry::ensure(&self.key, &self.initial, &self.placeholder, window, cx);

        if !existed {
            if let Some(on_change) = self.on_change {
                let wh = window.window_handle();
                cx.subscribe(&state, move |entity, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        let val = entity.read(cx).value().to_string();
                        let cb = on_change.clone();
                        cx.defer(move |cx| {
                            let _ = wh.update(cx, |_, window, cx| {
                                cb(val, window, cx);
                            });
                        });
                    }
                })
                .detach();
            }
        }

        div()
            .w_full()
            .h(px(32.0))
            .flex()
            .items_center()
            .text_color(self.tokens.foreground)
            .child(
                div().flex_1().min_w_0().child(
                    // The size, weight, line height and zero padding live on the `Input`
                    // itself: it applies `input_text_size(Medium)` (14px) and `input_px` /
                    // `input_py` before `refine_style`, so anything set on a parent div is
                    // overridden.
                    Input::new(&state)
                        .appearance(false)
                        .disabled(self.readonly)
                        .text_size(px(18.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_height(px(32.0))
                        .px(px(0.0))
                        .py(px(0.0)),
                ),
            ).into_any_element()
    }
}

// ---------------------------------------------------------------------------
// Known Hosts State & Actions
// ---------------------------------------------------------------------------
