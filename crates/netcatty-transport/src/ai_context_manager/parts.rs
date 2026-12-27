use super::text::{self, units, Counts};
use crate::ai::secret_redaction::{redact_secrets_for_model, redact_secrets_in_value_for_model};
use crate::ai::tool_integrity::{ModelMessage, ModelMessageContent};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

fn image(p: &Value) -> bool {
    p["type"] == "image"
        || p["type"] == "file"
            && p["mediaType"]
                .as_str()
                .is_some_and(|s| s.to_ascii_lowercase().starts_with("image/"))
}

pub(super) fn count(parts: &[Value], counts: &mut Counts) {
    static CROP: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r#""crop"\s*:|\bcrop="#).unwrap());
    let crop = parts
        .iter()
        .any(|p| p["type"] == "text" && p["text"].as_str().is_some_and(|s| CROP.is_match(s)));
    for p in parts {
        if image(p) {
            let name = p["filename"]
                .as_str()
                .unwrap_or_default()
                .to_ascii_lowercase();
            counts.vision += if crop || name.contains("snip") || name.contains("crop") {
                600
            } else {
                1200
            };
        } else if p["type"] == "tool-result"
            && p["output"]["type"] == "content"
            && p["output"]["value"].is_array()
        {
            counts.add(
                &json!({"type":"tool-result","toolCallId":p["toolCallId"],"toolName":p["toolName"]}).to_string(),
            );
            count(p["output"]["value"].as_array().unwrap(), counts);
        } else {
            counts.add(&p.to_string());
        }
    }
}

fn part_text(value: &Value) -> String {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| v["type"] == "text")
        .filter_map(|v| v["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

fn omit_image(part: &mut Value, tool: bool) {
    let mut details = vec![];
    for key in ["filename", "mediaType"] {
        if let Some(s) = part[key].as_str() {
            details.push(format!("{key}={s}"));
        }
    }
    let label = if part["type"] == "image" {
        "image"
    } else {
        "file"
    };
    let text = if tool {
        if details.is_empty() {
            "[image omitted for request size]".into()
        } else {
            format!("[image omitted for request size: {}]", details.join(", "))
        }
    } else {
        let Some(payload) = part[if label == "image" { "image" } else { "data" }].as_str() else {
            return;
        };
        details.push(format!("{} chars", units(payload)));
        format!(
            "[{label} attachment omitted to keep the AI request small: {}]",
            details.join(", ")
        )
    };
    *part = json!({"type":"text","text":text});
}

fn fit(s: &str, limit: usize) -> String {
    if limit == 0 {
        text::truncate(&text::compress(s), 4000)
    } else {
        text::truncate(s, limit.saturating_add(2048.max(limit / 2)))
    }
}

pub(super) fn compress(messages: &mut [ModelMessage], preserve: bool, limit: usize) {
    let plain = |s: &str| text::truncate(&text::compress(s), 8000);
    for m in messages {
        let parts = match &mut m.content {
            ModelMessageContent::Text(s) => {
                if m.role != "user" {
                    *s = plain(s);
                }
                continue;
            }
            ModelMessageContent::Parts(parts) => parts,
        };
        for p in parts {
            match p["type"].as_str() {
                Some("text") if m.role != "user" => {
                    if let Some(s) = p["text"].as_str() {
                        p["text"] = plain(s).into();
                    }
                }
                Some("file" | "image") if !preserve || !image(p) => omit_image(p, false),
                Some("tool-result") => {
                    let Some(output) = p.get_mut("output") else {
                        continue;
                    };
                    let raw = match output["type"].as_str() {
                        Some("content") => {
                            if let Some(entries) = output["value"].as_array_mut() {
                                for entry in entries {
                                    if entry["type"] == "file" && (!preserve || !image(entry)) {
                                        omit_image(entry, true);
                                    }
                                    if entry["type"] == "text" {
                                        if let Some(s) = entry["text"].as_str() {
                                            if units(s)
                                                > if limit == 0 { 4000 } else { limit as u64 }
                                            {
                                                entry["text"] = fit(s, limit).into();
                                            }
                                        }
                                    }
                                }
                            }
                            continue;
                        }
                        Some("text") => match output["value"].as_str() {
                            Some(s) => s.to_owned(),
                            None => continue,
                        },
                        Some("json") => output["value"].to_string(),
                        _ => continue,
                    };
                    let reduced = fit(&raw, limit);
                    if reduced != raw {
                        output["type"] = "text".into();
                        output["value"] = reduced.into();
                    }
                }
                _ => {}
            }
        }
    }
}

fn read_key(name: &str, args: &Value) -> Option<String> {
    let field = |key: &str, default: &str| match &args[key] {
        Value::Null => default.to_owned(),
        Value::String(s) => s.clone(),
        v => v.to_string(),
    };
    Some(match name {
        "terminal_poll" | "terminal.poll" => format!(
            "terminal-poll:{}:{}",
            args["jobId"].as_str()?,
            field("offset", "0")
        ),
        "terminal_read_context" | "terminal.read_context" => format!(
            "terminal-context:{}:{}:{}:{}",
            args["sessionId"].as_str()?,
            field("range", "viewport"),
            field("startLine", ""),
            field("maxLines", "")
        ),
        "sftp_read" | "sftp.read" | "sftp_read_file" => format!(
            "read:{}:{}",
            args["sessionId"].as_str().unwrap_or_default(),
            args["path"]
                .as_str()
                .or_else(|| args["remotePath"].as_str())?
        ),
        "read_attachment" | "harness.read_attachment" => {
            let key = ["attachmentId", "id", "filename", "name"]
                .into_iter()
                .find(|k| !args[*k].is_null())?;
            format!("attachment:{}", field(key, ""))
        }
        _ => return None,
    })
}

fn read_only(name: &str) -> bool {
    let mut read = false;
    for token in name.to_ascii_lowercase().split(['.', '_', '-']) {
        match token {
            "write" | "set" | "update" | "create" | "delete" | "remove" | "start" | "stop"
            | "close" | "execute" | "exec" | "run" | "upload" | "download" | "move" | "copy"
            | "rename" | "kill" => return false,
            "read" | "get" | "list" | "search" | "fetch" | "inspect" | "status" | "info"
            | "poll" => read = true,
            _ => {}
        }
    }
    read
}

fn redact_result(output: &mut Value) {
    let redact_text = |s: &str| {
        let safe = netcatty_domain::model_redaction::redact_result(s);
        if let Ok(value @ (Value::Object(_) | Value::Array(_))) =
            serde_json::from_str::<Value>(&safe)
        {
            let masked = redact_secrets_in_value_for_model(&value, None);
            if masked == value {
                safe
            } else {
                masked.to_string()
            }
        } else {
            redact_secrets_for_model(&safe, None)
        }
    };
    if output["type"] == "content" {
        if let Some(parts) = output["value"].as_array_mut() {
            for p in parts {
                if let Some(s) = p["text"].as_str() {
                    p["text"] = redact_text(s).into();
                }
            }
        }
    } else if let Some(value) = output.get_mut("value") {
        if let Some(s) = value.as_str() {
            *value = redact_text(s).into();
        } else {
            *value = redact_secrets_in_value_for_model(value, None);
        }
    }
}

fn screen(parts: &mut [Value], screens: &mut usize) {
    if !parts.iter().any(image) {
        return;
    }
    *screens += 1;
    if *screens > 2 {
        for p in parts.iter_mut().filter(|p| image(p)) {
            *p = json!({"type":"text","text":"[earlier remote desktop screenshot omitted: superseded by newer captures]"});
        }
    }
}

pub(super) fn prune(messages: &mut [ModelMessage], pressure: bool) {
    let mut pending: HashMap<String, Vec<(String, Value)>> = HashMap::new();
    let mut matched = HashMap::new();
    for (i, m) in messages.iter_mut().enumerate() {
        let parts = match &mut m.content {
            ModelMessageContent::Text(t) => {
                *t = redact_secrets_for_model(t, None);
                continue;
            }
            ModelMessageContent::Parts(p) => p,
        };
        for (j, p) in parts.iter_mut().enumerate() {
            if p["type"] == "text" {
                if let Some(s) = p["text"].as_str() {
                    p["text"] = redact_secrets_for_model(s, None).into();
                }
            }
            let Some(id) = p["toolCallId"].as_str().map(str::to_owned) else {
                continue;
            };
            if m.role == "assistant" && p["type"] == "tool-call" {
                let name = p["toolName"].as_str().unwrap_or_default().to_owned();
                if let Some(input) = p.get_mut("input") {
                    *input = redact_secrets_in_value_for_model(input, None);
                }
                pending
                    .entry(id)
                    .or_default()
                    .push((name, p["input"].clone()));
            } else if m.role == "tool" && p["type"] == "tool-result" {
                if let Some(meta) = pending.get_mut(&id).and_then(Vec::pop) {
                    matched.insert((i, j), meta);
                }
                if let Some(out) = p.get_mut("output") {
                    redact_result(out);
                }
            }
        }
    }
    let mut seen = HashSet::new();
    let mut terminals = HashMap::new();
    let mut age = 0;
    let mut screens = 0;
    for (i, m) in messages.iter_mut().enumerate().rev() {
        if m.role == "user" {
            age += 1;
            if let ModelMessageContent::Parts(parts) = &mut m.content {
                if parts.iter().any(|p| {
                    p["type"] == "text"
                        && p["text"]
                            .as_str()
                            .is_some_and(|s| s.starts_with("[Captured remote desktop frame:"))
                }) {
                    screen(parts, &mut screens);
                }
            }
        }
        if m.role != "tool" {
            continue;
        }
        let ModelMessageContent::Parts(parts) = &mut m.content else {
            continue;
        };
        for (j, p) in parts.iter_mut().enumerate().rev() {
            let Some((name, args)) = matched.get(&(i, j)) else {
                continue;
            };
            if p["output"]["type"] == "content" {
                if let Some(items) = p["output"]["value"].as_array_mut() {
                    screen(items, &mut screens);
                }
            }
            if !pressure {
                continue;
            }
            let out = &p["output"];
            let value = &out["value"];
            let s = match out["type"].as_str() {
                Some("text") => value.as_str().unwrap_or_default().to_owned(),
                Some("content") => part_text(value),
                _ => String::new(),
            };
            let terminal = if matches!(name.as_str(), "terminal_execute" | "terminal.execute") {
                args["sessionId"]
                    .as_str()
                    .map(|sid| {
                        let count = terminals.entry(sid).or_insert(0);
                        *count += 1;
                        *count > 2
                    })
                    .unwrap_or_default()
            } else {
                false
            };
            if p["isError"] == true
                || out["type"].as_str().is_some_and(|t| t.starts_with("error"))
                || value["ok"] == false
                || value["error"].is_string()
                || s.to_ascii_lowercase().contains("error")
                || s.contains("[cached]")
                || s.starts_with("[superseded read:")
                || s.starts_with("[earlier terminal output omitted:")
            {
                continue;
            }
            let len = units(&s);
            let replacement =
                if let Some(key) = read_key(name, args).filter(|k| !seen.insert(k.clone())) {
                    format!("[superseded read: {key}]")
                } else if terminal {
                    format!(
                        "[earlier terminal output omitted: command={}]",
                        args["command"].as_str().unwrap_or("unknown")
                    )
                } else if age > 10 && read_only(name) {
                    format!("[older tool result omitted: tool={name}, chars={len}]")
                } else if age >= 3 && len > 4000 {
                    text::edges(
                        &s,
                        1500,
                        1500,
                        &format!(
                            "\n\n[... tool result shortened: {} chars omitted ...]\n\n",
                            len - 3000
                        ),
                    )
                } else {
                    continue;
                };
            p["output"] = json!({"type":"text","value":replacement});
        }
    }
}
