use super::*;
use gpui_kit::base::text::MarkdownExtensions;
use std::sync::RwLock;
#[path = "ai_markdown/blocks.rs"]
mod blocks;
#[path = "ai_markdown/table.rs"]
pub(super) mod table;

#[derive(Clone)]
pub(super) struct Options {
    pub tokens: UiTokens,
    pub streaming: bool,
    pub link: MarkdownLinkHandler,
    pub export: table::ExportTable,
}
struct Renderer {
    config: Arc<RwLock<Options>>,
    layout: blocks::CurrentLayout,
    extensions: MarkdownExtensions,
}
pub(super) fn extensions(
    id: ElementId,
    source: SharedString,
    options: Options,
    w: &mut Window,
    cx: &mut App,
) -> MarkdownExtensions {
    let initial = options.clone();
    let initial_source = source.clone();
    let renderer = w.use_keyed_state((id, "message-markdown"), cx, move |_, _| {
        let config = Arc::new(RwLock::new(initial));
        let layout = blocks::CurrentLayout::new(initial_source);
        let extensions = table::register(layout.clone(), config.clone());
        let extensions = blocks::register(extensions, layout.clone(), config.clone());
        Renderer {
            config,
            layout,
            extensions,
        }
    });
    let renderer = renderer.read(cx);
    renderer.layout.update(source);
    *renderer.config.write().unwrap() = options;
    renderer.extensions.clone()
}

pub(super) fn style(t: UiTokens, window: &Window) -> TextViewStyle {
    // messageResponse.tsx and messageShell.tsx share this typography while streaming
    // and when restoring a saved reply. Use the installed fenced-code highlighter.
    let foreground = t.foreground.alpha(0.90);
    let inline_background = t.foreground.alpha(0.06);
    let table_border = t.border.alpha(0.30);
    let mut table = StyleRefinement::default()
        .text_size(px(12.))
        .border_color(table_border)
        .bg(t.background);
    table.overflow.x = Some(Overflow::Scroll);
    TextViewStyle::default()
        .with_foreground(foreground)
        .with_muted_foreground(t.muted_foreground)
        .with_link(t.primary)
        .with_link_hover(t.primary)
        .with_selection(t.primary.alpha(0.25))
        .with_code_background(t.muted)
        .with_code_block(StyleRefinement::default().rounded(px(6.)))
        .with_border(table_border)
        .with_dark(t.is_dark)
        .with_paragraph_gap(rems(6. / f32::from(window.rem_size())))
        .with_heading(move |level| match level {
            1 => StyleRefinement::default()
                .text_size(px(16.))
                .line_height(px(24.))
                .font_weight(FontWeight::SEMIBOLD),
            2 => StyleRefinement::default()
                .text_size(px(14.))
                .line_height(px(20.))
                .font_weight(FontWeight::SEMIBOLD),
            3 => StyleRefinement::default()
                .text_size(px(14.))
                .line_height(px(20.))
                .font_weight(FontWeight::MEDIUM),
            4 => StyleRefinement::default()
                .text_size(px(18.))
                .line_height(px(28.))
                .font_weight(FontWeight::SEMIBOLD),
            5 => StyleRefinement::default()
                .text_size(px(16.))
                .line_height(px(24.))
                .font_weight(FontWeight::SEMIBOLD),
            _ => StyleRefinement::default()
                .text_size(px(14.))
                .line_height(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(foreground),
        })
        .with_list_style(
            StyleRefinement::default()
                .min_w(px(16.))
                .text_color(foreground),
        )
        .with_blockquote_style(
            StyleRefinement::default()
                .pl(px(12.))
                .border_l_2()
                .border_color(t.border.alpha(0.50))
                .text_color(t.muted_foreground),
        )
        .with_table(table)
        .with_table_head(
            StyleRefinement::default()
                .bg(t.muted.alpha(0.2))
                .font_weight(FontWeight::SEMIBOLD),
        )
        .with_table_cell(
            StyleRefinement::default()
                .px(px(8.))
                .py(px(4.))
                .text_size(px(14.))
                .line_height(px(20.))
                .border_color(table_border),
        )
        .with_inline_code(HighlightStyle {
            background_color: Some(inline_background),
            color: Some(foreground),
            ..Default::default()
        })
        .with_inline_code_style(
            StyleRefinement::default()
                .font_family(MONO_FONT_FAMILY)
                .text_size(px(11.05))
                .px(px(4.42))
                .py(px(1.6575))
                .rounded(px(4.))
                .bg(inline_background),
        )
}

pub(super) fn motion(streaming: bool) -> TextViewMotion {
    if streaming {
        TextViewMotion::default()
            .with_stream_fade(Duration::from_millis(280))
            .with_stream_fade_stagger(Duration::from_millis(10))
            .with_stream_fade_easing(Easing::EaseOut)
    } else {
        TextViewMotion::default()
    }
}
