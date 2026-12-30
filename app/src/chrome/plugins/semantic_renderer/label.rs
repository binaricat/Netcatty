//! Font fallback for plugin labels. Use the same face for measuring and painting.
use super::*;

#[cfg(target_os = "macos")]
mod long_line;
mod paragraph;
mod rotated;
use paragraph::Wrap;
use unicode_segmentation::UnicodeSegmentation;

// With normal whitespace, collapse only CSS spaces,
// preserving non-breaking spaces and keeping the original text for copying.
fn collapse_spaces(text: SharedString) -> SharedString {
    let space = [' ', '\t', '\r', '\n', '\x0c'];
    if !text.starts_with(space)
        && !text.ends_with(space)
        && !text.contains(['\t', '\r', '\n', '\x0c'])
        && !text.contains("  ")
    {
        return text;
    }
    let mut out = String::with_capacity(text.len());
    for part in text.split(space).filter(|s| !s.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(part);
    }
    out.into()
}

pub(super) fn localized(_text: &str, _cx: &App) -> bool {
    #[cfg(target_os = "macos")]
    {
        !_text.is_ascii()
            && netcatty_ui::i18n::Messages::current(_cx).locale() == "zh-CN"
            && _text.chars().any(chinese)
    }
    #[cfg(not(target_os = "macos"))]
    false
}

// Use the same fallback runs for the intrinsic advance and the painted line.
// In particular, the macOS system font can compress CJK glyphs.
pub(super) fn runs(text: &str, style: &TextStyle, _localized: bool) -> Vec<TextRun> {
    #[cfg(target_os = "macos")]
    if _localized
        && matches!(
            style.font_family.as_ref(),
            ".SystemUIFont" | "Mona Sans" | "Arial"
        )
    {
        if let Some(runs) = chinese_runs(text, style) {
            return runs;
        }
    }
    vec![style.to_run(text.len())]
}

pub(super) fn content(text: SharedString, p: &Value, _cx: &App) -> AnyElement {
    let break_all = p["breakAll"] == true && p["noWrap"] != true && p["truncate"] != true;
    let pre_wrap = p["preWrap"] == true && p["noWrap"] != true && p["truncate"] != true;
    // Bound custom shaping to the semantic text limit. Other labels keep
    // their previous fast path. Do not allocate one layout per hard line.
    let over_limit = if pre_wrap || break_all {
        text.len() > 131_072 && text.chars().take(131_073).count() > 131_072
    } else {
        text.len() > 8192
    };
    if over_limit {
        return text.into_any_element();
    }
    let text = if pre_wrap {
        // DOM text nodes ignore standalone CR and form-feed. CRLF still
        // contains its single mandatory LF.
        if text.contains(['\r', '\x0c']) {
            text.replace(['\r', '\x0c'], "").into()
        } else {
            text
        }
    } else if break_all {
        collapse_spaces(text)
    } else {
        text
    };
    if text.is_empty() || (!pre_wrap && text.contains(['\r', '\n', '\t'])) {
        return text.into_any_element();
    }
    if let Some(label) = rotated::content(&text, p) {
        return label;
    }
    // Flowing monospace labels need the same fractional advances as body
    // text. Rounding each metric up pushes preceding siblings out of place.
    if !pre_wrap && !break_all && string(p, "variant") == "code" {
        return text.into_any_element();
    }
    let localized = localized(&text, _cx);
    let wrap = if p["noWrap"] == true || p["truncate"] == true {
        Wrap::None
    } else if break_all {
        Wrap::All
    } else if p["breakWord"] == true {
        Wrap::Emergency
    } else {
        Wrap::Normal
    };
    let spacing = px(number(p, "letterSpacingPx", 0.));
    if localized || p["truncate"] == true || spacing != px(0.) || wrap != Wrap::None {
        return Label {
            text,
            localized,
            pre_wrap,
            ellipsis: p["truncate"] == true,
            spacing,
            wrap,
        }
        .into_any_element();
    }
    text.into_any_element()
}

#[cfg(target_os = "macos")]
fn chinese(c: char) -> bool {
    matches!(c as u32, 0x3000..=0x303f | 0x3400..=0x4dbf | 0x4e00..=0x9fff
        | 0xf900..=0xfaff | 0xff01..=0xff60 | 0x20000..=0x323af)
}

#[derive(IntoElement)]
struct Label {
    text: SharedString,
    localized: bool,
    pre_wrap: bool,
    ellipsis: bool,
    spacing: Pixels,
    wrap: Wrap,
}

impl RenderOnce for Label {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let style = window.text_style();
        let runs = runs(&self.text, &style, self.localized);
        if self.ellipsis
            || (style.text_overflow.is_none()
                && (self.wrap != Wrap::None || self.spacing != px(0.)))
        {
            let font_size = style.font_size.to_pixels(window.rem_size());
            let height = style
                .line_height
                .to_pixels(style.font_size, window.rem_size());
            // GPUI measures and paints the same snapped single-line height.
            // Keep untruncated text on its original baseline.
            let height = if self.ellipsis {
                window.pixel_snap(height)
            } else {
                height
            };
            // Shape one contiguous buffer. A one-byte space keeps offsets
            // intact while tabs and LF are handled by paragraph layout.
            let shape_text = if self.pre_wrap && self.text.contains(['\n', '\t']) {
                self.text.replace(['\n', '\t'], " ").into()
            } else {
                self.text.clone()
            };
            let line = window
                .text_system()
                .shape_line(shape_text, font_size, &runs, None);
            #[cfg(target_os = "macos")]
            let line = long_line::joined(line, &runs, window);
            let wrap = if style.white_space == WhiteSpace::Normal {
                self.wrap
            } else {
                Wrap::None
            };
            let paragraph = if self.pre_wrap {
                paragraph::Paragraph::preserved(line, height, self.spacing, wrap, &self.text)
            } else {
                paragraph::Paragraph::new(line, height, self.spacing, wrap)
            };
            if let Some(p) = paragraph {
                return p.with_ellipsis(self.ellipsis).into_any_element();
            }
        }
        StyledText::new(self.text)
            .with_runs(runs)
            .into_any_element()
    }
}

// A system-font fallback on macOS compresses punctuation and scales ideographs.
// Use full advances for the same Simplified Chinese runs as the browser.
#[cfg(target_os = "macos")]
fn chinese_runs(text: &str, style: &TextStyle) -> Option<Vec<TextRun>> {
    let mut runs: Vec<TextRun> = Vec::new();
    let mut previous = None;
    for cluster in text.graphemes(true) {
        let c = cluster.chars().next()?;
        if matches!(c as u32, 0x3040..=0x30ff | 0xac00..=0xd7af) {
            return None;
        }
        let use_cjk = chinese(c);
        if Some(use_cjk) == previous {
            runs.last_mut()?.len += cluster.len();
        } else {
            // Avoid expanding adversarial alternating scripts into a large
            // number of runs. The ordinary fallback remains available.
            if runs.len() == 128 {
                return None;
            }
            let mut run = style.to_run(cluster.len());
            if use_cjk {
                run.font.family = "PingFang SC".into();
                // A weight chosen to resolve a system font must not select
                // a different weight in a separate fallback family.
                if run.font.weight.0 == FontWeight::MEDIUM.0 + 1. {
                    run.font.weight = FontWeight::MEDIUM;
                }
            }
            runs.push(run);
            previous = Some(use_cjk);
        }
    }
    Some(runs)
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn mixed_text_preserves_graphemes_and_limits_run_count() {
        let style = TextStyle::default();
        let text = "笔记、Cafe\u{301}📒你好";
        let runs = chinese_runs(text, &style).unwrap();
        assert_eq!(runs.len(), 3);
        assert_eq!(runs[0].len, "笔记、".len());
        assert_eq!(runs[1].len, "Cafe\u{301}📒".len());
        assert_eq!(runs[2].len, "你好".len());
        assert_eq!(runs[0].font.family.as_ref(), "PingFang SC");
        assert_eq!(runs[1].font.family, style.font_family);
        assert!(chinese_runs("こんにちは、世界", &style).is_none());
        assert!(chinese_runs(&"A中".repeat(100), &style).is_none());
    }
}
