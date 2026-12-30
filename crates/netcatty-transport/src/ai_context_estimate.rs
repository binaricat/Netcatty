//! The Catty input estimate uses UTF-16 units as Electron does. Usage billed by
//! the provider remains a separate message statistic.
use super::*;
use crate::AiContextBudget;

use crate::ai_context_budget::text::estimate_text;

impl AiTurnRequest {
    /// Estimate the retained conversation without contacting the provider.
    pub fn estimated_context_input(&self, budget: &AiContextBudget) -> u64 {
        snapshot(self, budget, &[], false, None)
    }
}

#[cfg(test)]
fn input_tokens(
    req: &AiTurnRequest,
    budget: &AiContextBudget,
    rounds: &[ToolRound],
    omit_images: bool,
) -> u64 {
    snapshot(req, budget, rounds, omit_images, None)
}

pub(super) fn snapshot(
    req: &AiTurnRequest,
    budget: &AiContextBudget,
    rounds: &[ToolRound],
    omit_images: bool,
    notice: Option<&str>,
) -> u64 {
    estimate(req, budget, rounds, omit_images, notice, false)
}

pub(super) fn unsigned_snapshot(
    req: &AiTurnRequest,
    budget: &AiContextBudget,
    rounds: &[ToolRound],
    omit_images: bool,
    notice: Option<&str>,
) -> u64 {
    estimate(req, budget, rounds, omit_images, notice, true)
}

fn estimate(
    req: &AiTurnRequest,
    budget: &AiContextBudget,
    rounds: &[ToolRound],
    omit_images: bool,
    notice: Option<&str>,
    unsigned: bool,
) -> u64 {
    let mut messages = context_live::project(req, rounds, omit_images, unsigned);
    if let Some(text) = notice {
        messages.push(tool_integrity::ModelMessage {
            role: "user".into(),
            content: tool_integrity::ModelMessageContent::Text(text.into()),
        });
    }
    let schema = if req.tools.is_empty() {
        0
    } else {
        estimate_text(&json!({"tools":req.tools.iter().map(|t|&t.name).collect::<Vec<_>>()} ).to_string(), &budget.provider_id)
    };
    crate::ai_context_budget::Budget::message_tokens(budget, &messages)
        + estimate_text(
            req.system_prompt.as_deref().unwrap_or_default(),
            &budget.provider_id,
        )
        + schema
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sixteen_multilingual_file_and_image_estimates_match_electron() {
        let mut request: AiTurnRequest = serde_json::from_value(json!({
            "provider":"open-ai-compatible","baseUrl":"http://test.invalid","apiKey":"","model":"m",
            "systemPrompt":"test system","messages":[{"role":"user","content":"Hello 🐈"}],
            "tools":[{"name":"list_attachments","description":"","parametersSchema":{}}],"permissionMode":"observer"
        })).unwrap();
        // Electron's computeTotalInputTokens after routine attachment processing.
        for (provider, expected) in [
            ("openai", [17, 1224, 625, 62]),
            ("anthropic", [18, 1226, 627, 68]),
            ("google", [15, 1221, 622, 56]),
            ("custom", [14, 1221, 622, 54]),
        ] {
            let budget = AiContextBudget {
                provider_id: provider.into(),
                context_window: 10_000,
            };
            for (index, mode) in ["text", "image", "crop", "pdf"].iter().enumerate() {
                let message = &mut request.messages[0];
                message.content = if *mode == "crop" {
                    "猫 crop=3,1"
                } else {
                    "Hello 🐈"
                }
                .into();
                message.files.clear();
                if *mode != "text" {
                    let (name, media, data) = if *mode == "pdf" {
                        ("猫.pdf", "application/pdf", "JVBERg==")
                    } else {
                        ("image", "image/png", "AAAA")
                    };
                    message.files.push(crate::AiMessageFile {
                        filename: name.into(),
                        media_type: media.into(),
                        base64_data: data.into(),
                    });
                }
                assert_eq!(
                    input_tokens(&request, &budget, &[], false),
                    expected[index],
                    "{provider}/{mode}"
                );
            }
        }
    }
}
