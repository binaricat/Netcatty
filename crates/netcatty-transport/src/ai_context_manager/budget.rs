use crate::ai::secret_redaction::redact_secrets_for_model;
use crate::ai::tool_integrity::{repair_tool_message_integrity, ModelMessage, ModelMessageContent};
use crate::ai::ToolOutputTurn;
use crate::AiContextBudget;
use serde_json::{json, Value};
use text::{estimate_text, Counts};

const SUMMARY_ACK: &str =
    "I understand the previous conversation summary and will continue from the recent messages.";

mod parts;
#[cfg(test)]
mod tests;
pub(crate) mod text;

pub struct Budget<'a> {
    pub context: &'a AiContextBudget,
    pub max_output: u64,
    pub reserved: u64,
    pub protect_recent: usize,
    pub tool_output_chars: usize,
}

pub struct Prepared {
    pub messages: Vec<ModelMessage>,
    pub input_tokens: u64,
    pub threshold: u64,
    summary_count: usize,
    pub(crate) notice: Option<String>,
}

impl Prepared {
    pub fn summary_input(&self) -> &[ModelMessage] {
        &self.messages[..self.summary_count.min(self.messages.len())]
    }
}

fn message(role: &str, text: String) -> ModelMessage {
    ModelMessage {
        role: role.into(),
        content: ModelMessageContent::Text(text),
    }
}

fn safe_boundaries(messages: &[ModelMessage]) -> Vec<bool> {
    let mut pending = 0usize;
    let mut safe = vec![true];
    for m in messages {
        if let ModelMessageContent::Parts(parts) = &m.content {
            for part in parts {
                if !part["toolCallId"].is_string() {
                    continue;
                }
                match (m.role.as_str(), part["type"].as_str()) {
                    ("assistant", Some("tool-call")) => pending += 1,
                    ("tool", Some("tool-result")) => pending = pending.saturating_sub(1),
                    _ => {}
                }
            }
        }
        safe.push(pending == 0);
    }
    safe
}

fn safe_split(messages: &[ModelMessage], protect_recent: usize) -> usize {
    let safe = safe_boundaries(messages);
    let mut split = messages.len().saturating_sub(protect_recent);
    while split > 0 && !safe[split] {
        split -= 1;
    }
    split
}

impl<'a> Budget<'a> {
    pub fn threshold(&self) -> u64 {
        let window = self.context.context_window;
        let output = self.max_output.min(256.max(window / 4));
        let buffer = output
            .max(window.saturating_sub(output).div_ceil(5))
            .min(15_000);
        window
            .saturating_sub(output)
            .saturating_sub(buffer)
            .saturating_sub(150)
            .max(1)
    }

    pub fn request(
        context: &'a AiContextBudget,
        max_tokens: Option<u32>,
        reasoning: u64,
        system_prompt: &str,
        tool_names: &[&str],
        assistant_fields: &[Value],
        tool_output_chars: usize,
    ) -> Self {
        let max = u64::from(max_tokens.unwrap_or(4096));
        let metadata = json!({"systemPrompt":system_prompt,"toolNames":tool_names,
            "openAIChatAssistantFields":assistant_fields});
        Budget {
            context,
            max_output: max.saturating_add(reasoning),
            reserved: max.min(context.context_window.div_ceil(20))
                + estimate_text(&metadata.to_string(), &context.provider_id),
            protect_recent: 10,
            tool_output_chars,
        }
    }

    fn estimate(&self, messages: &[ModelMessage]) -> u64 {
        Self::message_tokens(self.context, messages)
    }

    pub(crate) fn message_tokens(context: &AiContextBudget, messages: &[ModelMessage]) -> u64 {
        let mut counts = Counts::default();
        for m in messages {
            Self::add_row(&mut counts, m);
        }
        counts.estimate(&context.provider_id)
    }

    fn add_row(counts: &mut Counts, m: &ModelMessage) {
        counts.add(&m.role);
        match &m.content {
            ModelMessageContent::Text(text) => counts.add(text),
            ModelMessageContent::Parts(parts) => parts::count(parts, counts),
        }
    }

    // Even a short history can exceed a small context. Leave room for the
    // summary, never splitting a tool exchange or re-summarizing only an ack.
    fn summary_split(&self, rows: &[ModelMessage]) -> usize {
        let default = safe_split(rows, self.protect_recent);
        if self.protect_recent == 0 {
            return default;
        }
        let prior = if matches!(rows,
            [first, second, ..] if first.role == "user" && second.role == "assistant"
                && matches!(&first.content, ModelMessageContent::Text(t) if t.starts_with("[Previous conversation summary]"))
                && matches!(&second.content, ModelMessageContent::Text(t) if t == SUMMARY_ACK)
        ) {
            2
        } else {
            0
        };
        let latest = rows
            .iter()
            .rposition(|m| m.role == "user")
            .unwrap_or_default();
        let protect = if latest > 0 { rows.len() - latest } else { 1 };
        let max_split = safe_split(rows, protect);
        if max_split <= prior {
            return 0;
        }
        let headroom = (self.threshold() / 4).clamp(256, 1600);
        let earliest = (prior + 1).max(default.min(max_split));
        let mut start = rows.len();
        let mut counts = Counts::default();
        for i in (earliest..rows.len()).rev() {
            Self::add_row(&mut counts, &rows[i]);
            if counts.estimate(&self.context.provider_id)
                >= self.threshold().saturating_sub(self.reserved + headroom)
            {
                break;
            }
            start = i;
        }
        if start >= max_split || start == default {
            return start.min(max_split);
        }
        let safe = safe_boundaries(rows);
        (start..max_split)
            .find(|&i| rows[i].role == "user" && safe[i])
            .unwrap_or(max_split)
    }

    pub fn total(&self, messages: &[ModelMessage]) -> u64 {
        self.estimate(messages).saturating_add(self.reserved)
    }

    fn prepare(&self, source: &[ModelMessage]) -> Vec<ModelMessage> {
        let mut messages = repair_tool_message_integrity(source).messages;
        let pressure = self.total(&messages) >= self.threshold();
        parts::prune(&mut messages, pressure);
        parts::compress(&mut messages, true, self.tool_output_chars);
        messages
    }

    fn finish(&self, messages: Vec<ModelMessage>, summary_count: usize) -> Prepared {
        Prepared {
            input_tokens: self.total(&messages),
            messages,
            threshold: self.threshold(),
            summary_count,
            notice: None,
        }
    }

    pub fn prepare_turn(&self, source: &[ModelMessage]) -> Prepared {
        let messages = self.prepare(source);
        let count = if self.total(&messages) >= self.threshold() {
            self.summary_split(&messages)
        } else {
            0
        };
        self.finish(messages, count)
    }

    fn summary_replacement(summary: &str) -> [ModelMessage; 2] {
        let summary = redact_secrets_for_model(summary.trim(), None);
        let prompt = format!("[Previous conversation summary]\n\n{summary}\n\n[Continue with the recent messages below.]");
        [message("user", prompt), message("assistant", SUMMARY_ACK.into())]
    }

    pub(crate) fn summary_tokens(context: &AiContextBudget, summary: &str) -> u64 {
        Self::message_tokens(context, &Self::summary_replacement(summary))
    }

    pub fn apply_summary(&self, mut prepared: Prepared, summary: &str) -> Prepared {
        if prepared.summary_count == 0
            || summary.trim().is_empty()
            || self.summary_split(&prepared.messages) != prepared.summary_count
        {
            return prepared;
        }
        let replacement = Self::summary_replacement(summary);
        if self.estimate(&replacement) >= self.estimate(prepared.summary_input()) {
            return prepared;
        }
        prepared.messages.splice(..prepared.summary_count, replacement);
        self.finish(prepared.messages, 0)
    }

    fn guard(&self, messages: &mut Vec<ModelMessage>, extra: u64) {
        let over = |m: &[ModelMessage]| self.total(m).saturating_add(extra) >= self.threshold();
        if !over(messages) {
            return;
        }
        let split = safe_split(messages, self.protect_recent);
        let compress_to = if split > 0 {
            split
        } else {
            safe_split(messages, 1)
        };
        parts::compress(&mut messages[..compress_to], split == 0, 0);
        if !over(messages) {
            return;
        }
        let safe = safe_boundaries(messages);
        let mut start = split;
        while messages.len() - start > 2 && over(&messages[start..]) {
            let pair = messages[start].role == "user" && messages[start + 1].role == "assistant";
            let mut next = start + if pair { 2 } else { 1 };
            while next < messages.len() && !safe[next] {
                next += 1;
            }
            if next == messages.len() {
                break;
            }
            start = next;
        }
        if start < messages.len() {
            messages.drain(..start);
        }
    }

    pub fn prepare_step(
        &self,
        source: &[ModelMessage],
        step: usize,
        chat: &str,
        outputs: Option<&ToolOutputTurn>,
    ) -> Prepared {
        let mut messages = self.prepare(source);
        self.guard(&mut messages, 0);
        let mut appended = None;
        if let Some(outputs) = outputs.filter(|_| step > 0) {
            let pending = outputs.pending_ids(chat);
            let notice = |ids: &[String]| {
                message(
                    "user",
                    format!("[Tool output handles available: {}]", ids.join(", ")),
                )
            };
            let missing = |messages: &[ModelMessage]| {
                let visible: Vec<_> = messages
                    .iter()
                    .map(|m| match &m.content {
                        ModelMessageContent::Text(t) => t.clone(),
                        ModelMessageContent::Parts(p) => {
                            serde_json::to_string(p).unwrap_or_default()
                        }
                    })
                    .collect();
                pending
                    .iter()
                    .filter(|id| !visible.iter().any(|s| s.contains(id.as_str())))
                    .cloned()
                    .collect::<Vec<_>>()
            };
            if !pending.is_empty() && !missing(&messages).is_empty() {
                self.guard(&mut messages, self.estimate(&[notice(&pending)]));
                let mut ids = missing(&messages);
                let live = outputs.pending_ids(chat);
                ids.retain(|id| live.contains(id));
                if !ids.is_empty() {
                    let row = notice(&ids);
                    if let ModelMessageContent::Text(t) = &row.content {
                        appended = Some(t.clone());
                    }
                    messages.push(row);
                }
            }
        }
        let mut prepared = self.finish(messages, 0);
        prepared.notice = appended;
        prepared
    }
}
