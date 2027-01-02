//! A bad number is not an absent override. Keep its JSON on the wire, and
//! expose zero (never an inferred SSH port) to the editor until corrected.
use super::*;
use serde_json::json;

const PORT: &str = "gpuiInvalidPort";
const KIND: &str = "gpuiInvalidProxyType";
const BLOCK: &str = "gpuiUnresolvedRoute";
pub(crate) const STRING_PORT: &str = "gpuiStringPort";
pub(crate) const STRING_REMOTE: &str = "gpuiStringRemotePort";

fn decimal(value: &Value) -> Option<u16> {
    let text = value.as_str()?;
    text.bytes().all(|b| b.is_ascii_digit()).then(|| text.parse().ok()).flatten()
}

pub(crate) fn numeric_port(row: &mut Value, key: &str) {
    let Some(number) = decimal(&row[key]) else { return };
    let marker = if key == "remotePort" { STRING_REMOTE } else { STRING_PORT };
    row[marker] = row[key].clone();
    row[key] = number.into();
}

pub(crate) fn port(row: &mut Value, key: &str) {
    numeric_port(row, key);
    let Some(v) = row.get(key) else { return };
    if v.is_null() || v.as_u64().is_some_and(|n| n <= 65535) || row.get(PORT).is_some() { return; }
    // Never hide a nested credential in a non-secret extension.
    if !(v.is_number() || v.is_string() || v.is_boolean() || v.as_object().is_some_and(|o| o.values().all(|x| x.is_number() || x.is_boolean()))) { return; }
    row[PORT] = v.clone();
    row[key] = 0.into();
}

pub(crate) fn proxy(row: &mut Value) {
    if !row.is_object() { return; }
    port(row, "port");
    if row["type"].as_str().is_some_and(|s| !matches!(s, "http" | "socks5" | "command" | "openvpn"))
        && row.get(KIND).is_none() && (row["command"].is_null() || row["command"] == "")
    {
        row[KIND] = row["type"].clone();
        // Even a consumer that overlooks the marker cannot use the typed
        // placeholder as a working HTTP endpoint.
        if row.get(PORT).is_none() && row["port"].is_u64() {
            row[PORT] = row["port"].clone();
            row["port"] = 0.into();
        }
        row["type"] = "http".into();
        row.as_object_mut().unwrap().entry("host").or_insert(json!(""));
        row.as_object_mut().unwrap().entry("port").or_insert(json!(0));
    }
}

pub(crate) fn host(row: &mut Value) {
    if row["protocol"] != "serial" { port(row, "port"); }
    if let Some(config) = row.get_mut("proxyConfig") { proxy(config); }
}

fn restore(row: &mut Value, key: &str) {
    let Some(obj) = row.as_object_mut() else { return };
    obj.remove(BLOCK);
    let original = obj.remove(PORT);
    if let Some(value) = &original {
        if obj.get(key) == Some(&json!(0)) { obj.insert(key.into(), value.clone()); }
    }
    for (marker, field) in [(STRING_PORT, key), (STRING_REMOTE, "remotePort")] {
        if let Some(text) = obj.remove(marker) {
            if decimal(&text).is_some_and(|n| obj.get(field) == Some(&json!(n))) {
                obj.insert(field.into(), text);
            }
        }
    }
    if let Some(kind) = obj.remove(KIND) {
        if obj.get("type") == Some(&json!("http")) {
            obj.insert("type".into(), kind);
            if obj.get("host") == Some(&json!("")) { obj.remove("host"); }
            if original.is_none() && obj.get("port") == Some(&json!(0)) { obj.remove("port"); }
        }
    }
}

pub(super) fn write<S: SerializeMap, T: Serialize>(map: &mut S, name: &str, rows: &[T], special: bool) -> Result<(), S::Error> {
    if !special { return map.serialize_entry(name, rows); }
    let mut values = serde_json::to_value(rows).map_err(serde::ser::Error::custom)?;
    for row in values.as_array_mut().unwrap() {
        restore(row, if name == "portForwardingRules" { "localPort" } else { "port" });
        if let Some(config) = row.get_mut(if name == "proxyProfiles" { "config" } else { "proxyConfig" }) {
            restore(config, "port");
        }
    }
    map.serialize_entry(name, &values)
}

pub(crate) fn invalid(config: &crate::models::ProxyConfig) -> bool {
    config.extras.contains_key(KIND) || config.extras.contains_key(PORT)
}

pub(super) fn special(config: &crate::models::ProxyConfig) -> bool {
    invalid(config) || config.extras.contains_key(STRING_PORT)
}

impl Host {
    pub fn desktop_execution_error(&self) -> Option<&'static str> {
        if self.extras.contains_key("gpuiUnverifiedHost") {
            Some("The original connection or credentials could not be verified. No connection was started.")
        } else if self.extras.contains_key(PORT) {
            Some("Enter a valid host port (1–65535) before connecting.")
        } else if self.proxy_config.as_ref().is_some_and(invalid) {
            Some("The saved proxy type or port is invalid. Correct the proxy before connecting.")
        } else if self.extras.contains_key(BLOCK) {
            Some("A proxy or jump host on this route needs a valid configuration before connecting.")
        } else { None }
    }
}

impl SyncPayload {
    pub fn refresh_desktop_routes(&mut self) {
        use std::collections::HashSet;
        let broken: HashSet<_> = self.proxy_profiles.iter().filter(|p| invalid(&p.config)).map(|p| p.id.as_str()).collect();
        let mut blocked = HashSet::new();
        for h in &mut self.hosts {
            h.extras.remove(BLOCK);
            if h.desktop_execution_error().is_some() { blocked.insert(h.id.clone()); }
        }
        if broken.is_empty() && blocked.is_empty() && !self.group_configs.iter().any(|g| g.proxy_config.as_ref().is_some_and(invalid)) { return; }
        let mut dependents: HashMap<String,Vec<usize>> = HashMap::new();
        for (i,h) in self.hosts.iter_mut().enumerate() {
            let resolved = crate::host_tree::resolve_effective_host(h, &self.group_configs, None);
            let route = &resolved.host;
            if match resolved.effective_proxy {
                Some(crate::models::ProxySelection::Profile(id)) => broken.contains(id.as_str()),
                Some(crate::models::ProxySelection::Inline(config)) => invalid(&config),
                None => false,
            } {
                h.extras.insert(BLOCK.into(), true.into());
                blocked.insert(h.id.clone());
            }
            if let Some(chain) = &route.host_chain {
                for id in &chain.host_ids { dependents.entry(id.clone()).or_default().push(i); }
            }
        }
        let mut pending: Vec<_> = blocked.iter().cloned().collect();
        while let Some(id) = pending.pop() {
            for &idx in dependents.get(&id).into_iter().flatten() {
                let h = &mut self.hosts[idx];
                if blocked.insert(h.id.clone()) {
                    pending.push(h.id.clone());
                    h.extras.insert(BLOCK.into(), true.into());
                }
            }
        }
    }
}
