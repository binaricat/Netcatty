use super::*;

#[test]
fn preserves_typed_enum_defaults_and_rejects_stale_or_invalid_answers() {
    let fields = schema::form(&json!({
        "mode":"form","requestedSchema":{"type":"object","required":["mixed"],"properties":{
            "retries":{"type":"integer","enum":[1,2],"default":1},
            "enabled":{"type":"boolean","oneOf":[{"const":true,"title":"Enabled"},{"const":false,"title":"Disabled"}]},
            "mixed":{"type":"array","items":{"enum":[1,"1",false]},"minItems":2,"maxItems":3},
            "optional":{"type":"string","default":null}
        }}
    })).unwrap();
    let mixed = fields.iter().find(|f| f.id == "mixed").unwrap();
    assert_ne!(mixed.options[0].key, mixed.options[1].key);
    let accepts = |v: Value| schema::valid(&fields, v.as_object().unwrap());
    assert!(accepts(
        json!({"mixed":[1,"1",false],"retries":1,"enabled":false})
    ));
    assert!(!accepts(json!({"mixed":[1,"1"],"stale":true})));
    assert!(!accepts(json!({"mixed":[1,"1"],"retries":1.5})));
    assert!(!accepts(json!({"mixed":[1,1]})));
    assert!(!accepts(json!({"mixed":[false]})));
}

#[test]
fn form_checks_formats_and_distinguishes_empty_from_missing() {
    let fields=schema::form(&json!({
        "mode":"form","requestedSchema":{"type":"object","required":["text","choices"],"properties":{
            "text":{"type":"string","maxLength":1},
            "choices":{"type":"array","items":{"enum":["a","b"]}},
            "email":{"type":"string","format":"email"},
            "time":{"type":"string","format":"date-time"},
            "day":{"type":"string","format":"date"}
        }}
    })).unwrap();
    let accepts = |v: Value| schema::valid(&fields, v.as_object().unwrap());
    assert!(accepts(
        json!({"text":"","choices":[],"email":"cat+alerts@example.com","time":"2026-07-27t15:30:00z"})
    ));
    assert!(accepts(
        json!({"text":"🐈","choices":[],"time":"1990-12-31T23:59:60Z"})
    ));
    assert!(!accepts(
        json!({"text":"x","choices":[],"day":"2026-02-30"})
    ));
    assert!(!accepts(
        json!({"text":"x","choices":[],"email":"cat@example..com"})
    ));
    assert!(!accepts(json!({"choices":[]})));
}
