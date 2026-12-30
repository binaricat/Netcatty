//! Preserve changes made elsewhere while the work-surface host editor is open.
use netcatty_domain::models::Host;
use serde_json::Value;

pub(in crate::shell) fn merge_work_surface_host_draft(
    opened: &Host,
    draft: &Host,
    latest: &Host,
) -> Result<Host, String> {
    fn merge(opened: Option<&Value>, draft: Value, latest: &mut Value) {
        if opened == Some(&draft) {
            return;
        }
        match (draft, latest) {
            (Value::Object(draft), Value::Object(latest)) => {
                let opened = opened.and_then(Value::as_object);
                if let Some(opened) = opened {
                    latest.retain(|key, _| !opened.contains_key(key) || draft.contains_key(key));
                }
                for (key, edit) in draft {
                    let before = opened.and_then(|values| values.get(&key));
                    if before == Some(&edit) {
                        continue;
                    }
                    match latest.get_mut(&key) {
                        Some(current) => merge(before, edit, current),
                        None => {
                            latest.insert(key, edit);
                        }
                    }
                }
            }
            (edit, current) => *current = edit,
        }
    }

    let encode = |host: &Host| serde_json::to_value(host).map_err(|err| err.to_string());
    let mut result = encode(latest)?;
    merge(Some(&encode(opened)?), encode(draft)?, &mut result);
    let mut merged: Host = serde_json::from_value(result).map_err(|err| err.to_string())?;
    // Never merge an external provider's configuration, auth or credential
    // reference into a provider selected while this editor was parked.
    let provider = |h: &Host| {
        netcatty_domain::plugin_connection::provider_id(h.protocol.as_ref()).map(str::to_owned)
    };
    if [opened, latest, draft]
        .iter()
        .any(|h| provider(h).is_some())
    {
        let changed = |h: &Host| {
            opened.plugin_connection != h.plugin_connection || provider(opened) != provider(h)
        };
        if changed(draft)
            && changed(latest)
            && (draft.plugin_connection != latest.plugin_connection
                || provider(draft) != provider(latest))
        {
            return Err(
                "The plugin connection changed in another editor. Reopen this host before saving."
                    .into(),
            );
        }
        let owner = if changed(draft) { draft } else { latest };
        merged.plugin_connection = owner.plugin_connection.clone();
        if provider(owner).is_some() {
            merged.protocol = owner.protocol.clone();
            netcatty_domain::plugin_connection::strip_builtin_fields(&mut merged);
        }
    }
    Ok(merged)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn work_surface_never_merges_a_changed_credential_into_another_plugin() {
        let opened = Host::default();
        let plugin = |id: &str| Host {
            protocol: Some(netcatty_domain::models::HostProtocol::Plugin(format!(
                "plugin:org.example.{id}"
            ))),
            plugin_connection: Some(
                serde_json::from_value(
                    json!({"providerId":format!("org.example.{id}"),"configuration":{}}),
                )
                .unwrap(),
            ),
            ..Host::default()
        };
        let draft = plugin("new");
        let mut latest = plugin("other");
        latest.plugin_connection.as_mut().unwrap().credential_id =
            Some("other-plugin-credential".into());
        assert!(merge_work_surface_host_draft(&opened, &draft, &latest).is_err());
        let built_in = Host {
            password: Some("unrelated".into()),
            ..opened.clone()
        };
        let saved = merge_work_surface_host_draft(&opened, &draft, &built_in).unwrap();
        assert_eq!(saved.plugin_connection, draft.plugin_connection);
        assert!(saved.password.is_none());
    }

    #[test]
    fn work_surface_host_save_keeps_external_edits_and_applies_explicit_removals() {
        let mut opened = Host {
            id: "h".into(),
            label: "one".into(),
            ..Default::default()
        };
        opened.extras.insert(
            "pluginState".into(),
            json!({"nested": {"x":1,"y":2}, "unset":true, "stable":7}),
        );
        let mut edited = opened.clone();
        edited.extras.insert(
            "pluginState".into(),
            json!({"nested":{"x":3,"y":2},"stable":7}),
        );
        edited.tags = vec!["mine".into()];
        let mut latest = opened.clone();
        latest.label = "renamed elsewhere".into();
        latest.tags = vec!["theirs".into()];
        latest.extras.insert(
            "pluginState".into(),
            json!({"nested":{"x":4,"y":6},"unset":false,"new":true}),
        );
        let saved = merge_work_surface_host_draft(&opened, &edited, &latest).unwrap();
        assert_eq!(saved.label, latest.label);
        assert_eq!(saved.tags, edited.tags);
        assert_eq!(
            saved.extras["pluginState"],
            json!({"nested":{"x":3,"y":6},"new":true})
        );
    }
}
