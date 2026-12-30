//! Shared by native settings, desktop import, cloud preferences and terminal input.
use serde::{Deserialize, Deserializer};
use serde_json::Value;

pub const DEFAULT_SHIFT_ENTER_TEXT: &str = r"\e\r";

/// Default threshold: any paste of 2+ lines asks for confirmation (`domain/terminalPasteConfirm.ts:13`).
pub const MULTILINE_PASTE_CONFIRM_MIN_LINES_DEFAULT: usize = 2;
pub const MULTILINE_PASTE_CONFIRM_MIN_LINES_MIN: usize = 1;
pub const MULTILINE_PASTE_CONFIRM_MIN_LINES_MAX: usize = 1000;

pub(super) fn default_shift_enter_text() -> String {
    DEFAULT_SHIFT_ENTER_TEXT.into()
}

pub(super) fn default_multiline_paste_min_lines() -> u32 {
    MULTILINE_PASTE_CONFIRM_MIN_LINES_DEFAULT as u32
}

pub(super) fn read_shift_enter_text<'de, D: Deserializer<'de>>(de: D) -> Result<String, D::Error> {
    // Keep explicit strings including empty and legacy newlines. Only first-run
    // desktop adoption consults the old Electron migration marker.
    Ok(match Value::deserialize(de)? {
        Value::String(text) => text,
        _ => default_shift_enter_text(),
    })
}

pub(super) fn read_paste_lines<'de, D: Deserializer<'de>>(de: D) -> Result<u32, D::Error> {
    let value = Value::deserialize(de)?;
    Ok(normalize_multiline_paste_confirm_min_lines(value.as_f64()) as u32)
}

pub fn normalize_multiline_paste_confirm_min_lines(value: Option<f64>) -> usize {
    value
        .filter(|v| v.is_finite())
        .map_or(MULTILINE_PASTE_CONFIRM_MIN_LINES_DEFAULT, |n| {
            n.round().clamp(
                MULTILINE_PASTE_CONFIRM_MIN_LINES_MIN as f64,
                MULTILINE_PASTE_CONFIRM_MIN_LINES_MAX as f64,
            ) as usize
        })
}
