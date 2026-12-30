use super::*;
use crate::engine::TerminalEngine;
use gpui_kit::RenderGlyphParams;
use std::borrow::Cow;

#[test]
#[ignore = "requires a Windows desktop with DirectWrite and DirectX"]
fn terminal_bold_uses_bundled_semibold_pixels() {
    let platform = gpui_kit::platform::current_platform(false);
    let text = platform.text_system();
    let fonts = ["Regular", "Medium", "SemiBold", "Bold"].map(|face| {
        let path = format!(
            "{}/../../app/assets/fonts/JetBrainsMono-{face}.ttf",
            env!("CARGO_MANIFEST_DIR")
        );
        Cow::Owned(std::fs::read(path).unwrap())
    });
    text.add_fonts(fonts.into()).unwrap();
    let engine = TerminalEngine::new(20, 3, 100);
    engine.feed_bytes(b"H\x1b[1mH\x1b[0mH");
    let mut element = TerminalElement::new(
        "weight",
        engine.snapshot(false),
        crate::themes::default_dark_theme().palette(),
        TerminalConfig {
            font_family: "JetBrains Mono".into(),
            ..Default::default()
        },
        vec![],
        Arc::from([]),
        0,
        None,
        false,
        Default::default(),
        None,
    );
    let raster = |font: Font| {
        let font_id = text.font_id(&font).unwrap();
        let line = text.layout_line("HM08am", px(32.), &[gpui_kit::FontRun { len: 6, font_id }]);
        assert_eq!(line.runs.len(), 1);
        let font_id = line.runs[0].font_id;
        let width = text
            .typographic_bounds(font_id, text.glyph_for_char(font_id, 'H').unwrap())
            .unwrap()
            .size
            .width;
        eprintln!("{} {} shaped H {width}", font.family, font.weight.0);
        let mut mask = Vec::new();
        for ch in "HM08am".chars() {
            let params = RenderGlyphParams {
                font_id,
                glyph_id: text.glyph_for_char(font_id, ch).unwrap(),
                font_size: px(32.),
                subpixel_variant: point(0, 0),
                scale_factor: 1.,
                is_emoji: false,
                subpixel_rendering: false,
                dilation: 0,
            };
            let bounds = text.glyph_raster_bounds(&params).unwrap();
            mask.extend(text.rasterize_glyph(&params, bounds).unwrap().1);
        }
        mask
    };
    let reference = [400, 500, 600, 700].map(|weight| {
        let mut font = element.base_font(false, false);
        font.weight = FontWeight(weight as f32);
        raster(font)
    });
    let ink = reference
        .each_ref()
        .map(|mask| mask.iter().map(|&v| u64::from(v)).sum::<u64>());
    eprintln!("DirectWrite 400/500/600/700 coverage: {ink:?}");
    for (normal, desired, expected) in [
        (400, 900, [0, 2, 0]),
        (400, 500, [0, 1, 0]),
        (600, 900, [2, 2, 2]),
    ] {
        element.config.font_weight = normal;
        element.config.font_weight_bold = desired;
        for (col, index) in expected.into_iter().enumerate() {
            let cell = &element.snapshot.visible_rows[0].cells[col];
            let mask = raster(element.base_font(cell.flags.contains(CellFlags::BOLD), false));
            assert!(
                mask == reference[index],
                "normal={normal} bold={desired} col={col}"
            );
        }
    }
    assert!(
        ink[0] > 0 && ink.windows(2).all(|pair| pair[0] < pair[1]),
        "bundled weights must produce distinct increasing glyph coverage: {ink:?}"
    );
}
