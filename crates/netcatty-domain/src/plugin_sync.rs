//! Sync providers receive one opaque reference plus public configuration.
//! The first secret in Electron's stable order is the primary reference.
use crate::{
    models::normalize_durable_plugin_sync_credential_ref,
    plugin_connection::{configuration_matches_schema, valid_configuration_schema},
};
use serde_json::{json, Value};
use zeroize::Zeroizing;

const KNOWN: [&str; 5] = ["password", "token", "secret", "apiKey", "accessToken"];

fn secret_names(schema: Option<&Value>) -> Vec<&str> {
    let mut names = KNOWN.to_vec();
    if let Some(properties) = schema.and_then(|s| s["properties"].as_object()) {
        for (key, node) in properties {
            if !KNOWN.contains(&key.as_str())
                && node["writeOnly"] == true
                && (node.get("type").is_none() || node["type"] == "string")
            {
                names.push(key);
            }
        }
        names[KNOWN.len()..].sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    }
    names
}

fn has_secret(config: &Value, names: &[&str]) -> bool {
    names
        .iter()
        .any(|name| config[*name].as_str().is_some_and(|s| !s.is_empty()))
}

/// Returns only public configuration and ordered, non-serializable secret values.
pub fn split_sync_configuration(
    mut configuration: Value,
    schema: Option<&Value>,
) -> (Value, Vec<(String, Zeroizing<String>)>) {
    let names = secret_names(schema);
    let mut secrets = Vec::new();
    if has_secret(&configuration, &names) {
        if let Some(object) = configuration.as_object_mut() {
            for name in names {
                if let Some(Value::String(value)) = object.remove(name) {
                    if !value.is_empty() {
                        let key = if name == "password" {
                            "sync-credential".to_owned()
                        } else {
                            format!("sync-credential:{name}")
                        };
                        secrets.push((key, Zeroizing::new(value)));
                    }
                }
            }
        }
    }
    (configuration, secrets)
}

/// For first connections only. Stored JSON null, false, and other scalars
/// are real configurations and must not be replaced by an empty object.
pub fn can_connect_without_prompt(schema: Option<&Value>) -> bool {
    schema.is_none_or(|schema| configuration_matches_schema(schema, &json!({})))
}

/// The wire never accepts a raw secret. Only the top-level required list
/// changes after extraction. The original declaration must itself be valid.
pub fn valid_sync_configuration(configuration: &Value, schema: Option<&Value>) -> bool {
    let names = secret_names(schema);
    if has_secret(configuration, &names) {
        return false;
    }
    valid_sync_input(configuration, schema, true)
}

/// Validate the unstripped user input. Existing secrets can satisfy missing
/// required fields, but replacement values must still match their declared type.
pub fn valid_sync_input(
    configuration: &Value,
    schema: Option<&Value>,
    retained_secret: bool,
) -> bool {
    let Some(schema) = schema else { return true };
    if !retained_secret {
        return configuration_matches_schema(schema, configuration);
    }
    let names = secret_names(Some(schema));
    if !valid_configuration_schema(schema) {
        return false;
    }
    let mut public = schema.clone();
    if let Some(required) = public.get_mut("required").and_then(Value::as_array_mut) {
        required.retain(|name| !names.contains(&name.as_str().unwrap_or_default()));
    }
    configuration_matches_schema(&public, configuration)
}

/// Require the normalized shape before forwarding to a provider. The storage
/// normalizer intentionally strips extras, which must never cross the wire.
pub fn valid_durable_reference(reference: &Value) -> bool {
    normalize_durable_plugin_sync_credential_ref(reference).is_some_and(|r| {
        r.id.encode_utf16().count() <= 512
            && r.key
                .as_ref()
                .is_none_or(|k| k.encode_utf16().count() <= 256)
            && reference
                .as_object()
                .is_some_and(|o| o.len() == 2 + usize::from(r.key.is_some()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initial_secret_is_required_and_replacements_are_validated() {
        let schema = json!({"type":"object","additionalProperties":false,
            "properties":{"user":{"type":"string"},"token":{"type":"string","minLength":4}},
            "required":["user","token"]});
        let accepts = |cfg, retained| valid_sync_input(&cfg, Some(&schema), retained);
        assert!(!accepts(json!({"user":"demo"}), false));
        assert!(accepts(json!({"user":"demo"}), true));
        for retained in [false, true] {
            assert!(!accepts(json!({"token":"valid"}), retained));
            assert!(!accepts(json!({"user":"demo","token":false}), retained));
            assert!(!accepts(json!({"user":"demo","token":"x"}), retained));
            assert!(accepts(json!({"user":"demo","token":"valid"}), retained));
        }
    }

    #[test]
    fn extracts_in_primary_order_then_sorted_schema_order() {
        let schema = json!({"type":"object","additionalProperties":false,
            "properties":{"url":{"type":"string"},"app":{"type":"string","writeOnly":true},
            "z":{"type":"string","writeOnly":true},"token":{"type":"string","writeOnly":true}},
            "required":["url","app","token"]});
        let raw = json!({"url":"test","z":"Z","app":"A","token":"T","password":"P","secret":""});
        let (public, secrets) = split_sync_configuration(raw, Some(&schema));
        assert_eq!(public, json!({"url":"test"}));
        assert_eq!(
            secrets
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect::<Vec<_>>(),
            [
                ("sync-credential", "P"),
                ("sync-credential:token", "T"),
                ("sync-credential:app", "A"),
                ("sync-credential:z", "Z")
            ]
        );
        assert!(valid_sync_configuration(&public, Some(&schema)));
        assert!(!valid_sync_configuration(&json!({}), Some(&schema)));
        assert!(!valid_sync_configuration(
            &json!({"url":"test","app":"unstripped"}),
            Some(&schema)
        ));
        assert!(!valid_sync_configuration(
            &json!({"token":"unstripped"}),
            None
        ));
    }

    #[test]
    fn prompt_uses_original_requirements_and_preserves_scalar_values() {
        let schema = json!({"type":"object","additionalProperties":false,
            "properties":{"password":{"type":"string"}},"required":["password"]});
        assert!(can_connect_without_prompt(None));
        assert!(!can_connect_without_prompt(Some(&schema)));
        assert!(valid_sync_configuration(&json!({}), Some(&schema)));
        for raw in [
            Value::Null,
            json!(false),
            json!(0),
            json!(""),
            json!([]),
            json!({"token":""}),
        ] {
            let (public, secrets) = split_sync_configuration(raw.clone(), None);
            assert_eq!(public, raw);
            assert!(secrets.is_empty());
        }
    }

    #[test]
    fn references_reject_injected_fields_leases_and_oversized_utf16() {
        assert!(valid_durable_reference(
            &json!({"kind":"credential","id":"id"})
        ));
        assert!(valid_durable_reference(
            &json!({"kind":"secret","id":"id","key":"k"})
        ));
        for value in [
            json!({"kind":"secret","id":"id","value":"oops"}),
            json!({"kind":"secret-lease","id":"id"}),
            json!({"kind":"secret","id":"id","key":null}),
            json!({"kind":"secret","id":"\u{1F600}".repeat(257)}),
        ] {
            assert!(!valid_durable_reference(&value));
        }
    }
}
