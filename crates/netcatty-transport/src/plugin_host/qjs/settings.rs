//! Manifest-owned settings. The IPC bridge checks settings.read or settings.write
//! before entry. Neither private storage nor a plugin-supplied id selects the owner.
use super::*;
use sha2::{Digest, Sha256};
const BAD: &str = "Invalid plugin setting";

fn structured(schema: &Json, depth: usize, count: &mut usize) -> bool {
    *count += 1;
    if depth > 8 || *count > 256 {
        return false;
    }
    let Some(obj) = schema.as_object() else {
        return false;
    };
    obj.iter().all(|(key, v)| match key.as_str() {
        "items" => structured(v, depth + 1, count),
        "properties" => v.as_object().is_some_and(|props| {
            props.iter().all(|(k, s)| {
                !k.is_empty()
                    && k.encode_utf16().count() <= 128
                    && !matches!(k.as_str(), "constructor" | "prototype" | "__proto__")
                    && structured(s, depth + 1, count)
            })
        }),
        "additionalProperties" => v.is_boolean(),
        "enum" => v
            .as_array()
            .is_some_and(|a| !a.is_empty() && a.len() <= 256),
        "type" => matches!(
            v.as_str(),
            Some("array" | "string" | "integer" | "boolean" | "number" | "object" | "null")
        ),
        "const" | "maxItems" | "minItems" | "minLength" | "maxLength" | "maximum" | "minimum"
        | "required" | "writeOnly" => true,
        _ => false,
    })
}

fn valid(decl: &Json, v: &Json) -> bool {
    let options = decl["options"].as_array();
    let choice = |x: &Json| {
        x.is_string()
            && options.is_none_or(|o| o.is_empty() || o.iter().any(|item| item["value"] == *x))
    };
    match decl["control"].as_str() {
        Some("switch") => v.is_boolean(),
        Some("radio" | "select") => choice(v),
        Some("multiselect") => v.as_array().is_some_and(|a| {
            let mut seen = std::collections::HashSet::new();
            a.iter()
                .all(|x| choice(x) && seen.insert(x.as_str().unwrap()))
        }),
        Some("number" | "slider") => v.as_f64().is_some_and(|n| {
            let min = decl["minimum"].as_f64();
            min.is_none_or(|lo| n >= lo)
                && decl["maximum"].as_f64().is_none_or(|hi| n <= hi)
                && decl["step"].as_f64().is_none_or(|step| {
                    let steps = (n - min.unwrap_or_default()) / step;
                    step > 0.
                        && steps.is_finite()
                        && (steps - steps.round()).abs() <= f64::EPSILON * steps.abs().max(1.) * 16.
                })
        }),
        Some("list" | "table") => {
            let schema = &decl["valueSchema"];
            v.is_array()
                && schema["type"] == "array"
                && structured(schema, 0, &mut 0)
                && jsonschema::validator_for(schema).is_ok_and(|validator| validator.is_valid(v))
        }
        Some(
            "text" | "textarea" | "password" | "color" | "font" | "file" | "directory"
            | "keybinding",
        ) => v.as_str().is_some_and(|text| {
            decl["pattern"].as_str().is_none_or(|pattern| {
                text.encode_utf16().count() <= 4096
                    && pattern.len() <= 2048
                    && !pattern.contains("(?")
                    && regex::RegexBuilder::new(pattern)
                        .size_limit(1 << 20)
                        .build()
                        .is_ok_and(|re| re.is_match(text))
            })
        }),
        _ => false,
    }
}

pub(super) fn invoke(
    link: &rpc::Link,
    declarations: &HashMap<String, Json>,
    method: &str,
    args: &Json,
    notify: impl FnOnce(Json),
) -> rpc::Outcome {
    let write = method == "settings.update";
    let id = args[0].as_str().ok_or(BAD)?;
    let decl = declarations.get(id).ok_or(BAD)?;
    let requested = &args[if write { 2 } else { 1 }]["scopeId"];
    let store = SettingsStore {
        directory: &link.directory,
        plugin: &link.plugin,
        device: link.device.as_deref(),
        stop: &link.stop,
        expected: None,
    };
    store.access(
        decl,
        requested,
        if write {
            Action::Set(&args[1])
        } else {
            Action::Get
        },
        |mut event| {
            event["source"] = json!("plugin");
            notify(event);
        },
    )
}

enum Action<'a> {
    Get,
    Set(&'a Json),
    Reset,
}
struct SettingsStore<'a> {
    directory: &'a std::path::Path,
    plugin: &'a str,
    device: Option<&'a netcatty_domain::storage::Device>,
    stop: &'a CancellationToken,
    expected: Option<&'a Json>,
}

impl SettingsStore<'_> {
    fn access(
        &self,
        decl: &Json,
        requested: &Json,
        action: Action<'_>,
        notify: impl FnOnce(Json),
    ) -> rpc::Outcome {
        let id = decl["id"].as_str().ok_or(BAD)?;
        let scope = decl["scope"].as_str().ok_or(BAD)?;
        let target = match scope {
            "application" => "application",
            "device" if requested.is_null() => "device",
            "workspace" | "device" | "host" | "session" => requested
                .as_str()
                .filter(|s| !s.is_empty() && !s.contains('\0') && s.encode_utf16().count() <= 256)
                .ok_or(BAD)?,
            _ => return Err(BAD),
        };
        let digest = format!(
            "{:x}",
            Sha256::digest(format!("{scope}\0{target}").as_bytes())
        );
        let key = format!("setting:{id}:{}", &digest[..32]);
        let secret = decl["secret"] == true;
        let (method, args) = match action {
            Action::Get => (
                if secret {
                    "secrets.get"
                } else {
                    "settings.get"
                },
                json!([key]),
            ),
            Action::Set(value) if valid(decl, value) => (
                if secret {
                    "secrets.set"
                } else {
                    "settings.update"
                },
                json!([key, value]),
            ),
            Action::Reset if decl["required"] != true || decl.get("default").is_some() => (
                if secret {
                    "secrets.delete"
                } else {
                    "settings.reset"
                },
                json!([key]),
            ),
            _ => return Err(BAD),
        };
        let value = if secret {
            match self.expected {
                Some(revision) => secrets::change_setting(
                    self.directory, self.plugin, self.device, method, &args, self.stop, revision,
                )?,
                None => secrets::invoke(
                    self.directory, self.plugin, self.device, method, &args, self.stop,
                )?,
            }
        } else {
            storage::invoke_checked(
                self.directory,
                method,
                &args,
                self.stop,
                self.expected.map(|base| (base, &decl["default"])),
            )?
            .or_else(|| decl.get("default").cloned())
        };
        if matches!(action, Action::Get) {
            return Ok(value);
        }
        notify(json!({"settingId":id,"scope":scope,"scopeId":target,"source":"host"}));
        Ok(Some(
            json!({"restartRequired":decl["restartRequired"]==true}),
        ))
    }
}

mod editor;
pub(super) use editor::Editors;
pub use editor::SettingsEditor;

#[test]
fn settings_reject_invalid_or_unbounded_declarations() {
    let select = json!({"control":"multiselect","options":[{"value":"a"},{"value":"b"}]});
    assert!(valid(&select, &json!(["a", "b"])));
    for bad in [json!(["a", "a"]), json!(["c"]), json!(123)] {
        assert!(!valid(&select, &bad));
    }
    let schema = json!({"control":"table","valueSchema":{"type":"array","items":{"type":"object","properties":{"id":{"type":"number"}},"required":["id"],"additionalProperties":false}}});
    assert!(valid(&schema, &json!([{"id":1}])));
    assert!(!valid(&schema, &json!([{"other":"x"}])));
    assert!(!valid(
        &json!({"control":"list","valueSchema":{"type":"array","items":{"$ref":"https://example.invalid"}}}),
        &json!([])
    ));
    assert!(valid(
        &json!({"control":"text","pattern":"^x+$"}),
        &json!("xx")
    ));
    assert!(!valid(
        &json!({"control":"text","pattern":"^x+$"}),
        &json!("xy")
    ));
}

#[test]
fn conditional_settings_compare_effective_scope_before_notifying() {
    let temp = tempfile::tempdir().unwrap();
    let original = json!(["one", "two"]);
    let changed = json!(["two", "one"]);
    let decl = json!({"id":"test.rows","scope":"host","control":"list",
        "valueSchema":{"type":"array","items":{"type":"string"}},"default":original});
    let stop = CancellationToken::new();
    let write = |scope: &str, base: &Json, next: Option<&Json>, should_notify: bool| {
        let store = SettingsStore {
            directory: temp.path(),
            plugin: "test",
            device: None,
            stop: &stop,
            expected: Some(base),
        };
        let mut notified = false;
        let result = store.access(
            &decl,
            &json!(scope),
            next.map_or(Action::Reset, Action::Set),
            |event| {
                assert_eq!(event["scopeId"], scope);
                notified = true;
            },
        );
        assert_eq!(notified, should_notify);
        result
    };
    write("a", &original, Some(&changed), true).unwrap();
    assert_eq!(
        write("a", &original, Some(&json!(["stale"])), false),
        Err(storage::CONFLICT)
    );
    assert_eq!(write("a", &original, None, false), Err(storage::CONFLICT));
    write("b", &original, Some(&changed), true).unwrap();
    write("a", &changed, None, true).unwrap();
    write("a", &original, Some(&json!(["fresh"])), true).unwrap();
    write("b", &changed, None, true).unwrap();
}

#[test]
fn stale_secret_setting_never_overwrites_resets_or_notifies() {
    let temp = tempfile::tempdir().unwrap();
    let device = netcatty_domain::storage::Device::new(
        temp.path().join("profile"),
        Arc::new(netcatty_domain::MemorySecretStore::default()),
    );
    let decl = json!({"id":"test.password","scope":"host","secret":true,"control":"password"});
    let stop = CancellationToken::new();
    let store = |expected| SettingsStore {
        directory: temp.path(),
        plugin: "test",
        device: Some(&device),
        stop: &stop,
        expected,
    };
    let host = json!("a");
    let get = || store(None).access(&decl, &host, Action::Get, |_| unreachable!()).unwrap();
    let first = json!("one");
    let second = json!("two");
    let absent = Json::Null;
    let empty = store(Some(&absent));
    empty.access(&decl, &host, Action::Set(&first), |_| {}).unwrap();
    let revision = get().unwrap()["id"].clone();
    let prior = store(Some(&revision));
    prior.access(&decl, &host, Action::Set(&second), |_| {}).unwrap();
    let current = get().unwrap()["id"].clone();
    assert!(current != revision);
    let path = temp.path().join("secrets.json");
    let before = std::fs::read(&path).unwrap();
    for stale in [&empty, &prior] {
        for action in [Action::Set(&first), Action::Reset] {
            assert_eq!(
                stale.access(&decl, &host, action, |_| panic!("unexpected stale notification")),
                Err(storage::CONFLICT)
            );
        }
    }
    assert!(std::fs::read(path).unwrap() == before);
    // A different scope still has its own absent baseline.
    empty.access(&decl, &json!("b"), Action::Set(&first), |_| {}).unwrap();
    store(Some(&current)).access(&decl, &host, Action::Reset, |_| {}).unwrap();
    assert!(get().is_none());
}
