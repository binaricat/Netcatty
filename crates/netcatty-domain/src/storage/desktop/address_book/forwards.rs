//! Resolve forwarding targets before considering any automatic starts.
use super::{SyncPayload, Value, routes};
use crate::models::{PortForwardRule, PortForwardType};
use std::collections::HashMap;

fn valid_address(value: &str) -> bool {
    !value.is_empty()
        && !value
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '/' | '@' | '\\'))
}

// The Electron UI stores an empty destination on SOCKS rules. The native
// representation has no fixed destination. Strip only these sentinels and
// discard the previous process's live projection before decoding the rule.
#[cfg(any(target_os = "linux", windows, test))]
pub(in crate::storage::desktop) fn transfer_same_profile(
    payload: &mut SyncPayload,
    mut rows: Vec<Value>,
    confirm_start: impl FnOnce(usize) -> bool,
) -> usize {
    for row in rows.iter_mut().filter_map(Value::as_object_mut) {
        row.remove("status");
        row.remove("error");
        if row.get("type").is_some_and(|kind| kind == "dynamic") {
            if row.get("remoteHost").is_some_and(|host| host == "") {
                row.remove("remoteHost");
            }
            if row.get("remotePort").is_some_and(|port| port == 0) {
                row.remove("remotePort");
            }
        }
    }
    transfer_checked(payload, rows, confirm_start, true)
}

pub(in crate::storage::desktop) fn transfer(
    payload: &mut SyncPayload,
    rows: Vec<Value>,
    confirm_start: impl FnOnce(usize) -> bool,
) -> usize {
    transfer_checked(payload, rows, confirm_start, false)
}

fn transfer_checked(
    payload: &mut SyncPayload,
    rows: Vec<Value>,
    confirm_start: impl FnOnce(usize) -> bool,
    same_profile: bool,
) -> usize {
    let total = rows.len();
    let duplicates = routes::duplicates(&rows);
    let targets = payload
        .hosts
        .iter()
        .map(|host| (host.id.as_str(), host))
        .collect::<HashMap<_, _>>();
    let mut rules = rows
        .into_iter()
        .filter_map(|row| serde_json::from_value::<PortForwardRule>(row).ok())
        .filter(|r| {
            !r.id.trim().is_empty()
                && !duplicates.contains(&r.id)
                && r.extras.is_empty()
                && r.local_port != 0
                && valid_address(&r.bind_address)
                && r.remote_host.as_deref().is_none_or(valid_address)
                && (r.kind == PortForwardType::Dynamic
                    || (r.remote_host.is_some() && r.remote_port.is_some_and(|port| port > 0)))
        })
        .filter_map(|mut rule| {
            let id = rule.host_id.as_deref()?;
            match targets.get(id) {
                Some(host)
                    if host.serial_config.is_none()
                        && host.protocol.as_ref().is_none_or(|p| p.as_str() != "local") => {}
                // Electron can retain a rule after its host is deleted. Keep an
                // explicitly disabled rule editable, without binding it to another host.
                None if same_profile
                    && !id.trim().is_empty()
                    && rule.auto_start == Some(false)
                    && rule.auto_reconnect == Some(false) =>
                {
                    rule.host_id = None;
                }
                _ => return None,
            }
            Some(crate::credentials::to_persisted_port_forwarding_rule(&rule))
        })
        .collect::<Vec<_>>();
    // These can bind public interfaces and initiate SSH connections at launch.
    // Declining should still retain the editable rules and reconnect settings.
    let active = rules
        .iter()
        .filter(|rule| rule.auto_start == Some(true))
        .count();
    if active > 0 && (rules.len() != total || !confirm_start(active)) {
        for rule in &mut rules {
            if rule.auto_start == Some(true) {
                rule.auto_start = Some(false);
            }
        }
    }
    payload.port_forwarding_rules = rules;
    total - payload.port_forwarding_rules.len()
}
