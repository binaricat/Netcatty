use image::{GrayImage, ImageReader};
use std::path::Path;

pub(super) fn read(path: &Path) -> Result<String, &'static str> {
    const INVALID: &str = "hostDetails.totp.error.invalid";
    const NOT_FOUND: &str = "hostDetails.totp.error.notFound";
    let mut pixels = ImageReader::open(path)
        .and_then(ImageReader::with_guessed_format)
        .map_err(|_| INVALID)?
        .decode()
        .map_err(|_| INVALID)?
        .into_luma8();
    let mut decoder = quircs::Quirc::default();
    // jsQR searches the original and inverted image and can decode a mirrored grid.
    for inverted in [false, true] {
        if inverted {
            image::imageops::invert(&mut pixels);
        }
        if let Some(text) = identify(&mut decoder, &pixels) {
            return Ok(text);
        }
    }
    Err(NOT_FOUND)
}

fn identify(decoder: &mut quircs::Quirc, pixels: &GrayImage) -> Option<String> {
    fn decode(decoder: &mut quircs::Quirc, image: &GrayImage) -> (bool, Option<String>) {
        let mut found_grid = false;
        let text = decoder
            .identify(image.width() as usize, image.height() as usize, image)
            .flatten()
            .find_map(|grid| {
                found_grid = true;
                let data = grid.decode().ok()?;
                String::from_utf8(data.payload)
                    .ok()
                    .filter(|s| !s.is_empty())
            });
        (found_grid, text)
    }
    let (found_grid, text) = decode(decoder, pixels);
    if text.is_some() || !found_grid {
        return text;
    }
    decode(decoder, &image::imageops::flip_horizontal(pixels)).1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn normal_inverted_mirrored_and_damaged_images() {
        let dir = tempfile::tempdir().unwrap();
        let src = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../scripts/test-lab/fixtures/authenticator-qr.png");
        let expected = "otpauth://totp/Example:alice?secret=JBSWY3DPEHPK3PXP&issuer=Example";
        assert_eq!(read(&src).as_deref(), Ok(expected));
        let pixels = image::open(src).unwrap().into_luma8();
        let path = dir.path().join("renamed.image");
        for mut variant in [
            pixels.clone(),
            image::imageops::flip_horizontal(&pixels),
            image::imageops::rotate90(&pixels),
        ] {
            for invert in [false, true] {
                if invert {
                    image::imageops::invert(&mut variant);
                }
                variant
                    .save_with_format(&path, image::ImageFormat::Png)
                    .unwrap();
                assert_eq!(read(&path).as_deref(), Ok(expected));
            }
        }
        GrayImage::new(192, 94)
            .save_with_format(&path, image::ImageFormat::Png)
            .unwrap();
        assert_eq!(read(&path), Err("hostDetails.totp.error.notFound"));
        std::fs::write(&path, b"damaged fixture").unwrap();
        assert_eq!(read(&path), Err("hostDetails.totp.error.invalid"));
    }
}
