//! Catty context ring. Billing accumulates across steps, while this reading
//! describes the most recently completed model step of the current selection.
use super::*;

const MAX_SAFE: u64 = (1 << 53) - 1;

#[derive(Default)]
struct Step {
    raw: u64,
    measured: Option<u64>,
    visible_output: Option<u64>,
    reasoning: bool,
}

#[derive(Default)]
pub(super) struct Reading {
    provider_config: String,
    provider: String,
    model: String,
    correction: i64,
    used: Option<u64>,
    pending: Option<Step>,
}

impl Reading {
    fn matches(&self, provider: &ConfiguredProvider, model: &str) -> bool {
        self.provider_config == provider.id
            && self.provider == provider.config.provider_id.as_str()
            && self.model == model.trim()
    }

    pub(super) fn observe(&mut self, chunk: &AiStreamChunk, previous: Option<AiTokenUsage>) {
        match chunk {
            AiStreamChunk::ContextSnapshot { input, .. } => {
                self.pending = (*input <= MAX_SAFE).then_some(Step {
                    raw: *input,
                    ..Step::default()
                });
            }
            AiStreamChunk::ReasoningDelta(s) if !s.is_empty() => {
                if let Some(step) = &mut self.pending {
                    step.reasoning = true;
                }
            }
            AiStreamChunk::Usage {
                turn,
                step_input_tokens,
            } => {
                let Some(step) = &mut self.pending else {
                    return;
                };
                if (1..=MAX_SAFE).contains(step_input_tokens) && turn.estimated != Some(true) {
                    step.measured = Some(*step_input_tokens);
                }
                let prior = previous.unwrap_or_default();
                let output = turn.output_tokens.saturating_sub(prior.output_tokens);
                let reasoning = turn
                    .reasoning_tokens
                    .map(|n| n.saturating_sub(prior.reasoning_tokens.unwrap_or(0)));
                if !step.reasoning || reasoning.is_some() {
                    let visible = output.saturating_sub(reasoning.unwrap_or(0));
                    step.visible_output = (1..=MAX_SAFE).contains(&visible).then_some(visible);
                }
            }
            AiStreamChunk::ContextDelta {
                estimated,
                tool_step,
            } => {
                let Some(step) = self.pending.take() else {
                    return;
                };
                if let Some(measured) = step.measured {
                    self.correction = measured as i64 - step.raw as i64;
                }
                let input = step.raw.saturating_add_signed(self.correction);
                let delta = if *tool_step {
                    *estimated
                } else {
                    step.visible_output.unwrap_or(*estimated)
                };
                let used = input.saturating_add(delta);
                if used <= MAX_SAFE {
                    self.used = Some(used);
                }
            }
            AiStreamChunk::Done | AiStreamChunk::Error(_) | AiStreamChunk::MessageError(_) => {
                self.pending = None;
            }
            _ => {}
        }
    }
}

impl LiveAiPanelRuntime {
    pub(super) fn begin_context_reading(&mut self, provider: &ConfiguredProvider, model: &str) {
        let slot = &mut self.reply.context_usage;
        if slot.as_ref().is_some_and(|r| r.matches(provider, model)) {
            slot.as_mut().unwrap().pending = None;
        } else {
            *slot = Some(Reading {
                provider_config: provider.id.clone(),
                provider: provider.config.provider_id.as_str().to_owned(),
                model: model.trim().to_owned(),
                ..Default::default()
            });
        }
    }

    pub(super) fn replace_compacted_reading(&mut self, meter: &AiTurnRequest) {
        let Some(provider) = self.active_provider() else {
            return;
        };
        let provider_id = provider.config.provider_id.as_str().to_owned();
        let budget = netcatty_transport::AiContextBudget {
            provider_id: provider_id.clone(),
            context_window: netcatty_domain::ai_context_window::resolve(
                &meter.model,
                provider.config.context_window,
                provider
                    .config
                    .model_context_windows
                    .get(&meter.model)
                    .copied(),
            ),
        };
        self.reply.context_usage = Some(Reading {
            provider_config: provider.id.clone(),
            provider: provider_id,
            model: meter.model.clone(),
            used: Some(meter.estimated_context_input(&budget)),
            ..Default::default()
        });
    }

    pub(super) fn invalidate_changed_reading(&mut self) {
        if self.reply.context_usage.as_ref().is_some_and(|reading| {
            !self
                .active_provider()
                .is_some_and(|p| reading.matches(p, &self.selected_model_id))
        }) {
            self.reply.context_usage = None;
        }
    }

    pub(super) fn visible_usage(&self) -> Option<(u64, u64)> {
        let reading = self.reply.context_usage.as_ref()?;
        let provider = self.active_provider()?;
        if !reading.matches(provider, &self.selected_model_id) {
            return None;
        }
        let window = netcatty_domain::ai_context_window::resolve(
            &reading.model,
            provider.config.context_window,
            provider
                .config
                .model_context_windows
                .get(&reading.model)
                .copied(),
        );
        Some((reading.used?, window))
    }
}

#[cfg(test)]
#[path = "context_usage_tests.rs"]
mod tests;
