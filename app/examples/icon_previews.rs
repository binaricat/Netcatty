//! Regenerate the small settings resources from the platform-neutral originals.
//! cargo run --offline --locked -p netcatty-gpui --example icon_previews
use image::{ImageFormat, imageops::FilterType};
use std::{fs, path::Path};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let variants = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/brand/variants");
    let previews = variants.join("previews");
    fs::create_dir_all(&previews)?;
    for entry in fs::read_dir(variants)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("png") {
            continue;
        }
        let original = image::open(&path)?;
        assert_eq!((original.width(), original.height()), (1024, 1024));
        // Keep translucent edges free of the transparent pixels' background color.
        let mut pixels = original.into_rgba32f();
        for pixel in pixels.pixels_mut() {
            let alpha = pixel[3];
            for channel in &mut pixel.0[..3] {
                *channel *= alpha;
            }
        }
        let mut small = image::imageops::resize(&pixels, 128, 128, FilterType::Lanczos3);
        for pixel in small.pixels_mut() {
            let alpha = pixel[3];
            if alpha > 0.0 {
                for channel in &mut pixel.0[..3] {
                    *channel /= alpha;
                }
            }
        }
        image::DynamicImage::ImageRgba32F(small)
            .into_rgba8()
            .save_with_format(previews.join(entry.file_name()), ImageFormat::Png)?;
    }
    Ok(())
}
