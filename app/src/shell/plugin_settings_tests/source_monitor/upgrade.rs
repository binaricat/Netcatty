use serde_json::{json, Value};
use std::{
    fs,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

fn load(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn read(store: &Value, key: &str) -> Value {
    serde_json::from_str(store[key].as_str().unwrap()).unwrap()
}

// The original window issued the binding and pinned it. Add historical data
// only while the disposable profile's worker is stopped.
pub(super) fn seed(path: &Path) -> String {
    let mut store = load(path);
    let mut panels = read(&store, "monitor:panels");
    let id = panels[0]["hostIds"][0].as_str().unwrap().to_owned();
    assert!(id.starts_with("hb_"));
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    panels[0]["compareHostIds"] = json!([id]);
    let mut second = panels[0].clone();
    second["id"] = json!("secondary");
    second["name"] = json!("Continuity");
    second["description"] = json!("Recovery panel");
    panels.as_array_mut().unwrap().push(second);
    for (key, value) in [
        ("monitor:panels", panels),
        (
            "monitor:healthChecks",
            json!([{"id":"probe","name":"SSH continuity","kind":"tcp","target":"localhost","port":22,"enabled":false,"hostId":id}]),
        ),
        (
            "monitor:mutes",
            json!([
                {"id":format!("mute:{id}:cpu:{now}"),"hostId":id,"metric":"cpu","expiresAt":now+3600000},
                {"id":format!("mute:all:disk:{now}"),"hostId":null,"metric":"disk","expiresAt":now+3600000}
            ]),
        ),
        (
            "monitor:alerts",
            json!([{"id":format!("{id}:cpu:{now}"),"hostId":id,"hostLabel":"Test east","metric":"cpu","severity":"warning","value":91,"threshold":90,"message":"CPU continuity","at":now,"resolvedAt":now+1,"acknowledged":true}]),
        ),
    ] {
        store[key] = Value::String(value.to_string());
    }
    fs::write(path, serde_json::to_vec(&store).unwrap()).unwrap();
    id
}

pub(super) fn check(path: &Path, previous: &str, changed: bool) -> String {
    let store = load(path);
    let panels = read(&store, "monitor:panels");
    let pins = read(&store, "monitor:pinned");
    let id = pins[0].as_str().unwrap();
    assert!(id.starts_with("hb_") && (id != previous) == changed);
    if changed {
        assert!(!store.to_string().contains(previous));
    }
    let hosts = read(&store, "monitor:hosts");
    assert!(hosts.as_object().unwrap().len() == 1 && hosts[id]["hostBindingToken"] == id);
    assert!(
        pins == json!([id])
            && panels.as_array().unwrap().len() == 2
            && panels[1]["id"] == "secondary"
    );
    for panel in panels.as_array().unwrap() {
        assert!(panel["hostIds"] == pins && panel["compareHostIds"] == pins);
    }
    let checks = read(&store, "monitor:healthChecks");
    assert!(
        checks.as_array().unwrap().len() == 1
            && checks[0]["hostId"] == id
            && checks[0]["enabled"] == false
            && checks[0]["port"] == 22
            && checks[0]["id"] == "probe"
    );
    let rules = read(&store, "monitor:mutes");
    assert!(
        rules.as_array().unwrap().len() == 2
            && rules[0]["hostId"] == id
            && rules[0]["id"]
                .as_str()
                .unwrap()
                .starts_with(&format!("mute:{id}:cpu:"))
    );
    assert!(
        rules[1]["hostId"].is_null()
            && rules[1]["id"]
                .as_str()
                .unwrap()
                .starts_with("mute:all:disk:")
    );
    let alerts = read(&store, "monitor:alerts");
    assert!(alerts.as_array().unwrap().iter().any(|a| a["hostId"] == id
        && a["acknowledged"] == true
        && a["resolvedAt"].is_number()
        && a["id"].as_str().unwrap().starts_with(&format!("{id}:cpu:"))));
    id.to_owned()
}

// All grants come from the native picker. Move the second one to a
// different panel while the original worker is disabled.
pub(super) fn split(path: &Path, mode: &super::Upgrade) {
    use super::Upgrade;
    let mut store = load(path);
    let mut panels = read(&store, "monitor:panels");
    let hosts = read(&store, "monitor:hosts");
    let other = panels[0]["hostIds"].as_array_mut().unwrap().remove(1);
    let first = panels[0]["hostIds"][0].as_str().unwrap();
    let second = other.as_str().unwrap();
    assert!(first != second);
    for key in ["label", "hostname", "port", "username", "protocol", "group"] {
        assert!(hosts[first][key] == hosts[second][key]);
    }
    if matches!(mode, Upgrade::Incomplete) {
        let mut legacy = hosts;
        assert_eq!(legacy[first].as_object_mut().unwrap().remove("port"), Some(json!(22)));
        store["monitor:hosts"] = Value::String(legacy.to_string());
    } else if matches!(mode, Upgrade::LegacyGroup) {
        // Old ungrouped records may omit the optional field. The duplicate
        // on the other panel retains the current host's explicit empty group.
        let mut legacy = hosts;
        for id in panels[0]["hostIds"].as_array().unwrap() {
            let record = legacy[id.as_str().unwrap()].as_object_mut().unwrap();
            assert_eq!(record.remove("group"), Some(json!("")));
        }
        assert_eq!(legacy[second]["group"], "");
        store["monitor:hosts"] = Value::String(legacy.to_string());
    }
    let mut panel = panels[0].clone();
    panel["id"] = json!("duplicate");
    panel["name"] = json!("Other panel");
    panel["hostIds"] = json!([other]);
    panels.as_array_mut().unwrap().push(panel);
    store["monitor:panels"] = Value::String(panels.to_string());
    fs::write(path, serde_json::to_vec(&store).unwrap()).unwrap();
    if !matches!(mode, Upgrade::Duplicate) {
        check_grants(path, &["mock-1", "mock-2", "mock-3"]);
    } else {
        check_grants(path, &["mock-1", "mock-2"]);
    }
}

pub(super) fn check_grants(path: &Path, expected: &[&str]) {
    let registry = load(&path.with_file_name("host-bindings.json"));
    let mut ids: Vec<_> = registry["entries"]
        .as_object()
        .unwrap()
        .values()
        .map(|entry| entry["id"].as_str().unwrap())
        .collect();
    ids.sort_unstable();
    assert!(ids == expected);
}

pub(super) fn only_west_changed(path: &Path, original: &Value) -> bool {
    let current = load(path);
    let old = read(original, "monitor:panels");
    let panels = read(&current, "monitor:panels");
    let west = panels[0]["hostIds"][1].as_str().unwrap();
    let previous = old[0]["hostIds"][1].as_str().unwrap();
    if previous == west {
        return false;
    }
    let mut expected = old.clone();
    expected[0]["hostIds"][1] = json!(west);
    assert!(panels == expected);
    assert!(current["monitor:pinned"] == original["monitor:pinned"]);
    let hosts = read(&current, "monitor:hosts");
    let before = read(original, "monitor:hosts");
    assert!(hosts.as_object().unwrap().len() == 3 && hosts.get(previous).is_none());
    assert!(hosts[west]["label"] == "Test west" && hosts[west]["hostBindingToken"] == west);
    for i in 0..2 {
        let east = old[i]["hostIds"][0].as_str().unwrap();
        assert!(hosts[east] == before[east]);
    }
    true
}
