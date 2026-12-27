//! Same closed subset used by Electron's pluginConfigurationSchema.ts.
//! Validate even unvisited branches, including optional properties.
use serde_json::Value;
use std::collections::HashSet;

pub fn valid_configuration_schema(schema: &Value) -> bool {
    valid(schema, 0, &mut 0)
}

fn valid(schema: &Value, depth: usize, nodes: &mut usize) -> bool {
    *nodes += 1;
    if depth > 8 || *nodes > 256 {
        return false;
    }
    let Some(object) = schema.as_object() else {
        return false;
    };
    let Some(kind) = schema["type"].as_str() else {
        return false;
    };
    for (key, value) in object {
        let allowed = match key.as_str() {
            "type" | "writeOnly" | "const" => true,
            "enum" => value
                .as_array()
                .is_some_and(|a| (1..=256).contains(&a.len())),
            "properties" | "required" | "additionalProperties" => kind == "object",
            "items" => kind == "array",
            "minItems" | "maxItems" => kind == "array" && safe_length(value),
            "minLength" | "maxLength" => kind == "string" && safe_length(value),
            "minimum" | "maximum" => matches!(kind, "integer" | "number") && value.is_number(),
            _ => false,
        };
        if !allowed {
            return false;
        }
    }
    for (min, max) in [
        ("minItems", "maxItems"),
        ("minLength", "maxLength"),
        ("minimum", "maximum"),
    ] {
        if let (Some(lo), Some(hi)) = (schema[min].as_f64(), schema[max].as_f64()) {
            if lo > hi {
                return false;
            }
        }
    }
    match kind {
        "object" => {
            let Some(props) = schema["properties"].as_object() else {
                return false;
            };
            if schema["additionalProperties"] != false {
                return false;
            }
            if let Some(required) = schema.get("required") {
                let Some(names) = required.as_array() else {
                    return false;
                };
                let mut seen = HashSet::new();
                if !names.iter().all(|n| {
                    n.as_str()
                        .is_some_and(|s| props.contains_key(s) && seen.insert(s))
                }) {
                    return false;
                }
            }
            props.iter().all(|(name, item)| {
                (1..=128).contains(&name.encode_utf16().count())
                    && !name.contains('\0')
                    && !matches!(name.as_str(), "__proto__" | "constructor" | "prototype")
                    && valid(item, depth + 1, nodes)
            })
        }
        "array" => valid(&schema["items"], depth + 1, nodes),
        "string" | "integer" | "number" | "boolean" | "null" => true,
        _ => false,
    }
}

fn safe_length(value: &Value) -> bool {
    value
        .as_f64()
        .is_some_and(|size| size.fract() == 0. && (0.0..=9_007_199_254_740_991.).contains(&size))
}

pub fn configuration_matches_schema(schema: &Value, value: &Value) -> bool {
    valid_configuration_schema(schema) && matches_value(schema, value)
}

fn equal(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(l, r)| equal(l, r))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, l)| y.get(k).is_some_and(|r| equal(l, r)))
        }
        _ => left == right,
    }
}

fn matches_value(schema: &Value, value: &Value) -> bool {
    if schema.get("const").is_some_and(|x| !equal(x, value))
        || schema["enum"]
            .as_array()
            .is_some_and(|items| !items.iter().any(|x| equal(x, value)))
    {
        return false;
    }
    let bounded = |n: f64, min: &str, max: &str| {
        schema[min].as_f64().is_none_or(|lo| lo <= n)
            && schema[max].as_f64().is_none_or(|hi| n <= hi)
    };
    match schema["type"].as_str() {
        Some("null") => value.is_null(),
        Some("boolean") => value.is_boolean(),
        Some("number" | "integer") => value.as_f64().is_some_and(|n| {
            (schema["type"] != "integer" || n.fract() == 0.) && bounded(n, "minimum", "maximum")
        }),
        Some("string") => value
            .as_str()
            .is_some_and(|s| bounded(s.chars().count() as f64, "minLength", "maxLength")),
        Some("array") => value.as_array().is_some_and(|items| {
            bounded(items.len() as f64, "minItems", "maxItems")
                && items
                    .iter()
                    .all(|item| matches_value(&schema["items"], item))
        }),
        Some("object") => value.as_object().is_some_and(|o| {
            schema["required"]
                .as_array()
                .into_iter()
                .flatten()
                .all(|k| k.as_str().is_some_and(|name| o.contains_key(name)))
                && o.iter().all(|(k, v)| {
                    schema["properties"]
                        .get(k)
                        .is_some_and(|s| matches_value(s, v))
                })
        }),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn restricted_schema_checks_nested_values_and_closed_properties() {
        let schema = json!({"type":"object","additionalProperties":false,"properties":{
            "slot":{"type":"integer","minimum":1,"maximum":3,"enum":[1,3]},
            "names":{"type":"array","minItems":1,"maxItems":2,"items":{"type":"string","maxLength":1}}
        },"required":["slot"]});
        assert!(configuration_matches_schema(
            &schema,
            &json!({"slot":1.0,"names":["🦀","猫"]})
        ));
        for value in [
            json!({}),
            json!({"slot":2}),
            json!({"slot":1,"name":"x"}),
            json!({"slot":3,"names":[]}),
            json!({"slot":3,"names":["ab"]}),
        ] {
            assert!(!configuration_matches_schema(&schema, &value));
        }
        assert!(!configuration_matches_schema(
            &json!({"type":"integer"}),
            &json!(1.5)
        ));
        assert!(!configuration_matches_schema(
            &json!({"type":"boolean","const":true}),
            &json!(false)
        ));
    }

    #[test]
    fn restricted_schema_rejects_unsupported_or_unbounded_rules_even_when_unused() {
        for child in [
            json!({"type":"object","properties":{}}),
            json!({"type":"array"}),
            json!({"type":"string","pattern":".*"}),
            json!({"type":"string","minLength":4,"maxLength":3}),
            json!({"type":"null","enum":[]}),
        ] {
            let schema = json!({"type":"object","additionalProperties":false,"properties":{"optional":child}});
            assert!(!configuration_matches_schema(&schema, &json!({})));
        }
        let mut nested = json!({"type":"null"});
        for _ in 0..8 {
            nested = json!({"type":"array","items":nested});
        }
        assert!(valid_configuration_schema(&nested));
        assert!(!valid_configuration_schema(
            &json!({"type":"array","items":nested})
        ));
    }
}
