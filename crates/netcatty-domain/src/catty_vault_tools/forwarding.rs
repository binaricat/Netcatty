//! Catty's portForwardingAgentOps and vaultAgentBridgeClient wire contract.
use super::*;
use crate::models::next_forward_order;

pub fn forward_connection_changed(old: &PortForwardRule, new: &PortForwardRule) -> bool {
    old.kind != new.kind
        || old.local_port != new.local_port
        || old.remote_host != new.remote_host
        || old.remote_port != new.remote_port
        || old.bind_address != new.bind_address
        || old.host_id != new.host_id
}

// Never serialize arbitrary provider data or internal ordering metadata to the agent.
fn safe_rule(rule: &PortForwardRule) -> Value {
    let mut fields = json!({
        "id":rule.id, "label":rule.label, "type":rule.kind,
        "localPort":rule.local_port, "bindAddress":rule.bind_address,
        "remoteHost":rule.remote_host, "remotePort":rule.remote_port, "hostId":rule.host_id,
        "autoStart":rule.auto_start, "autoReconnect":rule.auto_reconnect, "status":rule.status,
        "error":rule.error, "createdAt":rule.created_at, "lastUsedAt":rule.last_used_at,
    });
    fields.as_object_mut().unwrap().retain(|_, v| !v.is_null());
    fields
}

pub(super) fn list(payload: &SyncPayload) -> Value {
    json!({"ok":true,"rules":payload.port_forwarding_rules.iter().map(safe_rule).collect::<Vec<_>>()})
}

fn port(args: &Value, name: &str, fallback: Option<u16>) -> Result<u16, String> {
    let parsed = match args.get(name).filter(|v| !v.is_null()) {
        None => fallback.map(f64::from),
        Some(v) => {
            let s = text(v);
            let s = s.trim();
            match s.get(..2) {
                Some("0x" | "0X") => u16::from_str_radix(&s[2..], 16).ok().map(f64::from),
                Some("0o" | "0O") => u16::from_str_radix(&s[2..], 8).ok().map(f64::from),
                Some("0b" | "0B") => u16::from_str_radix(&s[2..], 2).ok().map(f64::from),
                _ => s.parse::<f64>().ok(),
            }
        }
    };
    parsed
        .filter(|v| (1.0..=65535.0).contains(v) && v.fract() == 0.0)
        .map(|v| v as u16)
        .ok_or_else(|| format!("{name} must be an integer between 1 and 65535."))
}

fn toggle(args: &Value, name: &str) -> Result<Option<bool>, String> {
    let Some(value) = args.get(name) else {
        return Ok(None);
    };
    match text(value).trim().to_ascii_lowercase().as_str() {
        "true" | "yes" | "1" => Ok(Some(true)),
        "false" | "no" | "0" => Ok(Some(false)),
        _ => Err(format!("{name} must be true or false.")),
    }
}

fn build(
    payload: &SyncPayload,
    args: &Value,
    old: Option<&PortForwardRule>,
) -> Result<PortForwardRule, String> {
    let kind = match args.get("type").map(text).as_deref().map(str::trim) {
        Some("local") => Some(PortForwardType::Local),
        Some("remote") => Some(PortForwardType::Remote),
        Some("dynamic") => Some(PortForwardType::Dynamic),
        Some(_) => None,
        None => old.map(|r| r.kind),
    }
    .ok_or("type must be local, remote, or dynamic.")?;
    let local_port = port(args, "localPort", old.map(|r| r.local_port))?;
    let field = |name: &str, previous: Option<&str>| {
        args.get(name)
            .map(|v| text(v).trim().to_owned())
            .or_else(|| previous.map(str::to_owned))
    };
    let host_id = field("hostId", old.and_then(|r| r.host_id.as_deref())).unwrap_or_default();
    let host = payload
        .hosts
        .iter()
        .find(|h| !host_id.is_empty() && h.id == host_id)
        .ok_or_else(|| format!("Host \"{host_id}\" was not found."))?;
    let host = crate::host_tree::resolve_effective_host(host, &payload.group_configs, None).host;
    if host.protocol.as_ref().is_some_and(|p| p.as_str() != "ssh") {
        return Err(format!(
            "Host \"{host_id}\" does not support port forwarding."
        ));
    }
    let (remote_host, remote_port) = if kind == PortForwardType::Dynamic {
        (None, None)
    } else {
        let target = field("remoteHost", old.and_then(|r| r.remote_host.as_deref()))
            .filter(|s| !s.is_empty())
            .ok_or("remoteHost is required for local and remote forwarding.")?;
        (
            Some(target),
            Some(port(args, "remotePort", old.and_then(|r| r.remote_port))?),
        )
    };
    let auto_start = toggle(args, "autoStart")?
        .or_else(|| old.and_then(|r| r.auto_start))
        .unwrap_or(false);
    let auto_reconnect =
        toggle(args, "autoReconnect")?.or_else(|| old.and_then(|r| r.auto_reconnect));
    let nonempty = |key: &str, previous: Option<&str>| {
        args.get(key)
            .filter(|v| !v.is_null())
            .map(text)
            .or_else(|| previous.map(str::to_owned))
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
    };
    let label = nonempty("label", old.map(|r| r.label.as_str())).unwrap_or_else(|| {
        let name = match kind {
            PortForwardType::Local => "local",
            PortForwardType::Remote => "remote",
            PortForwardType::Dynamic => "dynamic",
        };
        format!("{name} {local_port}")
    });
    let bind_address = nonempty("bindAddress", old.map(|r| r.bind_address.as_str()))
        .unwrap_or_else(|| "127.0.0.1".into());
    let mut rule = PortForwardRule {
        id: old.map(|r| r.id.clone()).unwrap_or_else(new_id),
        label,
        kind,
        local_port,
        bind_address,
        remote_host,
        remote_port,
        host_id: Some(host_id),
        auto_start: Some(auto_start),
        auto_reconnect,
        status: old.map(|r| r.status).unwrap_or_default(),
        error: old.and_then(|r| r.error.clone()),
        created_at: old.map(|r| r.created_at).unwrap_or_else(now_ms),
        last_used_at: old.and_then(|r| r.last_used_at),
        order: old.and_then(|r| r.order),
        extras: Default::default(),
    };
    if old.is_some_and(|existing| forward_connection_changed(existing, &rule)) {
        rule.status = PortForwardStatus::Inactive;
        rule.error = None;
    }
    Ok(rule)
}

fn index(payload: &SyncPayload, args: &Value) -> Result<usize, String> {
    let id = args
        .get("ruleId")
        .filter(|v| !v.is_null())
        .map(text)
        .unwrap_or_default();
    payload
        .port_forwarding_rules
        .iter()
        .position(|r| r.id == id)
        .ok_or_else(|| format!("Port forwarding rule \"{id}\" was not found."))
}

fn append(payload: &mut SyncPayload, mut rule: PortForwardRule) -> Value {
    rule.order = Some(next_forward_order(&payload.port_forwarding_rules));
    let response = json!({"ok":true,"rule":safe_rule(&rule)});
    payload.port_forwarding_rules.push(rule);
    response
}

pub(super) fn create(payload: &mut SyncPayload, args: &Value) -> Result<Value, String> {
    let rule = build(payload, args, None)?;
    Ok(append(payload, rule))
}

pub(super) fn update(payload: &mut SyncPayload, args: &Value) -> Result<Value, String> {
    let i = index(payload, args)?;
    let rule = build(payload, args, Some(&payload.port_forwarding_rules[i]))?;
    let response = json!({"ok":true,"rule":safe_rule(&rule)});
    payload.port_forwarding_rules[i] = rule;
    Ok(response)
}

pub(super) fn duplicate(payload: &mut SyncPayload, args: &Value) -> Result<Value, String> {
    let old = &payload.port_forwarding_rules[index(payload, args)?];
    let mut rule = build(payload, &Value::Null, Some(old))?;
    rule.id = new_id();
    rule.label = format!("{} (Copy)", old.label);
    rule.created_at = now_ms();
    rule.status = PortForwardStatus::Inactive;
    rule.error = None;
    rule.last_used_at = None;
    Ok(append(payload, rule))
}

pub(super) fn delete(payload: &mut SyncPayload, args: &Value) -> Result<Value, String> {
    let i = index(payload, args)?;
    let rule = payload.port_forwarding_rules.remove(i);
    Ok(json!({"ok":true,"ruleId":rule.id}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault() -> SyncPayload {
        let mut payload = SyncPayload::default();
        payload.hosts.push(Host {
            id: "ssh".into(),
            ..Default::default()
        });
        payload.hosts.push(
            serde_json::from_value(
                json!({"id":"serial","hostname":"test","protocol":"serial","label":"Serial"}),
            )
            .unwrap(),
        );
        payload
    }

    fn call(payload: &mut SyncPayload, action: &str, args: Value) -> Value {
        apply_catalog_tool(payload, &format!("portforward_rules_{action}"), &args).unwrap()
    }

    #[test]
    fn rejects_bad_inputs_before_mutating_and_rechecks_host_on_copy() {
        let mut p = vault();
        for (args, field) in [
            (json!({}), "type"),
            (json!({"type":"other"}), "type"),
            (json!({"type":"dynamic","localPort":65536}), "localPort"),
            (json!({"type":"dynamic","localPort":2.5}), "localPort"),
            (
                json!({"type":"dynamic","localPort":22,"hostId":"serial"}),
                "does not support",
            ),
            (
                json!({"type":"local","localPort":22,"hostId":"ssh"}),
                "remoteHost",
            ),
            (
                json!({"type":"remote","localPort":22,"hostId":"ssh","remoteHost":"db","remotePort":"0"}),
                "remotePort",
            ),
            (
                json!({"type":"dynamic","localPort":22,"hostId":"ssh","autoReconnect":"maybe"}),
                "autoReconnect",
            ),
        ] {
            let result = call(&mut p, "create", args);
            assert_eq!(result["ok"], false, "{result}");
            assert!(
                result["error"].as_str().unwrap().contains(field),
                "{result}"
            );
        }
        assert!(p.port_forwarding_rules.is_empty());
        let created = call(
            &mut p,
            "create",
            json!({"type":"dynamic","localPort":" 1080 ","hostId":"ssh","remotePort":80,"remoteHost":"db"}),
        );
        let id = &created["rule"]["id"];
        assert_eq!(created["rule"]["label"], "dynamic 1080");
        assert!(created["rule"].get("remotePort").is_none());
        assert!(created["rule"].get("autoReconnect").is_none());
        let before = p.port_forwarding_rules.clone();
        assert_eq!(
            call(&mut p, "update", json!({"ruleId":id,"type":"remote"}))["ok"],
            false
        );
        p.hosts.clear();
        assert_eq!(
            call(&mut p, "duplicate", json!({"ruleId":id}))["error"],
            "Host \"ssh\" was not found."
        );
        assert_eq!(before, p.port_forwarding_rules);
    }

    #[test]
    fn partial_update_and_copy_keep_only_expected_runtime_fields() {
        let mut p = vault();
        let result = call(
            &mut p,
            "create",
            json!({"type":"local","localPort":2222,"hostId":"ssh","remoteHost":" db ","remotePort":"22","autoStart":" yes ","autoReconnect":0}),
        );
        let id = &result["rule"]["id"];
        assert_eq!(result["rule"]["autoStart"], true);
        assert_eq!(result["rule"]["autoReconnect"], false);
        let r = &mut p.port_forwarding_rules[0];
        r.status = PortForwardStatus::Active;
        r.error = Some("prior".into());
        r.last_used_at = Some(12);
        r.order = Some(9000);
        r.extras.insert("password".into(), json!("synthetic-only"));
        let listed = call(&mut p, "list", json!({}));
        assert_eq!(listed["rules"][0]["id"], *id);
        assert!(!listed.to_string().contains("synthetic-only"));
        assert!(listed["rules"][0].get("order").is_none());
        let renamed = call(
            &mut p,
            "update",
            json!({"ruleId":id,"label":" Name ","autoStart":"false","autoReconnect":"1"}),
        );
        assert_eq!(renamed["rule"]["status"], "active");
        assert_eq!(renamed["rule"]["error"], "prior");
        assert_eq!(renamed["rule"]["autoReconnect"], true);
        assert_eq!(renamed["rule"]["autoStart"], false);
        let copy = call(&mut p, "duplicate", json!({"ruleId":id}));
        assert_eq!(copy["rule"]["label"], "Name (Copy)");
        assert_ne!(copy["rule"]["id"], *id);
        assert_eq!(copy["rule"]["status"], "inactive");
        assert!(copy["rule"].get("lastUsedAt").is_none());
        assert!(copy["rule"].get("error").is_none());
        assert!(p.port_forwarding_rules[1].order.unwrap() > 9000);
        let changed = call(
            &mut p,
            "update",
            json!({"ruleId":id,"type":"dynamic","localPort":65535,"bindAddress":" ::1 "}),
        );
        assert_eq!(changed["rule"]["status"], "inactive");
        assert_eq!(changed["rule"]["lastUsedAt"], 12);
        assert_eq!(changed["rule"]["bindAddress"], "::1");
        for key in ["remoteHost", "remotePort", "error", "order"] {
            assert!(changed["rule"].get(key).is_none());
        }
        assert_eq!(p.port_forwarding_rules[0].order, Some(9000));
        assert_eq!(
            call(&mut p, "delete", json!({"ruleId":id})),
            json!({"ok":true,"ruleId":id})
        );
    }
}
