//! Keep shaped glyphs attached to their VT cell, including wide characters and
//! combining marks. The native shaper supplies glyph selection and mark offsets.
use gpui_kit::{px, FontFeatures, LineLayout, Pixels, ShapedLine, SharedString, TextRun, Window};
use std::{ops::Range, sync::Arc};

#[derive(Clone, Copy)]
pub(super) struct CellStart {
    pub byte: usize,
    pub column: usize,
}

fn index_at(cells: &[CellStart], byte: usize) -> usize {
    cells.partition_point(|c| c.byte <= byte).saturating_sub(1)
}

fn max_ligature_span(device_cell_width: f32) -> usize {
    if device_cell_width.is_finite() && device_cell_width > 0. {
        12.min((480. / device_cell_width).floor() as usize)
    } else {
        12
    }
}

fn unsafe_ligatures(
    glyph_bytes: impl IntoIterator<Item = usize>,
    cells: &[CellStart],
    cap: usize,
) -> Vec<Range<usize>> {
    let mut starts = vec![false; cells.len()];
    starts[0] = true;
    starts[cells.len() - 1] = true;
    for byte in glyph_bytes {
        starts[index_at(cells, byte)] = true;
    }
    let mut result = Vec::new();
    let mut previous = 0;
    for (i, _) in starts
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(_, present)| **present)
    {
        if i > previous + 1 && cells[i].column - cells[previous].column > cap {
            result.push(cells[previous].byte..cells[i].byte);
        }
        previous = i;
    }
    result
}

fn disable_unsafe_ligatures(runs: &[TextRun], unsafe_ranges: &[Range<usize>]) -> Vec<TextRun> {
    let mut result = Vec::new();
    let mut run_start = 0;
    for run in runs {
        let end = run_start + run.len;
        let mut pos = run_start;
        for range in unsafe_ranges
            .iter()
            .filter(|r| r.start < end && run_start < r.end)
        {
            let start = pos.max(range.start);
            if start > pos {
                result.push(TextRun {
                    len: start - pos,
                    ..run.clone()
                });
            }
            let stop = range.end.min(end);
            let mut plain = run.clone();
            plain.len = stop - start;
            plain.font.features = FontFeatures::disable_ligatures();
            result.push(plain);
            pos = stop;
        }
        if pos < end {
            result.push(TextRun {
                len: end - pos,
                ..run.clone()
            });
        }
        run_start = end;
    }
    result
}

/// `cells` includes a final sentinel giving the full byte length and VT width.
pub(super) fn shape(
    window: &Window,
    text: String,
    font_size: Pixels,
    runs: &[TextRun],
    cells: &[CellStart],
    width: Pixels,
    ligatures: bool,
) -> ShapedLine {
    let text: SharedString = text.into();
    let mut line = window
        .text_system()
        .shape_line(text.clone(), font_size, runs, None);
    if ligatures {
        let cap = max_ligature_span(f32::from(width) * window.scale_factor());
        let glyph_bytes = line
            .runs
            .iter()
            .flat_map(|r| r.glyphs.iter().map(|g| g.index));
        let unsafe_ranges = unsafe_ligatures(glyph_bytes, cells, cap);
        if !unsafe_ranges.is_empty() {
            let safe_runs = disable_unsafe_ligatures(runs, &unsafe_ranges);
            line = window
                .text_system()
                .shape_line(text, font_size, &safe_runs, None);
        }
    }
    let mut anchors = vec![None; cells.len()];
    let mut changed = false;
    for glyph in line.runs.iter().flat_map(|r| &r.glyphs) {
        let index = index_at(cells, glyph.index);
        let native = *anchors[index].get_or_insert(glyph.position.x);
        changed |= (native - width * cells[index].column as f32).abs() > px(0.01);
    }
    let grid_width = width * cells.last().unwrap().column as f32;
    if changed || (line.width - grid_width).abs() > px(0.01) {
        let mut runs = line.runs.clone();
        for glyph in runs.iter_mut().flat_map(|r| &mut r.glyphs) {
            let index = index_at(cells, glyph.index);
            // Preserve the mark's position relative to the base glyph. Marks and
            // variation selectors consume no additional terminal columns.
            glyph.position.x += width * cells[index].column as f32 - anchors[index].unwrap();
        }
        *line = Arc::new(LineLayout {
            font_size: line.font_size,
            width: grid_width,
            ascent: line.ascent,
            descent: line.descent,
            len: line.len,
            runs,
        });
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn oversized_ligatures_do_not_disable_adjacent_short_ones() {
        let cells: Vec<_> = (0..=19).map(|i| CellStart { byte: i, column: i }).collect();
        assert_eq!(unsafe_ligatures([0, 2, 17, 18], &cells, 12), vec![2..17]);
        assert_eq!(
            unsafe_ligatures([0, 2, 17, 18], &cells, 1),
            vec![0..2, 2..17]
        );
        let run = TextRun {
            len: 19,
            font: gpui_kit::font("Menlo"),
            color: gpui_kit::rgb(0xffffff).into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let result = disable_unsafe_ligatures(std::slice::from_ref(&run), &[2..17]);
        assert_eq!(
            result.iter().map(|r| r.len).collect::<Vec<_>>(),
            vec![2, 15, 2]
        );
        assert_eq!(result[0].font.features, run.font.features);
        assert_eq!(result[1].font.features, FontFeatures::disable_ligatures());
        assert_eq!(result[2].font.features, run.font.features);
    }
    #[test]
    fn original_safe_ligature_cell_limit_tracks_native_scale() {
        assert_eq!(max_ligature_span(8.), 12);
        assert_eq!(max_ligature_span(64.), 7);
        assert_eq!(max_ligature_span(256.), 1);
        assert_eq!(max_ligature_span(f32::NAN), 12);
    }
}

#[cfg(all(test, feature = "ui-tests", target_os = "macos"))]
#[test]
fn native_fonts_keep_combining_marks_wide_cjk_and_proportional_text_on_the_vt_grid() {
    use crate::engine::TerminalEngine;
    let engine = TerminalEngine::new(32, 3, 100);
    let text = "W中e\u{301}i界Z";
    engine.feed_bytes(text.as_bytes());
    let snapshot = engine.snapshot(false);
    let row = &snapshot.visible_rows[0];
    let mut display = String::new();
    let mut cells = Vec::new();
    for (col_index, cell) in row.cells[..8].iter().enumerate() {
        if cell
            .flags
            .contains(alacritty_terminal::term::cell::Flags::WIDE_CHAR_SPACER)
        {
            continue;
        }
        cells.push(CellStart {
            byte: display.len(),
            column: col_index,
        });
        cell.append_text(&mut display);
    }
    cells.push(CellStart {
        byte: display.len(),
        column: 8,
    });
    assert_eq!(display, text, "terminal paint input lost a combining mark");
    let mut app = gpui_kit::TestAppContext::build_with_text_system(
        gpui_kit::TestDispatcher::new(0),
        None,
        Arc::new(gpui_apple::AppleTextSystem::new()),
    );
    app.add_empty_window().update(|win, _| {
        let run = TextRun {
            len: display.len(),
            font: gpui_kit::font("Helvetica"),
            color: gpui_kit::rgb(0xffffff).into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let natural = win.text_system().shape_line(
            display.clone().into(),
            px(16.),
            std::slice::from_ref(&run),
            None,
        );
        let shaped = shape(win, display.clone(), px(16.), &[run], &cells, px(12.), true);
        assert!((natural.width - shaped.width).abs() > px(1.));
        for (i, want_col) in [(0, 0), (1, 1), (4, 3), (7, 4), (8, 5), (11, 7)] {
            let drawn = shaped
                .runs
                .iter()
                .flat_map(|r| &r.glyphs)
                .find(|g| g.index == i)
                .unwrap_or_else(|| panic!("missing native glyph at {i}"));
            assert_eq!(
                drawn.position.x,
                px(want_col as f32 * 12.),
                "incorrect position for glyph at byte {i}"
            );
        }
        assert_eq!(shaped.width, px(96.));
    });
}

#[cfg(all(test, feature = "ui-tests", target_os = "macos"))]
#[test]
fn native_fallback_cluster_ids() {
    #[path = "../../../../app/src/mac_fonts.rs"]
    mod mac_fonts;
    use gpui_kit::font;
    let mut app = gpui_kit::TestAppContext::build_with_text_system(
        gpui_kit::TestDispatcher::new(0), None, Arc::new(gpui_apple::AppleTextSystem::new()));
    app.add_empty_window().update(|win, _| {
        let ts = win.text_system();
        let snapshot = ts.all_font_names();
        let catalog = |names: &[String]| netcatty_domain::appearance::available_terminal_fonts(names).into_iter().map(|f| f.name).collect::<Vec<_>>();
        let before = catalog(&snapshot);
        // CoreText skips families already installed on this Mac.
        let missing_families = ["Sarasa Mono SC", "Symbols Nerd Font Mono"].into_iter()
            .filter(|family| !snapshot.iter().any(|name| name.eq_ignore_ascii_case(family)))
            .count();
        let files = mac_fonts::register();
        assert_eq!(files.len(), missing_families);
        assert!(mac_fonts::register().is_empty());
        let after = catalog(&ts.all_font_names());
        println!("Notes {} -> {}, added {:?}", before.len(),after.len(),after.iter().filter(|f| !before.contains(f)).collect::<Vec<_>>());
        assert_eq!(before,catalog(&snapshot));
        ts.add_fonts(vec![
            std::borrow::Cow::Borrowed(include_bytes!("../../../../app/assets/fonts/SarasaMonoSC-Regular.ttf")),
            std::borrow::Cow::Borrowed(include_bytes!("../../../../app/assets/fonts/JetBrainsMono-Regular.ttf")),
            std::borrow::Cow::Borrowed(include_bytes!("../../../../app/assets/fonts/SymbolsNerdFontMono-Regular.ttf")),
        ]).unwrap();
        let text = "Ae\u{301}中\u{f120}😀Z";
        let cells = [(0,0),(1,1),(4,2),(7,4),(10,5),(14,7),(15,8)]
            .map(|(byte,column)| CellStart { byte, column });
        let primary = ts.resolve_font(&font("Helvetica"));
        let custom = ts.resolve_font(&font("Hiragino Sans GB"));
        let nerd = ts.resolve_font(&font("Symbols Nerd Font Mono"));
        let emoji = ts.resolve_font(&font("Apple Color Emoji"));
        let ping = ts.resolve_font(&font("PingFang SC"));
        let sarasa = ts.resolve_font(&font("Sarasa Mono SC"));
        println!("sarasa={sarasa:?} has 中={}",ts.advance(sarasa,px(16.),'中').is_ok());
        println!("primary={primary:?} custom={custom:?} nerd={nerd:?} emoji={emoji:?} ping={ping:?}");
        for ch in ['中','\u{f120}','😀'] {
            assert!(ts.advance(primary, px(16.), ch).is_err());
        }
        let probe = |family: Option<&str>| {
            let mut face = font("Helvetica");
            if let Some(name) = family {
                let mut config = super::TerminalConfig::default();
                config.font_family = "Helvetica".into();
                config.cjk_font_family = name.into();
                face.fallbacks = Some(if name == "AbsentOnly5118" || name == "Symbols Nerd Font Mono" {
                    gpui_kit::FontFallbacks::from_fonts(vec![name.to_owned()])
                } else { crate::themes::typography::fallback_stack(&config) });
            }
            let base = ts.resolve_font(&face);
            let run = TextRun { len: text.len(), font: face, color: gpui_kit::rgb(0xffffff).into(),
                background_color: None, underline: None, strikethrough: None };
            let line = shape(win, text.into(), px(16.), &[run], &cells, px(12.), true);
            let mut ids = [None; 6];
            for run in &line.runs {
                for g in &run.glyphs {
                    assert!(text.is_char_boundary(g.index));
                    let i = index_at(&cells, g.index);
                    println!("{family:?} {} {:?} {:?}",g.index,run.font_id,g.id);
                    if let Some(old) = ids[i].replace(run.font_id) { assert_eq!(old,run.font_id); }
                    if i == 4 { assert!(g.is_emoji); }
                }
            }
            let ids = ids.map(Option::unwrap);
            assert_eq!([ids[0],ids[1],ids[5]], [base;3]);
            ids
        };
        let system = probe(None);
        let symbols = probe(Some("Symbols Nerd Font Mono"));
        let missing = probe(Some("Absent5118"));
        let excluded = probe(Some("AbsentOnly5118"));
        assert_eq!(excluded[2..5],system[2..5]);
        assert_ne!(missing[2],excluded[2]);
        let chosen = probe(Some("Hiragino Sans GB"));
        let bundled = probe(Some("Sarasa Mono SC"));
        assert_eq!(system[2],ping);
        assert_ne!(system[2],primary);
        assert_ne!(system[2],custom);
        assert_eq!(missing[2..5],[sarasa,symbols[3],system[4]]);
        assert_eq!(chosen[2..5],[custom,symbols[3],system[4]]);
        assert_eq!(bundled[2],sarasa);
        assert_ne!(system[3],symbols[3]);
        assert!(ts.advance(symbols[3],px(16.),'\u{f120}').is_ok());
    });
}
