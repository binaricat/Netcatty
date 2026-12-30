//! Agent question IDs are routing keys, not content. Transform only the display
//! strings on the way in, and protect all answer values in one batch on the way out.
use super::*;
use std::collections::HashSet;

pub(crate) async fn protect_answer(value: Value) -> Result<Value, String> {
    protect_fields(value, &[]).await
}

pub(crate) async fn protect_fields(mut value: Value, secrets: &[String]) -> Result<Value, String> {
    let Some(privacy) = active() else {
        return Ok(value);
    };
    // Even a previously disabled policy can be enabled while the form is open.
    check_handoff().await?;
    if !privacy.enabled {
        return Ok(value);
    }
    let bridge = privacy.answer_policy.as_ref().ok_or(PRIVACY_ERROR)?;
    let chat = privacy.chat_session_id.as_str();
    let mut known = HashSet::new();
    visit(
        &mut value,
        secrets,
        false,
        0,
        &mut 0,
        &mut |v, sensitive| {
            let text: &str = match v {
                Value::String(text) => text,
                Value::Bool(_) | Value::Number(_) if sensitive => {
                    *v = Value::String(v.to_string());
                    v.as_str().unwrap()
                }
                _ => return Ok(()),
            };
            if text.len() > 1024 * 1024 {
                return Err(PRIVACY_ERROR.into());
            }
            if sensitive {
                if !text.is_empty() {
                    known.insert(text.to_owned());
                }
            } else {
                let masked = redact_secrets_for_model(text, None);
                if masked != text {
                    for range in terminal_mask_ranges(text, &masked).ok_or(PRIVACY_ERROR)? {
                        known.insert(text[range].to_owned());
                    }
                }
            }
            if known.len() > 512 {
                return Err(PRIVACY_ERROR.into());
            }
            Ok(())
        },
    )?;
    let mut state = bridge.state.lock();
    if state.invalid_policy
        || state.retired.contains(chat)
        || state.pinned_enabled.get(chat) != Some(&true)
    {
        return Err(PRIVACY_ERROR.into());
    }
    // Existing opaque placeholders may occur inside a longer answer. Never
    // issue a new alias for them or let a rule rewrite their numeric IDs.
    let mut literals = HashSet::new();
    for value in known {
        let mut from = 0;
        for range in alias_ranges(&state, chat, &value) {
            if from < range.start {
                literals.insert(value[from..range.start].to_owned());
            }
            from = range.end;
        }
        if from < value.len() {
            literals.insert(value[from..].to_owned());
        }
    }
    let mut known = literals;
    // Some answers are copies of protected values from the prompt or a previous question.
    if let Some(previous) = state.forward_maps.get(chat) {
        known.extend(previous.keys().filter(|s| !s.is_empty()).cloned());
    }
    if known.len() > 4096 || known.iter().map(String::len).sum::<usize>() > 1024 * 1024 {
        return Err(PRIVACY_ERROR.into());
    }
    let extra = if known.is_empty() {
        None
    } else {
        let mut literals: Vec<_> = known.into_iter().collect();
        literals.sort_unstable_by_key(|s| std::cmp::Reverse(s.len()));
        let escaped = literals
            .iter()
            .map(|s| regex::escape(s))
            .collect::<Vec<_>>()
            .join("|");
        Some(Regex::new(&escaped).map_err(|_| PRIVACY_ERROR)?)
    };
    visit(&mut value, secrets, false, 0, &mut 0, &mut |v, _| {
        if let Value::String(s) = v {
            let mut from = 0;
            let mut output = String::with_capacity(s.len());
            for range in alias_ranges(&state, chat, s) {
                output.push_str(&PolicyModelPrivacyBridge::redact_string_locked(
                    &mut state,
                    chat,
                    &s[from..range.start],
                    extra.as_ref(),
                ));
                from = range.end;
                output.push_str(&s[range]);
            }
            output.push_str(&PolicyModelPrivacyBridge::redact_string_locked(
                &mut state,
                chat,
                &s[from..],
                extra.as_ref(),
            ));
            *s = output;
        }
        Ok(())
    })?;
    Ok(value)
}

fn alias_ranges(state: &PolicyBridgeState, chat: &str, text: &str) -> Vec<std::ops::Range<usize>> {
    static TOKEN: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        Regex::new(r"\[NC_[A-Z]+_[0-9]+\]").expect("privacy token pattern")
    });
    let Some(aliases) = state.reverse_maps.get(chat) else {
        return Vec::new();
    };
    TOKEN
        .find_iter(text)
        .filter(|m| aliases.contains_key(m.as_str()))
        .map(|m| m.range())
        .collect()
}

pub(crate) fn credential(key: &str) -> bool {
    let normalized = key
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect::<String>();
    [
        "password",
        "passwd",
        "passphrase",
        "pwd",
        "token",
        "secret",
        "apikey",
        "accesskey",
        "secretkey",
        "privatekey",
        "credential",
        "credentials",
    ]
    .iter()
    .any(|suffix| normalized.ends_with(suffix))
}

fn visit(
    value: &mut Value,
    secrets: &[String],
    secret: bool,
    depth: usize,
    count: &mut usize,
    apply: &mut impl FnMut(&mut Value, bool) -> Result<(), String>,
) -> Result<(), String> {
    *count += 1;
    if *count > 100_000 || depth > 100 {
        return Err(PRIVACY_ERROR.into());
    }
    match value {
        Value::Object(fields) => {
            for (key, item) in fields {
                let private = secret || credential(key) || (depth == 0 && secrets.contains(key));
                visit(item, secrets, private, depth + 1, count, apply)?;
            }
        }
        Value::Array(items) => {
            for item in items {
                visit(item, secrets, secret, depth + 1, count, apply)?;
            }
        }
        _ => apply(value, secret)?,
    }
    Ok(())
}

pub(super) async fn restore_display(
    privacy: &ModelPrivacy,
    chunk: &mut AiStreamChunk,
) -> Result<(), String> {
    let mut labels = Vec::<&mut String>::new();
    match chunk {
        AiStreamChunk::CodexUserInputRequired { questions, .. } => {
            for q in questions {
                labels.push(&mut q.question);
                labels.extend(q.header.as_mut());
                for option in &mut q.options {
                    labels.push(&mut option.label);
                    labels.extend(option.description.as_mut());
                }
            }
        }
        AiStreamChunk::CodebuddyElicitationRequired {
            fields, message, ..
        } => {
            labels.extend(message.as_mut());
            for field in fields {
                labels.push(&mut field.title);
                labels.extend(field.description.as_mut());
                let free_text = field.options.is_empty();
                for option in &mut field.options {
                    labels.push(&mut option.label);
                }
                if free_text {
                    if let Some(Value::String(text)) = &mut field.default_value {
                        labels.push(text);
                    }
                }
            }
        }
        _ => return Ok(()),
    }
    let restored = privacy
        .transform(PrivacyOperation::Restore, json!(labels))
        .await?;
    let items = restored
        .as_array()
        .filter(|items| items.len() == labels.len())
        .ok_or(PRIVACY_ERROR)?;
    for (label, item) in labels.into_iter().zip(items) {
        *label = item.as_str().ok_or(PRIVACY_ERROR)?.to_owned();
    }
    Ok(())
}
