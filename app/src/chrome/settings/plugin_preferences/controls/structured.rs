//! Lists and tables both follow the schema in the declaration. Retain typed
//! values (including optional object keys) while editing and reordering rows.
use super::*;
const LIMIT: usize = 512;

fn new_item(s: &Value, budget: &mut usize) -> Option<Value> {
    *budget = budget.checked_sub(1)?;
    if let Some(v) = s.get("const").or_else(|| s["enum"].get(0)) {
        return Some(v.clone());
    }
    Some(match s["type"].as_str() {
        Some("boolean") => json!(false),
        Some("number" | "integer") => {
            let n = s["minimum"]
                .as_f64()
                .unwrap_or_else(|| s["maximum"].as_f64().unwrap_or(0.).min(0.));
            if s["type"] == "integer" {
                json!(if s.get("minimum").is_some() {
                    n.ceil() as i64
                } else {
                    n.floor() as i64
                })
            } else {
                json!(n)
            }
        }
        Some("object") => {
            let mut v = json!({});
            for key in s["required"].as_array().into_iter().flatten() {
                let k = key.as_str()?;
                v[k] = new_item(&s["properties"][k], budget)?;
            }
            v
        }
        Some("array") => {
            let mut a = Vec::new();
            for _ in 0..s["minItems"].as_u64().unwrap_or(0) {
                a.push(new_item(&s["items"], budget)?)
            }
            Value::Array(a)
        }
        Some("null") => Value::Null,
        _ => json!(""),
    })
}
fn escape(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}
fn label(v: &Value) -> String {
    v.as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| v.to_string())
}

fn change(
    view: &mut SettingsWindowView,
    i: usize,
    path: &str,
    w: &mut Window,
    cx: &mut Context<SettingsWindowView>,
    edit: impl FnOnce(&mut Value),
) {
    let Some(f) = view.plugin_preferences.as_mut() else {
        return;
    };
    let Some(row) = f.rows.get_mut(i) else { return };
    if row.value.is_null() {
        row.value = json!([])
    }
    if let Some(item) = row.value.pointer_mut(path) {
        edit(item)
    } else {
        return;
    }
    let next = row.value.clone();
    view.store_preference(i, Some(next), w, cx);
}

pub(super) fn fields(
    i: usize,
    s: &Value,
    v: &Value,
    w: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> Vec<Edit> {
    let mut out = Vec::new();
    let mut stack = vec![(s, v, String::new())];
    let mut remaining = LIMIT;
    while let Some((schema, value, path)) = stack.pop() {
        if remaining == 0 {
            break;
        }
        remaining -= 1;
        if schema.get("const").is_some() || schema["enum"].is_array() {
            continue;
        }
        match schema["type"].as_str() {
            Some("array") => {
                for (j, x) in value
                    .as_array()
                    .map_or(&[][..], Vec::as_slice)
                    .iter()
                    .take(remaining)
                    .enumerate()
                    .rev()
                {
                    stack.push((&schema["items"], x, format!("{path}/{j}")));
                }
            }
            Some("object") => {
                if let Some(props) = schema["properties"].as_object() {
                    for (k, prop) in props.iter().rev() {
                        if let Some(x) = value.get(k) {
                            stack.push((prop, x, format!("{path}/{}", escape(k))))
                        }
                    }
                }
            }
            Some("boolean" | "null") => {}
            _ => {
                let numeric = matches!(schema["type"].as_str(), Some("number" | "integer"));
                out.push(line(
                    i,
                    label(value),
                    String::new(),
                    false,
                    w,
                    cx,
                    move |view, text, w, cx| {
                        let next = if numeric {
                            let Ok(n) = text.parse::<serde_json::Number>() else {
                                if let Some(f) = view.plugin_preferences.as_mut() {
                                    f.rows[i].error = Some("Invalid number".into());
                                    cx.notify()
                                }
                                return;
                            };
                            Value::Number(n)
                        } else {
                            Value::String(text)
                        };
                        if view
                            .plugin_preferences
                            .as_ref()
                            .and_then(|f| f.rows.get(i))
                            .is_some_and(|r| {
                                r.error.is_some() || r.value.pointer(&path) != Some(&next)
                            })
                        {
                            change(view, i, &path, w, cx, |v| *v = next)
                        }
                    },
                ));
            }
        }
    }
    out
}

pub(super) fn render(
    view: &SettingsWindowView,
    i: usize,
    d: &Value,
    row: &Row,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let mut inputs = row.inputs.iter();
    node(
        view,
        i,
        &d["valueSchema"],
        &row.value,
        String::new(),
        &mut inputs,
        &mut { LIMIT },
        cx,
    )
}

fn node<'a>(
    view: &SettingsWindowView,
    i: usize,
    s: &Value,
    v: &Value,
    path: String,
    fields: &mut std::slice::Iter<'a, Edit>,
    budget: &mut usize,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    if *budget == 0 {
        return div().child("Too many fields").into_any_element();
    }
    *budget -= 1;
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let key = format!("pset-{i}-{}", *budget);
    let button = |name: String, icon| {
        NcButton::new(SharedString::from(format!("{key}-{name}")), &ui)
            .variant(NcButtonVariant::Ghost)
            .size(NcButtonSize::Xs)
            .icon(icon)
    };
    if let Some(fixed) = s.get("const") {
        return div().child(label(fixed)).into_any_element();
    }
    if let Some(choices) = s["enum"].as_array() {
        let options = choices
            .iter()
            .enumerate()
            .map(|(j, x)| (j.to_string(), label(x)))
            .collect();
        let index = choices
            .iter()
            .position(|x| x == v)
            .unwrap_or_default()
            .to_string();
        let items = choices.clone();
        return select(
            &key,
            view,
            &tokens,
            index,
            options,
            180.,
            move |view, k, w, cx| {
                if let Some(item) = k.parse::<usize>().ok().and_then(|n| items.get(n)) {
                    change(view, i, &path, w, cx, |v| *v = item.clone())
                }
            },
            cx,
        )
        .into_any_element();
    }
    let mut block = div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .border_1()
        .border_color(ui.border)
        .rounded_md()
        .p(px(8.));
    match s["type"].as_str() {
        Some("array") => {
            let items = v.as_array().map_or(&[][..], Vec::as_slice);
            for (j, x) in items.iter().enumerate() {
                if *budget == 0 {
                    block = block.child("Too many fields");
                    break;
                }
                let child = node(
                    view,
                    i,
                    &s["items"],
                    x,
                    format!("{path}/{j}"),
                    fields,
                    budget,
                    cx,
                );
                let mut row = div()
                    .flex()
                    .gap(px(4.))
                    .child(div().flex_1().min_w_0().child(child));
                for (name, icon, idx) in [
                    ("up", IconName::ArrowUp, j.checked_sub(1)),
                    ("down", IconName::ArrowDown, Some(j + 1)),
                    ("delete", IconName::Trash, None),
                ] {
                    let parent = path.clone();
                    let enabled = if name == "delete" {
                        items.len() > s["minItems"].as_u64().unwrap_or(0) as usize
                    } else {
                        idx.is_some_and(|n| n < items.len())
                    };
                    row = row.child(
                        button(format!("{name}-{j}"), icon)
                            .disabled(!enabled)
                            .on_click(cx.listener(move |view, _, w, cx| {
                                change(view, i, &parent, w, cx, |v| {
                                    let Some(a) = v.as_array_mut().filter(|a| j < a.len()) else {
                                        return;
                                    };
                                    if let Some(k) = idx {
                                        if k < a.len() {
                                            a.swap(j, k)
                                        }
                                    } else {
                                        a.remove(j);
                                    }
                                })
                            })),
                    );
                }
                block = block.child(row)
            }
            let new = new_item(&s["items"], &mut { *budget });
            block
                .child(
                    button("add".into(), IconName::Plus)
                        .disabled(
                            new.is_none()
                                || items.len()
                                    >= s["maxItems"].as_u64().unwrap_or(u64::MAX) as usize,
                        )
                        .on_click(cx.listener(move |view, _, w, cx| {
                            change(view, i, &path, w, cx, |v| {
                                if let (Some(a), Some(x)) = (v.as_array_mut(), &new) {
                                    a.push(x.clone())
                                }
                            })
                        })),
                )
                .into_any_element()
        }
        Some("object") => {
            for (j, (name, prop)) in s["properties"]
                .as_object()
                .into_iter()
                .flatten()
                .enumerate()
            {
                if *budget == 0 {
                    break;
                }
                let exists = v.get(name).is_some();
                let mut heading = div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .child(name.clone());
                if !s["required"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|x| x == name))
                {
                    let parent = path.clone();
                    let k = name.clone();
                    let new = new_item(prop, &mut { *budget });
                    heading = heading.child(
                        button(
                            j.to_string(),
                            if exists {
                                IconName::Trash
                            } else {
                                IconName::Plus
                            },
                        )
                        .disabled(!exists && new.is_none())
                        .on_click(cx.listener(move |view, _, w, cx| {
                            change(view, i, &parent, w, cx, |v| {
                                if let Some(obj) = v.as_object_mut() {
                                    if exists {
                                        obj.remove(&k);
                                    } else if let Some(item) = &new {
                                        obj.insert(k.clone(), item.clone());
                                    }
                                }
                            })
                        })),
                    );
                }
                block = block.child(heading);
                if exists {
                    block = block.child(node(
                        view,
                        i,
                        prop,
                        &v[name],
                        format!("{path}/{}", escape(name)),
                        fields,
                        budget,
                        cx,
                    ))
                }
            }
            block.into_any_element()
        }
        Some("boolean") => NcCheckbox::new(SharedString::from(key), v == true, &ui)
            .on_change(view_value_cb(cx, move |view, b: bool, w, cx| {
                change(view, i, &path, w, cx, |v| *v = json!(b))
            }))
            .into_any_element(),
        Some("null") => div().child("null").into_any_element(),
        _ => fields
            .next()
            .map(|edit| {
                div()
                    .debug_selector(move || format!("{key}-input"))
                    .w(px(224.))
                    .child(field(edit, &ui, false))
                    .into_any_element()
            })
            .unwrap_or_else(|| div().into_any_element()),
    }
}
