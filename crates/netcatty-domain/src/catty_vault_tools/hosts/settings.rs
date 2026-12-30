//! Settings applied to the draft by domain/vaultHostCreate.ts.
use super::*;

fn parsed(value: &Value, error: &str) -> Result<Value, String> {
    match value {
        Value::String(raw) => serde_json::from_str(raw).map_err(|_| error.to_owned()),
        other => Ok(other.clone()),
    }
}

fn string(value: &Value) -> String {
    if value.is_null() {
        String::new()
    } else {
        crate::catty_vault_tools::text(value)
    }
}

fn jumps(p: &SyncPayload, h: &Host, value: &Value) -> Result<HostChainConfig, String> {
    let raw = parsed(value, "jumpHostIds must be a valid JSON array.")?;
    let host_ids: Vec<_> = raw
        .as_array()
        .ok_or("jumpHostIds must be an array.")?
        .iter()
        .map(crate::catty_vault_tools::text)
        .map(|id| id.trim().to_owned())
        .filter(|id| !id.is_empty())
        .collect();
    let mut seen = std::collections::HashSet::new();
    if host_ids.iter().any(|id| !seen.insert(id)) {
        return Err("jumpHostIds must not contain duplicates.".into());
    }
    if host_ids.contains(&h.id) {
        return Err("A host cannot use itself as a jump host.".into());
    }
    // Match the agent's validation order: report missing IDs before incompatible hops.
    let hops = host_ids
        .iter()
        .map(|id| {
            p.hosts
                .iter()
                .find(|host| host.id == *id)
                .ok_or_else(|| format!("Jump host \"{id}\" was not found."))
        })
        .collect::<Result<Vec<_>, _>>()?;
    for hop in hops {
        let effective = resolve_effective_host(hop, &p.group_configs, None).host;
        if !crate::host_tree::is_ssh_protocol(effective.protocol.as_ref()) {
            return Err(format!(
                "Jump host \"{}\" does not support SSH jump connections.",
                hop.id
            ));
        }
    }
    Ok(HostChainConfig {
        host_ids,
        extras: Default::default(),
    })
}

fn environment(value: &Value) -> Result<Vec<EnvVar>, String> {
    match parsed(value, "environmentVariables must be valid JSON.")? {
        Value::Array(entries) => entries
            .iter()
            .map(|item| {
                let name = item["name"]
                    .as_str()
                    .ok_or("environmentVariables array entries require name and value.")?;
                Ok(EnvVar {
                    name: name.into(),
                    value: string(&item["value"]),
                })
            })
            .collect(),
        Value::Object(entries) => Ok(entries
            .into_iter()
            .map(|(name, v)| EnvVar {
                name,
                value: string(&v),
            })
            .collect()),
        _ => Err("environmentVariables must be a JSON object or array.".into()),
    }
}

pub(super) fn apply(p: &SyncPayload, h: &mut Host, a: &Value) -> Result<(), String> {
    if let Some(value) = a.get("jumpHostIds") {
        h.host_chain = Some(jumps(p, h, value)?);
    }
    if let Some(value) = a.get("proxyProfileId") {
        let id = value
            .as_str()
            .ok_or("proxyProfileId must be a string.")?
            .trim();
        if !id.is_empty() && !p.proxy_profiles.iter().any(|profile| profile.id == id) {
            return Err(format!("Proxy profile \"{id}\" was not found."));
        }
        h.proxy_profile_id = (!id.is_empty()).then(|| id.to_owned());
        h.proxy_config = None;
        h.direct_proxy = None;
    }
    if let Some(value) = a.get("startupCommand") {
        h.startup_command = Some(
            value
                .as_str()
                .ok_or("startupCommand must be a string.")?
                .to_owned(),
        );
    }
    if let Some(value) = a.get("startupCommandRunMode") {
        h.startup_command_run_mode = match string(value).as_str() {
            "lineDelay" => Some(MultiLineRunMode::LineDelay),
            "paste" | "" => None,
            _ => return Err("startupCommandRunMode must be paste or lineDelay.".into()),
        };
    }
    if let Some(value) = a.get("environmentVariables") {
        h.environment_variables = Some(environment(value)?);
    }
    let toggle = |key: &str| {
        a.get(key)
            .map(|v| flag(v).ok_or_else(|| format!("{key} must be true or false.")))
            .transpose()
    };
    let mosh = toggle("moshEnabled")?;
    let et = toggle("etEnabled")?;
    if mosh == Some(true) && et == Some(true) {
        return Err("Mosh and ET cannot both be enabled.".into());
    }
    if let Some(enabled) = mosh {
        h.mosh_enabled = Some(enabled);
        if enabled {
            h.et_enabled = Some(false);
        }
    }
    if let Some(enabled) = et {
        h.et_enabled = Some(enabled);
        if enabled {
            h.mosh_enabled = Some(false);
        }
    }
    if !crate::host_tree::is_ssh_protocol(h.protocol.as_ref())
        && (h.mosh_enabled == Some(true) || h.et_enabled == Some(true))
    {
        return Err("Mosh and ET require the SSH protocol.".into());
    }
    if let Some(value) = a.get("moshServerPath") {
        let path = string(value);
        h.mosh_server_path = (!path.is_empty()).then_some(path);
    }
    if let Some(value) = a.get("etPort") {
        h.et_port = Some(port(value).ok_or("etPort must be an integer between 1 and 65535.")?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn agent_host_settings_preserve_commands_and_clear_explicit_routes() {
        let mut p = SyncPayload::default();
        p.hosts.push(Host {
            id: "jump".into(),
            ..Default::default()
        });
        let mut h = Host {
            id: "target".into(),
            direct_proxy: Some(true),
            mosh_enabled: Some(true),
            ..Default::default()
        };
        apply(&p,&mut h,&json!({"jumpHostIds":"[\" jump \",\"\"]","proxyProfileId":"","startupCommand":"  a\nb  ","startupCommandRunMode":"lineDelay","environmentVariables":"{\"A\":123}","etEnabled":"yes","etPort":"2222"})).unwrap();
        assert_eq!(h.host_chain.as_ref().unwrap().host_ids, vec!["jump"]);
        assert_eq!(h.direct_proxy, None);
        assert_eq!(h.startup_command.as_deref(), Some("  a\nb  "));
        assert_eq!(
            h.startup_command_run_mode,
            Some(MultiLineRunMode::LineDelay)
        );
        assert_eq!(h.environment_variables.as_ref().unwrap()[0].value, "123");
        assert_eq!(
            (h.mosh_enabled, h.et_enabled, h.et_port),
            (Some(false), Some(true), Some(2222))
        );
        apply(&p,&mut h,&json!({"jumpHostIds":[],"startupCommand":"","startupCommandRunMode":"paste","environmentVariables":[{"name":"B"}],"moshEnabled":true})).unwrap();
        assert!(h.host_chain.unwrap().host_ids.is_empty());
        assert_eq!(h.environment_variables.unwrap()[0].value, "");
        assert_eq!(h.startup_command.as_deref(), Some(""));
        assert!(h.startup_command_run_mode.is_none());
        assert_eq!(h.et_enabled, Some(false));
    }

    #[test]
    fn agent_host_settings_reject_invalid_routes_and_transport_conflicts() {
        let p = SyncPayload::default();
        for (args, error) in [
            (
                json!({"jumpHostIds":["a"," a "]}),
                "jumpHostIds must not contain duplicates.",
            ),
            (
                json!({"jumpHostIds":["target"]}),
                "A host cannot use itself as a jump host.",
            ),
            (
                json!({"jumpHostIds":["absent"]}),
                "Jump host \"absent\" was not found.",
            ),
            (
                json!({"proxyProfileId":"gone"}),
                "Proxy profile \"gone\" was not found.",
            ),
            (
                json!({"environmentVariables":"["}),
                "environmentVariables must be valid JSON.",
            ),
            (
                json!({"moshEnabled":true,"etEnabled":true}),
                "Mosh and ET cannot both be enabled.",
            ),
            (
                json!({"etPort":65536}),
                "etPort must be an integer between 1 and 65535.",
            ),
        ] {
            let mut h = Host {
                id: "target".into(),
                ..Default::default()
            };
            assert_eq!(apply(&p, &mut h, &args).unwrap_err(), error);
        }
    }
}
