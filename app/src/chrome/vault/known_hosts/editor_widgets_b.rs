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
                        state.update(cx, |editor, _| {
                            editor.set_editor_style(InputEditorStyle {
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
    }
}

/// Borderless transparent title input matching official `NoteTitleInput`
/// (`NotesManager.tsx:1873-1881`: `h-8 w-full bg-transparent text-lg font-semibold`).
#[derive(IntoElement)]
pub(in crate::chrome::vault) struct VaultBorderlessTitleInput {
    pub(super) key: SharedString,
    pub(super) initial: SharedString,
    pub(super) placeholder: SharedString,
    pub(super) tokens: UiTokens,
    pub(super) readonly: bool,
    pub(super) on_change: Option<LiveTextCallback>,
}

#[allow(dead_code)]
impl VaultBorderlessTitleInput {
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

impl RenderOnce for VaultBorderlessTitleInput {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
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
                    // overridden. Electron's `NoteTitleInput` is `text-lg font-semibold
                    // leading-8` with no padding.
                    Input::new(&state)
                        .appearance(false)
                        .disabled(self.readonly)
                        .text_size(px(18.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_height(px(32.0))
                        .px(px(0.0))
                        .py(px(0.0)),
                ),
            )
    }
}

// ---------------------------------------------------------------------------
// Known Hosts State & Actions
// ---------------------------------------------------------------------------

