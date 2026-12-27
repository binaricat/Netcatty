use gpui_kit::base::{TextViewDefaults, TextViewStyle};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_ui::prelude::{BlockEditor, BlockEditorState, BlockKind, UiTokens};

pub(super) mod badges;
mod fences;
mod highlight;
mod math;
mod tasks;

const PARAGRAPH_GAP: f32 = 8.8;

pub(super) fn code_line_height(size: f32) -> Pixels {
    px(size * 1.45)
}

fn text_style(tokens: UiTokens, code_size: f32, rem: f32, cx: &App) -> TextViewStyle {
    let heading = |size, above, below, line| {
        StyleRefinement::default()
            .text_size(px(size))
            .font_weight(FontWeight::SEMIBOLD)
            .pt(px(above))
            .pb(px(below))
            .line_height(px(line))
    };
    TextViewStyle::from_theme(&gpui_kit::base::Theme::global(cx))
        .with_paragraph_gap(rems(PARAGRAPH_GAP / rem))
        .with_heading(move |level| match level {
            1 => heading(27.2, 8.8, 11.2, 32.64),
            2 => heading(20.8, 7.2, 9.6, 26.0),
            3 => heading(16.8, 4.8, 8.0, 22.68),
            _ => StyleRefinement::default(),
        })
        .with_border(tokens.foreground.alpha(if tokens.is_dark { 0.14 } else { 0.10 }))
        .with_table(
            StyleRefinement::default()
                .rounded(px(9.))
                .bg(tokens.card)
                .text_color(tokens.foreground)
                .line_height(px(22.)),
        )
        .with_table_head(
            StyleRefinement::default()
                .bg(tokens.foreground.alpha(if tokens.is_dark { 0.08 } else { 0.045 }))
                .text_color(tokens.foreground)
                .font_weight(FontWeight::SEMIBOLD),
        )
        .with_table_cell(
            StyleRefinement::default()
                .px(px(16.))
                .py(px(9.))
                .border_color(transparent_black()),
        )
        .with_table_row_hover(tokens.primary.alpha(if tokens.is_dark { 0.09 } else { 0.045 }))
        .with_blockquote_style(
            StyleRefinement::default()
                .pl(px(13.6))
                .mt(px(2.0))
                .mb(px(3.2)),
        )
        .with_code_block(
            StyleRefinement::default()
                .text_size(px(code_size))
                .line_height(code_line_height(code_size))
                .text_color(tokens.foreground.alpha(0.9))
                .bg(transparent_black())
                .border_0()
                .min_h(px(fences::MIN_HEIGHT))
                .pl(px(fences::CODE_LEFT))
                .pr(px(fences::ACTIONS))
                .py(px(0.0)),
        )
        .with_inline_code(HighlightStyle {
            background_color: Some(tokens.secondary.alpha(0.8)),
            ..Default::default()
        })
        .with_inline_code_style(
            StyleRefinement::default()
                .text_size(px(code_size))
                .bg(tokens.secondary.alpha(0.8))
                .rounded(px(4.0))
                .px(px(4.8))
                .py(px(1.92)),
        )
}

fn code_spans(style: TextViewStyle, family: SharedString, size: f32) -> TextViewStyle {
    let mut block = style.code_block().clone().font_family(family.clone());
    // Opt into per-block viewport bounds without limiting the block height.
    block.overflow.y = Some(Overflow::Scroll);
    let inline = style
        .inline_code_style()
        .clone()
        .font_family(family)
        .text_size(px(size * 0.94))
        .px(px(4.8 + 4.0))
        .py(px(1.92 + 1.0));
    style.with_code_block(block).with_inline_code_style(inline)
}

pub(in crate::chrome::vault) fn render_preview(
    state: Entity<BlockEditorState>,
    source: SharedString,
    tokens: UiTokens,
    body_size: f32,
    code_size: f32,
    family: SharedString,
    window: &mut Window,
    cx: &mut App,
) -> gpui_kit::Stateful<Div> {
    let first = state
        .read(cx)
        .model()
        .document()
        .root()
        .children()
        .next()
        .map(|b| b.kind());
    let margin = match first {
        Some(BlockKind::Heading { level: 1 }) => 7.8,
        Some(BlockKind::Heading { level: 3 }) => 4.8,
        Some(BlockKind::Heading { level: 2 } | BlockKind::Paragraph | BlockKind::List { .. }) => {
            8.8
        }
        Some(BlockKind::Blockquote) => 9.2,
        Some(BlockKind::CodeBlock) => fences::FIRST_MARGIN,
        _ => 0.0,
    };
    let line = px(body_size * 1.75);
    let custom = math::MathView::new(&state, source, tokens, body_size, window, cx);
    let replaced = std::rc::Rc::new(std::cell::RefCell::new(std::collections::HashSet::new()));
    let skip = replaced.clone();
    let resize = super::image_resize::preview(&state, window, cx);
    let editor = BlockEditor::new(&state)
        .render_block(move |id, node, index, flow, context, window, cx| {
            if let Some((list, inset)) = tasks::list(node, window.rem_size()) {
                let row = list.render(index, flow, context, window, cx);
                return Some(div().w_full().pl(inset).child(row).into_any_element());
            }
            let preview = resize.as_ref().and_then(|drag| drag.project(id, node));
            let current = preview.as_ref().unwrap_or(node);
            if let Some((badges, extensions)) = badges::project(id, node, current) {
                let context = context.clone().with_markdown_extensions(extensions);
                let row = badges.render(index, flow, &context, window, cx);
                return Some(div().w_full().py(px(8.8)).child(row).into_any_element());
            }
            if preview.is_some() {
                return Some(current.render(index, flow, context, window, cx));
            }
            if custom.replaces_fence(id, node) {
                skip.borrow_mut().insert(id);
            }
            custom.render(Some(id), node, index, flow, context, window, cx)
        })
        .min_h_full()
        .text_size(px(body_size))
        .line_height(line)
        .px(px(super::NOTES_BODY_INSET))
        .pt(px(8.0 + margin))
        .pb(px(25.0));
    let style = text_style(tokens, code_size, f32::from(window.rem_size()), cx);
    let mut style = code_spans(style, family.clone(), code_size);
    // A single image has an outline. Do not tint its pixels with the text selection.
    if state.read(cx).selected_image().is_some() {
        style = style.with_selection(transparent_black());
    }
    // The editor exposes plain text but not fence metadata. Collect just the
    // mounted projection, in render order, without re-parsing Markdown.
    let labels = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let rendered = labels.clone();
    let cache = highlight::Cache::for_window(window, cx);
    // Defer cold fences on first paint only. Larger documents must not keep
    // rescheduling evicted results on every refresh.
    let first_paint = window.use_keyed_state(("note-first-colors", state.entity_id()), cx, |_, _| {
        std::cell::Cell::new(true)
    });
    let defer = state.read(cx).is_readonly() && first_paint.read(cx).replace(false);
    let jobs = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let queued = jobs.clone();
    let colors = cache.clone();
    let dark = tokens.is_dark;
    let prior = cx.try_global::<TextViewDefaults>().cloned();
    cx.set_global(
        TextViewDefaults::new()
            .with_style(style)
            .with_code_block_highlighter(move |code| {
                let text = code.code();
                let lang = code.lang();
                rendered.lock().unwrap().push((text.clone(), lang.clone()));
                let mut batch = defer.then(|| queued.lock().unwrap());
                colors.lock().unwrap().lookup(&text, lang.as_deref(), dark, batch.as_deref_mut())
            }),
    );
    let editor = RenderOnce::render(editor, window, cx).into_any_element();
    if let Some(prior) = prior {
        cx.set_global(prior);
    } else {
        cx.remove_global::<TextViewDefaults>();
    }
    let jobs = std::mem::take(&mut *jobs.lock().unwrap());
    highlight::Cache::finish_batch(cache, jobs, window, cx);
    let labels = std::mem::take(&mut *labels.lock().unwrap());
    div()
        .id(("nc-md-editor-scroll", state.entity_id()))
        .text_size(px(body_size))
        .line_height(line)
        .w_full()
        .min_w_0()
        .flex_1()
        .min_h_0()
        .h_full()
        .overflow_y_scroll()
        .when_some(state.read(cx).scroll_handle(), |el, handle| {
            el.track_scroll(&handle)
        })
        .text_color(tokens.foreground)
        .child(editor)
        .child(tasks::decorations(state.clone(), tokens))
        .when(!labels.is_empty(), |el| {
            el.child(fences::decorations(
                state, tokens, code_size, family, labels, &replaced.borrow(), window, cx,
            ))
        })
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn notes_preview_sizes_apply_to_both_code_styles_and_restore_defaults() {
        let scheduler = std::sync::Arc::new(test_scheduler::TestScheduler::new(
            test_scheduler::TestSchedulerConfig::with_seed(0),
        ));
        let mut app = TestAppContext::build(TestDispatcher::from_scheduler(scheduler), None);
        app.update(gpui_kit::init);
        app.update(netcatty_ui::init_markdown_editor);
        struct Preview(Entity<BlockEditorState>);

        impl Render for Preview {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let family = SharedString::from("DejaVu Sans Mono");
                render_preview(
                    self.0.clone(), "".into(), UiTokens::dark_midnight(),
                    16.0, 18.0, family, window, cx,
                )
            }
        }

        let (_, ui) = app.add_window_view(|window, cx| {
            Preview(cx.new(|cx| BlockEditorState::new(window, cx).with_source("`body`")))
        });
        ui.update(|window, cx| {
            let tokens = UiTokens::dark_midnight();
            let style = text_style(tokens, 18.0, 13.0, cx);
            assert_eq!(
                style.inline_code_style().text.font_size,
                Some(px(18.0).into())
            );
            assert_eq!(style.code_block().text.font_size, Some(px(18.0).into()));
            assert_eq!(style.code_block().text.line_height, Some(px(26.1).into()));
            cx.set_global(TextViewDefaults::new().with_inherit_text_color(true));
            let family = SharedString::from("DejaVu Sans Mono");
            let styled = code_spans(style, family.clone(), 18.0);
            assert_eq!(
                styled.inline_code_style().text.font_size,
                Some(px(16.92).into())
            );
            assert_eq!(styled.code_block().text.font_size, Some(px(18.0).into()));
            assert_eq!(
                styled.inline_code_style().text.font_family.as_ref(),
                Some(&family)
            );
            assert_eq!(styled.code_block().text.font_family.as_ref(), Some(&family));
            window.refresh();
            window.draw(cx).clear(cx);
            assert!(TextViewDefaults::global(cx).inherit_text_color());
        });
        app.quit();
    }
}
