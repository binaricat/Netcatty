use super::*;
use crate::ElicitationFieldOption;

fn text(v: &Value, max: usize) -> Option<&str> {
    v.as_str()
        .filter(|s| !s.trim().is_empty() && s.encode_utf16().count() <= max)
}
fn key(v: &str) -> bool {
    !v.trim().is_empty()
        && v.len() <= 200
        && !matches!(v, "__proto__" | "prototype" | "constructor")
}
fn bounded(v: &Value, max: usize) -> Option<()> {
    (v.is_null() || v.as_str().is_some_and(|s| s.encode_utf16().count() <= max)).then_some(())
}

pub(super) fn native(params: &Value) -> Option<Vec<ElicitationField>> {
    if params["inputType"] != "question" {
        return None;
    }
    text(&params["toolCallId"], 512)?;
    let qs = params["schema"]["questions"].as_array()?;
    if !(1..=8).contains(&qs.len()) {
        return None;
    }
    let mut ids = HashSet::new();
    let mut titles = HashSet::new();
    qs.iter()
        .map(|q| {
            let title = text(&q["question"], 2000)?;
            let id = q["id"].as_str()?;
            if !key(id) || !ids.insert(id) || !titles.insert(title) {
                return None;
            }
            let mut options = Vec::new();
            let mut seen = HashSet::new();
            if !q["options"].is_null() {
                let rows = q["options"].as_array()?;
                if rows.len() > 16 {
                    return None;
                }
                for row in rows {
                    let label = text(&row["label"], 500)?;
                    if !seen.insert(label) {
                        return None;
                    }
                    bounded(&row["description"], 1000)?;
                    let display = row["description"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .map_or_else(|| label.to_owned(), |d| format!("{label} - {d}"));
                    options.push(ElicitationFieldOption {
                        key: label.into(),
                        label: display,
                        value: json!(label),
                    });
                }
            }
            let multi = !options.is_empty() && q["multiSelect"] == true;
            Some(ElicitationField {
                id: id.into(),
                title: title.into(),
                description: None,
                required: true,
                format: None,
                field_type: if multi { "array" } else { "string" }.into(),
                min_length: options.is_empty().then_some(1),
                max_length: options.is_empty().then_some(2000),
                minimum: None,
                maximum: None,
                min_items: multi.then_some(1),
                max_items: multi.then_some(options.len()),
                default_value: None,
                options,
            })
        })
        .collect()
}

fn choices(schema: &Value) -> Option<Vec<ElicitationFieldOption>> {
    let choices = schema
        .get("oneOf")
        .or_else(|| schema.get("anyOf"))
        .or_else(|| schema.get("enum"));
    let Some(items) = choices else {
        return Some(Vec::new());
    };
    let rows = items.as_array()?;
    if rows.is_empty() || rows.len() > 64 {
        return None;
    }
    let mut seen = HashSet::new();
    rows.iter()
        .enumerate()
        .map(|(i, item)| {
            let value = item.get("const").unwrap_or(item);
            let fallback = match value {
                Value::String(_) => text(value, 1000)?.to_owned(),
                Value::Number(_) | Value::Bool(_) => value.to_string(),
                _ => return None,
            };
            if !seen.insert(value) {
                return None;
            }
            let label = match item.get("title").or_else(|| schema["enumNames"].get(i)) {
                Some(title) => text(title, 1000)?.to_owned(),
                None => fallback,
            };
            Some(ElicitationFieldOption {
                key: format!("option:{i}"),
                label,
                value: value.clone(),
            })
        })
        .collect()
}

pub(super) fn form(params: &Value) -> Option<Vec<ElicitationField>> {
    bounded(&params["message"], 8000)?;
    let schema = &params["requestedSchema"];
    if params["mode"] != "form" || schema["type"] != "object" {
        return None;
    }
    let props = schema["properties"].as_object()?;
    if props.len() > 32 || (props.is_empty() && text(&params["message"], 8000).is_none()) {
        return None;
    }
    let mut required = HashSet::new();
    if let Some(list) = schema.get("required") {
        for name in list.as_array()? {
            let name = name.as_str()?;
            if !props.contains_key(name) {
                return None;
            }
            required.insert(name);
        }
    }
    props
        .iter()
        .map(|(id, s)| {
            if !key(id) {
                return None;
            }
            bounded(&s["title"], 2000)?;
            bounded(&s["description"], 2000)?;
            let kind = s["type"].as_str()?;
            let options = match kind {
                "array" => {
                    let opts = choices(&s["items"])?;
                    if opts.is_empty() || s["minItems"].as_u64().unwrap_or(0) > opts.len() as u64 {
                        return None;
                    }
                    opts
                }
                "string" | "integer" | "number" => choices(s)?,
                "boolean" if s.get("oneOf").is_some() || s.get("enum").is_some() => choices(s)?,
                "boolean" => [true, false]
                    .into_iter()
                    .map(|b| ElicitationFieldOption {
                        key: b.to_string(),
                        label: b.to_string(),
                        value: json!(b),
                    })
                    .collect(),

                _ => return None,
            };
            let field = ElicitationField {
                id: id.into(),
                title: s["title"].as_str().unwrap_or(id).into(),
                description: s["description"].as_str().map(str::to_owned),
                field_type: kind.into(),
                format: s["format"].as_str().map(str::to_owned),
                required: required.contains(id.as_str()),
                options,
                min_length: s["minLength"].as_u64().map(|n| n as usize),
                max_length: (kind == "string")
                    .then(|| s["maxLength"].as_u64().unwrap_or(8000).min(8000) as usize),
                minimum: s["minimum"].as_f64(),
                maximum: s["maximum"].as_f64(),
                min_items: s["minItems"].as_u64().map(|n| n as usize),
                max_items: s["maxItems"].as_u64().map(|n| n as usize),
                default_value: s.get("default").filter(|d| !d.is_null()).cloned(),
            };
            if field.field_type != "array"
                && field
                    .options
                    .iter()
                    .any(|opt| !field.accepts_answer(&opt.value))
            {
                return None;
            }
            if field
                .default_value
                .as_ref()
                .is_some_and(|v| !field.accepts_answer(v))
            {
                return None;
            }
            Some(field)
        })
        .collect()
}

pub(super) fn valid(fields: &[ElicitationField], map: &Map<String, Value>) -> bool {
    map.keys().all(|id| fields.iter().any(|f| f.id == *id))
        && fields.iter().all(|field| match map.get(&field.id) {
            Some(v) => field.accepts_answer(v),
            None => !field.required,
        })
}
