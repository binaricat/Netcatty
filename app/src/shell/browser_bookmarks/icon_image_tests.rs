use super::read_bookmark_image;
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, ImageFormat, RgbImage, Rgba, RgbaImage};
use std::{fs, io::Cursor, path::Path};

fn png(path: &Path) -> DynamicImage {
    let url = read_bookmark_image(path).unwrap();
    let bytes = STANDARD
        .decode(url.strip_prefix("data:image/png;base64,").unwrap())
        .unwrap();
    image::load_from_memory(&bytes).unwrap()
}

#[test]
fn uploaded_icon_uses_exif_orientation_before_persisting_a_thumbnail() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("camera.JPG");
    let mut bytes = Cursor::new(Vec::new());
    RgbImage::from_fn(240, 120, |x, _| {
        image::Rgb(if x < 120 { [255, 0, 0] } else { [0, 0, 255] })
    })
    .write_to(&mut bytes, ImageFormat::Jpeg)
    .unwrap();
    // JPEG APP1, little-endian Exif IFD with one SHORT Orientation = 6.
    let mut bytes = bytes.into_inner();
    let exif = b"\xff\xe1\x00\x22Exif\0\0II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
    bytes.splice(2..2, exif.iter().copied());
    fs::write(&path, bytes).unwrap();
    let image = png(&path).into_rgb8();
    assert_eq!(image.dimensions(), (48, 96));
    assert!(image.get_pixel(20, 10)[0] > 230);
    assert!(image.get_pixel(20, 80)[2] > 230);
}

#[test]
fn uploaded_icon_does_not_bleed_hidden_colors_at_transparent_edges() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("edges.png");
    RgbaImage::from_fn(192, 2, |x, _| {
        Rgba(if x % 2 == 0 {
            [255, 0, 0, 255]
        } else {
            [0, 0, 255, 0]
        })
    })
    .save(&path)
    .unwrap();
    let image = png(&path).into_rgba8();
    assert_eq!(image.dimensions(), (96, 1));
    let [red, green, blue, alpha] = image.get_pixel(48, 0).0;
    assert_eq!([red, green, blue], [255, 0, 0]);
    assert!((126..=129).contains(&alpha));
}

#[test]
fn uploaded_icon_respects_inclusive_size_and_dimension_boundaries() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("size.png");
    RgbaImage::new(128, 12).save(&path).unwrap();
    let mut bytes = fs::read(&path).unwrap();
    bytes.resize(64 * 1024, 0);
    fs::write(&path, &bytes).unwrap();
    assert_eq!(
        read_bookmark_image(&path).unwrap(),
        format!("data:image/png;base64,{}", STANDARD.encode(&bytes))
    );
    for size in [64 * 1024 + 1, 5 * 1024 * 1024] {
        bytes.resize(size, 0);
        fs::write(&path, &bytes).unwrap();
        let image = png(&path);
        assert_eq!((image.width(), image.height()), (96, 9));
    }
    bytes.push(0);
    fs::write(&path, bytes).unwrap();
    assert_eq!(
        read_bookmark_image(&path),
        Err("terminal.browser.iconError.file-size")
    );
    RgbaImage::new(129, 1).save(&path).unwrap();
    let image = png(&path);
    assert_eq!((image.width(), image.height()), (96, 1));
}
