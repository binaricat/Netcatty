//! Parameter validation for `vault.port-forwarding` (`portForward.*`).
use super::Json;
use crate::plugin_host::package::validator;
use std::sync::LazyLock;

static CREATE_PARAMS: LazyLock<jsonschema::Validator> =
    LazyLock::new(|| validator("PortForwardCreateParams"));
static RULE_ID_PARAMS: LazyLock<jsonschema::Validator> =
    LazyLock::new(|| validator("PortForwardRuleIdParams"));

pub(super) const METHODS: [&str; 5] = [
    "portForward.list",
    "portForward.create",
    "portForward.start",
    "portForward.stop",
    "portForward.delete",
];

pub(super) fn handles(method: &str) -> bool {
    METHODS.contains(&method)
}

pub(super) fn is_loopback_bind(address: &str) -> bool {
    matches!(
        address.trim().to_ascii_lowercase().as_str(),
        "127.0.0.1" | "::1" | "localhost"
    )
}

pub(super) fn validate(method: &str, args: &mut Json) -> bool {
    let Some(values) = args.as_array_mut() else {
        return false;
    };
    values.truncate(1);
    match method {
        "portForward.list" => {
            values.clear();
            true
        }
        "portForward.create" => values.first().is_some_and(|v| {
            if !CREATE_PARAMS.is_valid(v) {
                return false;
            }
            v.get("bindAddress")
                .and_then(Json::as_str)
                .is_none_or(is_loopback_bind)
        }),
        "portForward.start" | "portForward.stop" | "portForward.delete" => {
            values.first().is_some_and(|v| RULE_ID_PARAMS.is_valid(v))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests;
