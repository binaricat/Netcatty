//! Script form rules shared by the automation bridge and native dialog.
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub label: String,
    pub value: String,
    pub description: String,
    pub disabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Condition {
    field: String,
    op: &'static str,
    value: Value,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptFormField {
    pub name: String,
    pub label: String,
    pub field_type: String,
    pub description: String,
    pub placeholder: String,
    pub default_value: Value,
    pub options: Vec<Choice>,
    pub required: bool,
    condition: Option<Condition>,
    limits: [Option<serde_json::Number>; 3],
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FormLabels {
    pub title: String,
    pub submit: String,
    pub cancel: String,
}

#[derive(Debug, PartialEq)]
pub enum Issue {
    Required,
    Number,
    Min(f64),
    Max(f64),
    Step(f64),
}

#[derive(Default)]
pub struct Evaluation {
    pub visible: HashSet<String>,
    pub errors: HashMap<String, Issue>,
    pub values: Map<String, Value>,
}

fn text(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        _ => v.to_string(),
    }
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

fn trim_js(s: &str) -> &str {
    s.trim_matches(|c: char| c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}'))
}

// Number(value) in the script bridge and the renderer. An exactly empty
// string is handled separately as an unset field before this conversion.
fn number(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_bool().map(|b| if b { 1.0 } else { 0.0 }))
        .or_else(|| {
            let s = trim_js(v.as_str()?);
            if s.is_empty() {
                return Some(0.0);
            }
            let radix = match s.get(..2) {
                Some("0x" | "0X") => 16,
                Some("0o" | "0O") => 8,
                Some("0b" | "0B") => 2,
                _ => return s.parse().ok(),
            };
            let digits = &s[2..];
            if digits.is_empty() {
                return None;
            }
            digits.chars().try_fold(0.0, |n, c| {
                Some(n * f64::from(radix) + f64::from(c.to_digit(radix)?))
            })
        })
        .filter(|n| n.is_finite())
}

fn matches_step(n: f64, step: f64, base: f64) -> bool {
    let q = (n - base) / step;
    (q - q.round()).abs() < 1e-9
}

fn condition(spec: &Value, seen: &HashSet<String>) -> Result<Option<Condition>, String> {
    if spec.is_null() {
        return Ok(None);
    }
    let field = trim_js(&text(&spec["field"])).to_owned();
    if !seen.contains(&field) {
        return Err(format!(
            "Dialog visibleWhen must reference an earlier field: {field}"
        ));
    }
    let mut ops = ["equals", "notEquals", "truthy", "falsy"]
        .into_iter()
        .filter(|op| spec.get(*op).is_some());
    let Some(op) = ops.next() else {
        return Err("Dialog visibleWhen requires a condition operator".into());
    };
    let value = spec[op].clone();
    if ops.next().is_some()
        || !matches!(value, Value::Bool(_) | Value::Number(_) | Value::String(_))
        || (matches!(op, "truthy" | "falsy") && value != true)
    {
        return Err(format!("Invalid visibleWhen condition on {field}"));
    }
    Ok(Some(Condition { field, op, value }))
}

pub fn parse_fields(raw: &Value) -> Result<Vec<ScriptFormField>, String> {
    let specs = raw
        .as_array()
        .filter(|v| !v.is_empty())
        .ok_or("Dialog form requires at least one field")?;
    let mut seen = HashSet::new();
    let mut fields = Vec::new();
    for spec in specs {
        let name = trim_js(&text(&spec["name"])).to_owned();
        if name.is_empty()
            || matches!(name.as_str(), "__proto__" | "prototype" | "constructor")
            || seen.contains(&name)
        {
            return Err(format!(
                "Invalid or duplicate dialog form field name: {name}"
            ));
        }
        let kind = text(&spec["type"]);
        let default = &spec["defaultValue"];
        let mut field = ScriptFormField {
            label: spec["label"].as_str().unwrap_or(&name).into(),
            name: name.clone(),
            field_type: kind.clone(),
            default_value: default.clone(),
            description: text(&spec["description"]),
            placeholder: text(&spec["placeholder"]),
            options: vec![],
            required: spec["required"].as_bool().unwrap_or(kind != "checkbox"),
            condition: condition(&spec["visibleWhen"], &seen)?,
            limits: Default::default(),
        };
        match kind.as_str() {
            "checkbox" => field.default_value = json!(truthy(default)),
            "textarea" => field.default_value = json!(text(default)),
            "select" | "radio" => {
                let mut values = HashSet::new();
                for o in spec["options"]
                    .as_array()
                    .ok_or("Dialog field requires options")?
                {
                    let value = if o.is_string() {
                        text(o)
                    } else {
                        text(&o["value"])
                    };
                    if value.is_empty() || !values.insert(value.clone()) {
                        return Err(format!("Invalid or duplicate option in {name}"));
                    }
                    field.options.push(Choice {
                        label: o["label"].as_str().unwrap_or(&value).into(),
                        value,
                        description: text(&o["description"]),
                        disabled: truthy(&o["disabled"]),
                    });
                }
                let mut enabled = field.options.iter().filter(|o| !o.disabled);
                let preferred = text(default);
                let selected = enabled
                    .clone()
                    .find(|o| o.value == preferred)
                    .or_else(|| enabled.next())
                    .ok_or("Dialog field requires at least one enabled option")?;
                field.default_value = json!(selected.value);
            }
            "number" => {
                for (i, key) in ["min", "max", "step", "defaultValue"].iter().enumerate() {
                    let raw = &spec[*key];
                    if raw.is_null() || raw == "" {
                        if i == 3 {
                            field.default_value = Value::Null;
                        }
                        continue;
                    }
                    let n = number(raw).ok_or_else(|| format!("Invalid {key} for {name}"))?;
                    if i == 3 {
                        field.default_value = json!(n);
                    } else {
                        field.limits[i] = serde_json::Number::from_f64(n);
                    }
                }
                let [min, max, step] = field.bounds();
                if step.is_some_and(|n| n <= 0.)
                    || min.zip(max).is_some_and(|(a, b)| a > b)
                    || field
                        .default_value
                        .as_f64()
                        .is_some_and(|n| field.check_number(n).is_some())
                {
                    return Err(format!("Invalid number constraints or default for {name}"));
                }
            }
            _ => return Err(format!("Unsupported dialog field type: {kind}")),
        }
        seen.insert(name);
        fields.push(field);
    }
    Ok(fields)
}

impl ScriptFormField {
    fn bounds(&self) -> [Option<f64>; 3] {
        self.limits
            .each_ref()
            .map(|v| v.as_ref().and_then(|n| n.as_f64()))
    }

    fn check_number(&self, n: f64) -> Option<Issue> {
        let [min, max, step] = self.bounds();
        if let Some(x) = min.filter(|x| n < *x) {
            return Some(Issue::Min(x));
        }
        if let Some(x) = max.filter(|x| n > *x) {
            return Some(Issue::Max(x));
        }
        let base = min.or_else(|| self.default_value.as_f64()).unwrap_or(0.);
        step.filter(|x| !matches_step(n, *x, base)).map(Issue::Step)
    }
}

pub fn evaluate(fields: &[ScriptFormField], raw: &Map<String, Value>) -> Evaluation {
    let mut result = Evaluation::default();
    for f in fields {
        if let Some(c) = &f.condition {
            if !result.visible.contains(&c.field) {
                continue;
            }
            let value = result.values.get(&c.field).unwrap_or(&Value::Null);
            let equal = if value.is_number() && c.value.is_number() {
                value.as_f64() == c.value.as_f64()
            } else {
                value == &c.value
            };
            let shown = match c.op {
                "equals" => equal,
                "notEquals" => !equal,
                "truthy" => truthy(value),
                _ => !truthy(value),
            };
            if !shown {
                continue;
            }
        }
        result.visible.insert(f.name.clone());
        let mut value = raw.get(&f.name).unwrap_or(&f.default_value).clone();
        let issue = match f.field_type.as_str() {
            "checkbox" => (f.required && value != true).then_some(Issue::Required),
            "number" if value.is_null() || value == "" => {
                value = Value::Null;
                f.required.then_some(Issue::Required)
            }
            "number" => {
                if let Some(n) = number(&value) {
                    value = json!(n);
                    f.check_number(n)
                } else {
                    Some(Issue::Number)
                }
            }
            _ => (f.required && trim_js(&text(&value)).is_empty()).then_some(Issue::Required),
        };
        if let Some(issue) = issue {
            result.errors.insert(f.name.clone(), issue);
        }
        if !value.is_null() {
            result.values.insert(f.name.clone(), value);
        }
    }
    result
}

#[cfg(test)]
mod tests;
