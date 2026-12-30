use super::{
    AiProviderId, SettingsWindowView, decode_base64_standard, encode_base64_standard,
    find_builtin_provider_icon, with_ai_store,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::{io::Read, path::Path, sync::Arc};

const MAX_UPLOAD: usize = 5 * 1024 * 1024;
const ICON_SIZE: u32 = 64;

fn brand(provider: AiProviderId, chosen: Option<&str>) -> (&'static str, u32, bool) {
    if let Some(icon) = chosen.and_then(find_builtin_provider_icon) {
        return (icon.path, icon.bg_rgb, matches!(icon.id, "hualong" | "zhenapi" | "marucode" | "opencode-go"));
    }
    match provider {
        AiProviderId::OpencodeGo => ("ai/providers/opencode-go.svg", 0x131010, true),
        AiProviderId::Custom => ("ai/providers/custom.svg", 0x52525B, false),
        id => {
            let name = if id == AiProviderId::Mimo {
                "xiaomi"
            } else {
                id.as_str()
            };
            let icon = find_builtin_provider_icon(name).expect("built-in provider asset");
            (icon.path, icon.bg_rgb, matches!(id, AiProviderId::Hualong | AiProviderId::Zhenapi | AiProviderId::Marucode))
        }
    }
}

fn uploaded_image(uri: &str) -> Option<Arc<Image>> {
    let (header, encoded) = uri.split_once(',')?;
    let mime = header.strip_prefix("data:")?.strip_suffix(";base64")?;
    if encoded.len() > MAX_UPLOAD * 4 / 3 + 4 {
        return None;
    }
    let format = ImageFormat::from_mime_type(mime)?;
    Some(Arc::new(Image::from_bytes(
        format,
        decode_base64_standard(encoded).ok()?,
    )))
}

pub(crate) fn render_provider_icon_badge(
    provider: AiProviderId,
    chosen: Option<&str>,
    uploaded: Option<&str>,
    _name: &str,
    size: f32,
) -> Div {
    let wrapper = div()
        .size(px(size))
        .rounded(px(netcatty_ui::tokens::RADIUS_MD))
        .flex_shrink_0()
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center();
    if let Some(uri) = uploaded.filter(|v| !v.is_empty()) {
        return wrapper
            .debug_selector(|| "ai-provider-uploaded-icon".into())
            .bg(rgb(0x18181b).alpha(0.4))
            .when_some(uploaded_image(uri), |el, image| {
                el.child(img(image).size_full().object_fit(ObjectFit::Contain))
            });
    }
    let (path, color, full) = brand(provider, chosen);
    let image_size = if size >= 30. {
        16.
    } else if size >= 20. {
        12.
    } else {
        10.
    };
    let wrapper = wrapper
        .debug_selector(move || format!("ai-provider-icon-{path}"))
        .bg(rgb(color));
    if full {
        let image = img(path).size_full().object_fit(ObjectFit::Contain);
        if path.ends_with("hualong-ai.png") || path.ends_with("marucode.png") {
            wrapper
                .p(px(2.))
                .border_1()
                .border_color(rgb(0xd4d4d8))
                .child(image)
        } else {
            wrapper
                .rounded(px(if size >= 30. {
                    netcatty_ui::tokens::RADIUS_MD
                } else if size >= 20. {
                    4.
                } else {
                    3.
                }))
                .child(image)
        }
    } else {
        wrapper.child(
            svg()
                .path(path)
                .size(px(image_size))
                .text_color(rgb(0xffffff)),
        )
    }
}

fn upload(path: &Path) -> Result<String, String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(MAX_UPLOAD as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > MAX_UPLOAD {
        return Err("Image too large; please use an image under 5 MB.".into());
    }
    let mut canvas = image::RgbaImage::new(ICON_SIZE, ICON_SIZE);
    if let Ok(raster) = image::load_from_memory(&bytes) {
        let fitted = raster
            .resize(ICON_SIZE, ICON_SIZE, image::imageops::FilterType::Lanczos3)
            .to_rgba8();
        image::imageops::overlay(
            &mut canvas,
            &fitted,
            i64::from((ICON_SIZE - fitted.width()) / 2),
            i64::from((ICON_SIZE - fitted.height()) / 2),
        );
    } else {
        let mut options = resvg::usvg::Options::default();
        options.image_href_resolver.resolve_string = Box::new(|_, _| None);
        let tree = resvg::usvg::Tree::from_data(&bytes, &options)
            .map_err(|_| "Failed to decode image".to_owned())?;
        let size = tree.size();
        let scale = (ICON_SIZE as f32 / size.width()).min(ICON_SIZE as f32 / size.height());
        let transform = resvg::tiny_skia::Transform::from_row(
            scale,
            0.,
            0.,
            scale,
            (ICON_SIZE as f32 - size.width() * scale) / 2.,
            (ICON_SIZE as f32 - size.height() * scale) / 2.,
        );
        let mut pixmap = resvg::tiny_skia::Pixmap::new(ICON_SIZE, ICON_SIZE).expect("64px pixmap");
        resvg::render(&tree, transform, &mut pixmap.as_mut());
        for (output, input) in canvas.pixels_mut().zip(pixmap.pixels()) {
            let color = input.demultiply();
            *output = image::Rgba([color.red(), color.green(), color.blue(), color.alpha()]);
        }
    }
    let out = webp::Encoder::from_rgba(&canvas, ICON_SIZE, ICON_SIZE).encode(85.);
    Ok(format!(
        "data:image/webp;base64,{}",
        encode_base64_standard(&out)
    ))
}

pub(super) fn pick_upload(cx: &mut Context<SettingsWindowView>) {
    let eid = cx.entity_id();
    let Some(editing) = with_ai_store(eid, |s| s.editor.as_ref().map(|e| e.provider_id.clone()))
    else {
        return;
    };
    let picker = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("Choose a provider image".into()),
    });
    let executor = cx.background_executor().clone();
    cx.spawn(async move |this, cx| {
        let picked = match picker.await {
            Ok(Ok(Some(paths))) => paths.into_iter().next(),
            _ => None,
        };
        let Some(path) = picked else { return };
        let result = executor.spawn(async move { upload(&path) }).await;
        let _ = this.update(cx, |_, cx| {
            with_ai_store(eid, |s| {
                let Some(editor) = s.editor.as_mut().filter(|e| e.provider_id == editing) else {
                    return;
                };
                match result {
                    Ok(uri) => {
                        editor.icon_data_url = uri;
                        editor.icon_id.clear();
                        editor.icon_error = None;
                    }
                    Err(error) => editor.icon_error = Some(error),
                }
            });
            cx.notify();
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::AppAssets;
    #[::core::prelude::v1::test]
    fn provider_art_resolves_for_every_preset_and_user_upload_is_centered_webp() {
        for preset in AiProviderId::ALL {
            let (path, _, _) = brand(*preset, None);
            assert!(AppAssets.load(path).unwrap().is_some(), "{path}");
        }
        for icon in super::super::BUILTIN_PROVIDER_ICONS {
            let (path, _, _) = brand(AiProviderId::Custom, Some(icon.id));
            assert!(AppAssets.load(path).unwrap().is_some(), "{path}");
        }
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("example.png");
        image::RgbaImage::from_pixel(26, 13, image::Rgba([0, 255, 0, 255]))
            .save(&file)
            .unwrap();
        let uri = upload(&file).unwrap();
        let bytes =
            decode_base64_standard(uri.strip_prefix("data:image/webp;base64,").unwrap()).unwrap();
        let decoded = image::load_from_memory(&bytes).unwrap().to_rgba8();
        assert_eq!(decoded.dimensions(), (64, 64));
        assert_eq!(decoded.get_pixel(0, 0).0[3], 0);
        assert_eq!(decoded.get_pixel(32, 32).0[3], 255);
        assert!(decoded.get_pixel(32, 32).0[1] > 245);
        assert!(uploaded_image(&uri).is_some());
        assert!(uploaded_image("https://example.invalid/icon.png").is_none());
        std::fs::write(&file, b"not an image").unwrap();
        assert!(upload(&file).is_err());
        std::fs::write(&file, vec![0; MAX_UPLOAD + 1]).unwrap();
        assert!(upload(&file).is_err());
    }
}
