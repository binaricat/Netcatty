use super::*;

#[test]
fn conditional_fields_hide_descendants_without_losing_the_draft() {
    let fields=parse_fields(&json!([
        {"type":"select","name":"target","options":[{"label":"Local","value":"local","disabled":true},{"value":"remote","label":"Remote","description":"via SSH"},"other"],"defaultValue":"local"},
        {"type":"checkbox","name":"confirm","required":true,"visibleWhen":{"field":"target","equals":"remote"}},
        {"type":"textarea","name":"notes","visibleWhen":{"field":"confirm","truthy":true}},
        {"type":"radio","name":"env","options":["dev","prod"],"visibleWhen":{"field":"target","notEquals":"remote"}}
    ])).unwrap();
    let mut raw = Map::new();
    let r = evaluate(&fields, &raw);
    assert_eq!(r.values["target"], "remote");
    assert_eq!(r.errors["confirm"], Issue::Required);
    raw.insert("confirm".into(), json!(true));
    raw.insert("notes".into(), json!("  "));
    assert_eq!(evaluate(&fields, &raw).errors["notes"], Issue::Required);
    raw.insert("target".into(), json!("other"));
    let r = evaluate(&fields, &raw);
    assert!(r.errors.is_empty());
    assert_eq!(
        Value::Object(r.values),
        json!({"target":"other","env":"dev"})
    );
}

#[test]
fn numbers_are_typed_and_step_uses_minimum_or_default() {
    let fields = parse_fields(&json!([
        {"type":"number","name":"n","min":0.1,"max":1,"step":0.2},
        {"type":"number","name":"offset","step":2,"defaultValue":3},
        {"type":"number","name":"optional","required":false},
        {"type":"checkbox","name":"check","visibleWhen":{"field":"n","equals":0.3}}
    ]))
    .unwrap();
    for (input, error) in [
        ("", Issue::Required),
        ("NaN", Issue::Number),
        ("0", Issue::Min(0.1)),
        ("2", Issue::Max(1.)),
        ("0.4", Issue::Step(0.2)),
    ] {
        let r = evaluate(&fields, json!({"n":input}).as_object().unwrap());
        assert_eq!(r.errors["n"], error);
    }
    let r = evaluate(
        &fields,
        json!({"n":"0.3","offset":"5"}).as_object().unwrap(),
    );
    assert!(r.errors.is_empty());
    assert_eq!(
        Value::Object(r.values),
        json!({"n":0.3,"offset":5.0,"check":false})
    );
}

#[test]
fn rejects_malformed_specs_instead_of_opening_an_empty_form() {
    for invalid in [
        json!([]),
        json!([{"type":"unknown","name":"x"}]),
        json!([{"type":"checkbox","name":"constructor"}]),
        json!([{"type":"radio","name":"x","options":["a","a"]}]),
        json!([{"type":"select","name":"x","options":[{"value":"a","disabled":true}]}]),
        json!([{"type":"number","name":"x","step":0}]),
        json!([{"type":"number","name":"x","min":0,"step":2,"defaultValue":3}]),
        json!([{"type":"checkbox","name":"x","visibleWhen":{"field":"x","truthy":true}}]),
        json!([{"type":"checkbox","name":"x"},{"type":"textarea","name":"x"}]),
    ] {
        assert!(parse_fields(&invalid).is_err(), "{invalid}");
    }
}

#[test]
fn numeric_defaults_and_edited_controllers_use_the_same_conversion() {
    let fields = parse_fields(&json!([
        {"type":"number","name":"\u{feff}port","min":"0b10","max":"0xFF","step":"0o2","defaultValue":"0x50"},
        {"type":"textarea","name":"note","visibleWhen":{"field":"port","equals":80}},
        {"type":"checkbox","name":"confirm","required":true,"visibleWhen":{"field":"note","truthy":true}}
    ])).unwrap();
    let defaults = evaluate(&fields, &Map::new());
    assert_eq!(defaults.values["port"], 80.0);
    assert_eq!(defaults.errors["note"], Issue::Required);
    let raw = json!({"port":"\u{feff}80","note":"\u{feff} "});
    let shown = evaluate(&fields, raw.as_object().unwrap());
    assert_eq!(shown.errors["note"], Issue::Required);
    assert_eq!(shown.errors["confirm"], Issue::Required);
    let raw = json!({"port":"82","note":"\u{85}"});
    let hidden = evaluate(&fields, raw.as_object().unwrap());
    assert!(hidden.errors.is_empty());
    assert_eq!(Value::Object(hidden.values), json!({"port":82.0}));
    for invalid in ["0x", "0o8", "0b-1", "\u{85}80", "Infinity"] {
        let raw = json!({"port":invalid});
        assert_eq!(evaluate(&fields, raw.as_object().unwrap()).errors["port"], Issue::Number);
    }
}
