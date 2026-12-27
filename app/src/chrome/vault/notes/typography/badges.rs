//! MDXEditor lays out small, explicitly sized images as inline objects.
//! Keep the editor's atom and leaf identity, including for repeated URLs.
use super::*;
use gpui_kit::base::text::{
    editor_host::{BlockNode, ImageNode, InlineNode, Paragraph},
    InlineElement, InlineRenderContext, MarkdownExtensions, MarkdownNode, MarkdownParseContext,
    MarkdownPlugin,
};
use std::sync::Arc;

const MARGIN: f32 = 8.8;
struct Badge;
struct Embedded;

fn pixel_width(image: &ImageNode) -> Option<Pixels> {
    let Some(DefiniteLength::Absolute(AbsoluteLength::Pixels(w))) = image.width else {
        return None;
    };
    (w > px(0.)).then_some(w)
}

fn width(image: &ImageNode) -> Option<Pixels> {
    pixel_width(image).filter(|w| *w <= px(96.))
}

// A magnified tiny texture otherwise samples the empty gutter of the
// Metal atlas. Resample once per cached asset, never on the render thread.
// The GPUI frame bytes retain their native channel order throughout.
fn prepare(decoded: Arc<RenderImage>) -> Arc<RenderImage> {
    let size = decoded.size(0);
    let (w, h) = (size.width.0 as u32, size.height.0 as u32);
    if decoded.frame_count() != 1 || w == 0 || h == 0 || w >= 96 || h > 96 {
        return decoded;
    }
    let factor = 192u32.div_ceil(w.max(h));
    let Some(bytes) = decoded.as_bytes(0) else {
        return decoded;
    };
    let Some(raw) = image::RgbaImage::from_raw(w, h, bytes.to_vec()) else {
        return decoded;
    };
    let scaled = image::imageops::resize(
        &raw,
        w * factor,
        h * factor,
        image::imageops::FilterType::Triangle,
    );
    Arc::new(RenderImage::new(vec![image::Frame::new(scaled)]))
}

impl Asset for Embedded {
    type Source = SharedUri;
    type Output = Option<Arc<RenderImage>>;
    fn load(
        source: SharedUri,
        cx: &mut App,
    ) -> impl std::future::Future<Output = Self::Output> + Send + 'static {
        let renderer = cx.svg_renderer();
        async move {
            let url = data_url::DataUrl::process(&source).ok()?;
            let mime = url.mime_type();
            let format = ImageFormat::from_mime_type(&format!("{}/{}", mime.type_, mime.subtype))?;
            let (bytes, _) = url.decode_to_vec().ok()?;
            Some(prepare(
                Image::from_bytes(format, bytes)
                    .to_image_data(renderer)
                    .ok()?,
            ))
        }
    }
}

impl MarkdownPlugin for Badge {
    fn name(&self) -> &str {
        "netcatty-note-badge"
    }
    fn parse(
        &self,
        _: &markdown::mdast::Node,
        _: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        None
    }
    fn render_inline(
        &self,
        node: &MarkdownNode,
        ctx: &InlineRenderContext,
        w: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let image = node.data::<ImageNode>()?;
        let width = pixel_width(image)?;
        let texture = if image
            .url
            .get(..5)
            .is_some_and(|s| s.eq_ignore_ascii_case("data:"))
        {
            w.use_asset::<Embedded>(&image.url, cx).flatten()
        } else {
            // Only use the existing URI loader. A note cannot request a local path.
            w.use_asset::<ImgResourceLoader>(&Resource::Uri(image.url.clone()), cx)
                .and_then(Result::ok)
        };
        let height = texture
            .as_ref()
            .map(|data| {
                let size = data.size(0);
                width * (size.height.0 as f32 / size.width.0.max(1) as f32)
            })
            .unwrap_or(width);
        let row = div()
            .px(px(MARGIN))
            .h(height)
            .child(div().w(width).h(height).when_some(texture, |el, data| {
                el.child(
                    img(data)
                        .id("badge-image")
                        .size_full()
                        .object_fit(ObjectFit::Contain)
                        .rounded(px(4.)),
                )
            }));
        Some(
            InlineElement::new(row)
                .with_baseline((height / 2. + ctx.font_size() * 0.25).min(height)),
        )
    }
}

pub(super) fn project(
    id: super::super::BlockId,
    original: &BlockNode,
    node: &BlockNode,
) -> Option<(BlockNode, Arc<MarkdownExtensions>)> {
    let (BlockNode::Paragraph(before), BlockNode::Paragraph(p)) = (original, node) else {
        return None;
    };
    // MDXEditor keeps the original wrapper during a resize gesture.
    if !before
        .children()
        .iter()
        .any(|c| c.as_image().and_then(width).is_some())
    {
        return None;
    }
    let mut projected = Paragraph::default();
    for (old, child) in before.children().iter().zip(p.children()) {
        if let Some(image) = child
            .as_image()
            .filter(|_| old.as_image().and_then(width).is_some())
        {
            let label = image.title();
            let node = MarkdownNode::new(Badge.name(), image.clone())
                .text(label.clone())
                .accessibility_label(label);
            projected.push(InlineNode::custom(node));
        } else {
            projected.push(child.clone());
        }
    }
    Some((
        BlockNode::Paragraph(projected.with_leaf_key(id.as_u64())),
        Arc::new(MarkdownExtensions::default().plugin(Badge)),
    ))
}

// The atom includes horizontal margins, but the outline, handles and
// toolbar must stay anchored to the painted image.
pub(in crate::chrome::vault::notes) fn painted(
    mut rect: Bounds<Pixels>,
    image: &ImageNode,
) -> Bounds<Pixels> {
    if width(image).is_some_and(|width| rect.size.width >= width + px(2. * MARGIN - 0.5)) {
        rect.origin.x += px(MARGIN);
        rect.size.width -= px(2. * MARGIN);
    }
    rect
}
