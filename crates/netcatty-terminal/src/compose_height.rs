//! Docked composer height is shared across sessions and persisted on mouse release.
use gpui_kit::Global;
use std::rc::Rc;

pub struct ComposeHeight {
    pub pixels: f32,
    pub save: Rc<dyn Fn(f32) -> Result<(), String>>,
}

impl Global for ComposeHeight {}

/// Read a numeric profile setting using the Electron localStorage adapter's base-10 integer semantics.
pub fn parse_stored_integer(value: &serde_json::Value) -> Option<f64> {
    match value {
        serde_json::Value::Number(number) => number.as_f64().map(f64::trunc),
        serde_json::Value::String(text) => {
            let text = text.trim_start_matches(|c: char| {
                (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
            });
            let sign = usize::from(text.starts_with(['+', '-']));
            let digits = text.as_bytes()[sign..]
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .count();
            text[..sign + digits].parse::<f64>().ok()
        }
        _ => None,
    }
}

pub fn restored_compose_height(value: Option<&serde_json::Value>) -> f32 {
    use crate::engine::{
        COMPOSE_BAR_DEFAULT_HEIGHT, COMPOSE_BAR_MAX_HEIGHT, COMPOSE_BAR_MIN_HEIGHT,
    };

    value.and_then(parse_stored_integer)
        .map(|n| {
            n.clamp(f64::from(COMPOSE_BAR_MIN_HEIGHT), f64::from(COMPOSE_BAR_MAX_HEIGHT)) as f32
        })
        .unwrap_or(COMPOSE_BAR_DEFAULT_HEIGHT)
}
