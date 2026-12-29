//! MDXEditor lays out small, explicitly sized images as inline objects.
//! Keep the editor's atom and leaf identity, including for repeated URLs.
use super::*;
use gpui_kit::base::text::{
    InlineElement, InlineRenderContext, MarkdownExtensions, MarkdownNode, MarkdownParseContext,
    MarkdownPlugin,
    editor_host::{BlockNode, ImageNode, InlineNode, Paragraph},
};
use std::sync::Arc;

const MARGIN: f32 = 8.8;
struct Badge;
struct BadgeImage {
    image: Option<Arc<RenderImage>>,
    _load: Task<()>,
}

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

fn texture(url: &SharedUri, w: &mut Window, cx: &mut App) -> Option<Arc<RenderImage>> {
    // App::use_asset keeps every decoded URL for the lifetime of the app.
    // Own both the pending load and its atlas entry only while the badge is visible.
    let state = w.use_keyed_state((**url).clone(), cx, |w, cx: &mut Context<BadgeImage>| {
        let source = url.clone();
        let renderer = cx.svg_renderer();
        // A note can request a URI, never a local path.
        let remote = (!source
            .get(..5)
            .is_some_and(|s| s.eq_ignore_ascii_case("data:")))
        .then(|| ImgResourceLoader::load(Resource::Uri(source.clone()), cx));
        let load = cx.background_executor().spawn(async move {
            if let Some(remote) = remote {
                return remote.await.ok();
            }
            let url = data_url::DataUrl::process(&source).ok()?;
            let mime = url.mime_type();
            let format = ImageFormat::from_mime_type(&format!("{}/{}", mime.type_, mime.subtype))?;
            let (bytes, _) = url.decode_to_vec().ok()?;
            Some(prepare(
                Image::from_bytes(format, bytes)
                    .to_image_data(renderer)
                    .ok()?,
            ))
        });
        cx.on_release_in(w, |state, w, _| {
            if let Some(image) = state.image.take() {
                let _ = w.drop_image(image);
            }
        })
        .detach();
        BadgeImage {
            image: None,
            _load: cx.spawn(async move |state, cx| {
                let image = load.await;
                let _ = state.update(cx, |state, cx| {
                    state.image = image;
                    cx.notify();
                });
            }),
        }
    });
    state.read(cx).image.clone()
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
        let texture = texture(&image.url, w, cx);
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

#[cfg(all(test, feature = "ui-tests"))]
#[::core::prelude::v1::test]
fn hiding_a_note_badge_releases_pixels_and_atlas_entry() {
    use gpui_kit::test::TestWindowExt;
    const PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAgAAAAECAIAAAA8r+mnAAAAEUlEQVR4nGN4y7scK2KgngQAN/o0IVbMUcUAAAAASUVORK5CYII=";
    struct Preview(bool, std::sync::Weak<RenderImage>);
    impl Render for Preview {
        fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let image = self.0.then(|| texture(&PNG.into(), w, cx)).flatten();
            if let Some(image) = &image {
                self.1 = Arc::downgrade(image);
            }
            div()
                .size_full()
                .children(image.map(|image| img(image).size(px(80.))))
        }
    }
    let mut app = TestAppContext::single();
    app.update(gpui_kit::init);
    let (preview, ui) = app.add_window_view(|_, _| Preview(true, Default::default()));
    for _ in 0..3 {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    }
    let image = ui.update(|w, cx| {
        let image = preview.read(cx).1.upgrade().unwrap();
        assert!(w.has_image_atlas_entry(&image));
        preview.update(cx, |preview, cx| {
            preview.0 = false;
            cx.notify();
        });
        image
    });
    for _ in 0..2 {
        ui.update(|w, cx| w.render_frame(cx));
        ui.run_until_parked();
    }
    ui.update(|w, _| assert!(!w.has_image_atlas_entry(&image)));
    drop(image);
    ui.update(|_, cx| assert!(preview.read(cx).1.upgrade().is_none()));
}
