use crate::chrome::toolbar_customization::{Change, Placement};
use serde_json::{json, Value};

pub(crate) const DEFAULTS: [&str; 13] = [
    "bookmark",
    "goToTerminalCwd",
    "locatePathInTerminal",
    "followTerminalCwd",
    "copyPath",
    "viewMode",
    "listDensity",
    "filter",
    "encoding",
    "newFolder",
    "newFile",
    "showHidden",
    "refresh",
];

pub(crate) fn order(raw: &Value) -> Vec<String> {
    let mut order = Vec::new();
    for key in raw
        .as_array()
        .or_else(|| raw["order"].as_array())
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .chain(DEFAULTS)
    {
        if !order.iter().any(|id| id == key) {
            order.push(key.to_owned());
        }
    }
    order
}

pub(crate) fn update(raw: &Value, change: Change, available: &[&str]) -> Value {
    let mut placement = raw["placement"].as_object().cloned().unwrap_or_default();
    let mut order = order(raw);
    // The shared layout includes paired terminal actions. Do not move
    // unavailable tools when reordering visible ones, but reset all 13.
    match change {
        Change::Move(key, later) => {
            let positions: Vec<_> = order
                .iter()
                .enumerate()
                .filter_map(|(i, id)| available.contains(&id.as_str()).then_some(i))
                .collect();
            if let Some(i) = positions.iter().position(|&pos| order[pos] == key) {
                if let Some(j) = i
                    .checked_add_signed(if later { 1 } else { -1 })
                    .and_then(|j| positions.get(j))
                {
                    order.swap(positions[i], *j);
                }
            }
        }
        Change::Set(key, value) => {
            if key != "refresh" || value != Placement::Hide {
                placement.insert(key.into(), value.id().into());
            }
        }
        Change::Reset => {
            let mut defaults = DEFAULTS.into_iter();
            for id in &mut order {
                if DEFAULTS.contains(&id.as_str()) {
                    placement.remove(id);
                    *id = defaults.next().unwrap().to_owned();
                }
            }
        }
    }
    if placement.get("refresh").and_then(Value::as_str) == Some("hide") {
        placement.remove("refresh");
    }
    json!({"order":order,"placement":placement})
}
