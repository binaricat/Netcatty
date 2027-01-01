//! A managed agent must receive the same privacy policy as a Catty turn.
//! Prompt fragments and history share aliases. Only the display stream is
//! restored, including when an alias is split over multiple frames.
use super::*;
use crate::ai::secret_redaction::{redact_secrets_for_model, terminal_mask_ranges};
use crate::types::AiStreamChunk;
use async_channel::Sender;
use std::future::Future;

mod questions;
pub(crate) use questions::{credential, protect_answer, protect_fields};

tokio::task_local! {
    static ACTIVE: ModelPrivacy;
}

pub(crate) fn active() -> Option<ModelPrivacy> {
    ACTIVE.try_with(Clone::clone).ok()
}

pub(crate) async fn check_handoff() -> Result<(), String> {
    if let Ok(privacy) = ACTIVE.try_with(Clone::clone) {
        privacy
            .transform(PrivacyOperation::Restore, json!([]))
            .await?;
    }
    Ok(())
}

pub async fn guarded<T>(
    privacy: ModelPrivacy,
    run: impl Future<Output = Result<T, String>>,
) -> Result<T, String> {
    ACTIVE
        .scope(privacy, async move {
            check_handoff().await?;
            run.await
        })
        .await
}

pub async fn prepare(
    bridge: Arc<PolicyModelPrivacyBridge>,
    chat: &str,
    expected: bool,
    prompt: String,
    system: Option<String>,
) -> Result<(ModelPrivacy, String, Option<String>), String> {
    let (privacy, prompt, system, _) =
        prepare_with_history(bridge, chat, expected, prompt, system, None).await?;
    Ok((privacy, prompt, system))
}

pub async fn prepare_with_history(
    bridge: Arc<PolicyModelPrivacyBridge>,
    chat: &str,
    expected: bool,
    prompt: String,
    system: Option<String>,
    history: Option<String>,
) -> Result<(ModelPrivacy, String, Option<String>, Option<String>), String> {
    let mut privacy = initialize_model_privacy(bridge.clone(), chat).await?;
    privacy.answer_policy = Some(bridge.clone());
    if privacy.enabled != expected {
        return Err(PRIVACY_ERROR.into());
    }
    if !privacy.enabled {
        return Ok((privacy, prompt, system, history));
    }
    let has_system = system.is_some();
    let has_history = history.is_some();
    let mut fields = [
        prompt,
        system.unwrap_or_default(),
        history.unwrap_or_default(),
    ];
    {
        // A secret may be declared in a later system field and repeated
        // without its key in earlier text.
        let mut secrets = Vec::new();
        for field in &fields {
            let masked = redact_secrets_for_model(field, None);
            if masked == *field {
                continue;
            }
            if let Some(ranges) = terminal_mask_ranges(field, &masked) {
                for range in ranges {
                    let raw = &field[range];
                    if !raw.is_empty() {
                        secrets.push(raw.to_string());
                    }
                }
            } else {
                // A multiline key or overlapping detector match cannot be
                // safely assigned a reversible token.
                return Err(PRIVACY_ERROR.into());
            }
        }
        secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
        secrets.dedup();
        if secrets.len() > 512 {
            return Err(PRIVACY_ERROR.into());
        }
        let matcher = if secrets.is_empty() {
            None
        } else {
            let literals = secrets
                .iter()
                .map(|s| regex::escape(s))
                .collect::<Vec<_>>()
                .join("|");
            Some(Regex::new(&literals).map_err(|_| PRIVACY_ERROR.to_owned())?)
        };
        let mut state = bridge.state.lock();
        if state.invalid_policy
            || state.retired.contains(chat)
            || state.pinned_enabled.get(chat) != Some(&true)
        {
            return Err(PRIVACY_ERROR.into());
        }
        for field in &mut fields {
            *field = PolicyModelPrivacyBridge::redact_string_locked(
                &mut state,
                chat,
                field,
                matcher.as_ref(),
            );
        }
    }
    let [prompt, system, history] = fields;
    Ok((
        privacy,
        prompt,
        has_system.then_some(system),
        has_history.then_some(history),
    ))
}

pub fn display_sender(
    privacy: &ModelPrivacy,
    display: Sender<AiStreamChunk>,
) -> Sender<AiStreamChunk> {
    if !privacy.enabled {
        return display;
    }
    let (tx, rx) = async_channel::bounded(64);
    let privacy = privacy.clone();
    tokio::spawn(async move {
        let mut filter = ModelPrivacyStreamFilter::new(privacy.clone());
        let result: Result<(), String> = async {
            while let Ok(mut chunk) = rx.recv().await {
                use AiStreamChunk::*;
                match &mut chunk {
                    CodexUserInputRequired { .. } | CodebuddyElicitationRequired { .. } => {
                        questions::restore_display(&privacy, &mut chunk).await?;
                    }
                    TextDelta(text) => *text = filter.on_text_delta("text", text).await?,
                    ReasoningDelta(text) => *text = filter.on_text_delta("reason", text).await?,
                    ToolCall { arguments_json, .. }
                    | ToolApprovalRequired { arguments_json, .. } => {
                        *arguments_json = filter.restore_tool_call_input(arguments_json).await?;
                    }
                    ToolResult { output, .. } | Error(output) => {
                        *output = privacy
                            .transform(PrivacyOperation::Restore, json!(output))
                            .await?
                            .as_str()
                            .ok_or(PRIVACY_ERROR)?
                            .to_owned();
                    }
                    Done | NativeSteerAccepted { starts_reply: true, .. } => {
                        for (id, text) in filter.flush(None).await? {
                            let part = if id == "text" {
                                TextDelta(text)
                            } else {
                                ReasoningDelta(text)
                            };
                            if display.send(part).await.is_err() {
                                return Ok(());
                            }
                        }
                    }
                    _ => {}
                }
                if matches!(&chunk,TextDelta(text)|ReasoningDelta(text) if text.is_empty()) {
                    continue;
                }
                let end = matches!(&chunk, Done | Error(_));
                if display.send(chunk).await.is_err() || end {
                    break;
                }
            }
            Ok(())
        }
        .await;
        if let Err(error) = result {
            let _ = display.send(AiStreamChunk::Error(error)).await;
        }
    });
    tx
}

#[cfg(test)]
#[path = "external_tests.rs"]
mod tests;

#[cfg(all(test, unix))]
#[path = "external/question_tests.rs"]
mod question_tests;
