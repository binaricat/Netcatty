//! Diagnostics for explicit title regeneration only. The event builder never
//! receives session IDs, provider IDs, excerpts, titles, paths or error bodies.
use super::feedback::Status;
use netcatty_transport::ai::TitleFinishReason;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

#[cfg(test)]
mod tests;
mod writer;

const WEEK_MS: u64 = 604_800_000;

fn elapsed(start: Instant) -> u64 {
    start.elapsed().as_millis().min(u64::MAX as u128) as u64
}

pub(super) struct Trace {
    root: Option<PathBuf>,
    runtime: tokio::runtime::Handle,
    id: uuid::Uuid,
    start: Instant,
    total: usize,
    active: AtomicUsize,
}

impl Trace {
    pub(super) fn new(
        root: Option<PathBuf>,
        total: usize,
        runtime: tokio::runtime::Handle,
    ) -> Self {
        let trace = Self {
            root: root.filter(|_| (1..=100_000).contains(&total)),
            runtime,
            id: uuid::Uuid::new_v4(),
            start: Instant::now(),
            total,
            active: AtomicUsize::new(0),
        };
        trace.emit(json!({"event":"batch-start","total":total,"concurrency":total.min(2)}));
        trace
    }

    fn emit(&self, mut event: Value) {
        let Some(root) = self.root.as_ref() else {
            return;
        };
        event["batchId"] = self.id.to_string().into();
        event["at"] = chrono::Utc::now()
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
            .into();
        writer::enqueue(&self.runtime, root, format!("{event}\n"));
    }

    pub(super) fn item(&self, index: usize) -> Observation {
        let active = self.active.fetch_add(1, Ordering::Relaxed) + 1;
        if (1..=self.total).contains(&index) && active <= 2 {
            self.emit(json!({"event":"item-start","index":index,"active":active}));
        }
        Observation::new(index)
    }

    pub(super) fn immediate(&self, index: usize, status: Status) {
        if status == Status::Skipped("missing") {
            if let Some(event) =
                Observation::new(index).result(status, self.active.load(Ordering::Relaxed))
            {
                self.emit(event);
            }
            return;
        }
        let mut item = self.item(index);
        item.phase = match status {
            Status::Skipped("empty") => Some("no-input"),
            Status::Failed(_) => Some("provider-sync"),
            _ => None,
        };
        self.complete(item, status);
    }

    pub(super) fn complete(&self, item: Observation, status: Status) {
        let active = self
            .active
            .fetch_sub(1, Ordering::Relaxed)
            .saturating_sub(1);
        if let Some(event) = item.result(status, active) {
            self.emit(event);
        }
    }
}

impl Drop for Trace {
    fn drop(&mut self) {
        let ms = elapsed(self.start);
        if ms <= WEEK_MS {
            self.emit(json!({"event":"batch-end","total":self.total,"durationMs":ms}));
        }
    }
}

pub(super) struct Observation {
    index: usize,
    start: Instant,
    phase: Option<&'static str>,
    model: Option<Instant>,
    attempt: u8,
    finish: Option<TitleFinishReason>,
    budget: Option<u32>,
    estimate: Option<u64>,
    input: Option<u64>,
    response: Option<(u64, bool, bool)>,
    code: Option<u16>,
}

impl Observation {
    fn new(index: usize) -> Self {
        Self {
            index,
            start: Instant::now(),
            phase: None,
            model: None,
            attempt: 0,
            finish: None,
            budget: None,
            estimate: None,
            input: None,
            response: None,
            code: None,
        }
    }

    pub(super) fn preparing(&mut self) {
        self.phase = Some("prepare");
    }

    pub(super) fn model(&mut self, req: &super::AiTurnRequest, attempt: u8) -> u64 {
        use super::AiProviderKind;
        let provider = match req.provider {
            AiProviderKind::Anthropic => "anthropic",
            AiProviderKind::GoogleGemini => "google",
            AiProviderKind::OpenAi | AiProviderKind::OpenAiCompatible => "openai",
        };
        self.attempt = attempt;
        self.input = None;
        self.response = None;
        self.finish = None;
        self.budget = req.max_tokens;
        self.estimate = Some(
            req.estimated_context_input(&netcatty_transport::AiContextBudget {
                provider_id: provider.into(),
                context_window: 0,
            })
            .saturating_add(256),
        );
        self.model.get_or_insert_with(Instant::now);
        self.phase = Some("model");
        self.estimate.unwrap_or_default()
    }

    pub(super) fn usage(&mut self, input: u64) {
        self.input = Some(input);
    }

    pub(super) fn response(&mut self, visible: bool, usable: bool, reason: TitleFinishReason) {
        self.finish = Some(reason);
        self.phase = Some("response");
        self.response = self.model.map(|model| (elapsed(model), visible, usable));
    }

    pub(super) fn applying(&mut self) {
        self.phase = Some("apply");
    }

    pub(super) fn failed(&mut self, error: &str) {
        // Only parse the transport's HTTP prefix, never a code embedded in
        // arbitrary provider prose, credentials or an echoed prompt.
        let error = error.strip_prefix("channel/io error: ").unwrap_or(error);
        let Some(status) = error
            .strip_prefix("AI HTTP ")
            .or_else(|| error.strip_prefix("HTTP "))
        else {
            return;
        };
        self.code = status
            .split([' ', ':'])
            .next()
            .filter(|code| code.len() == 3 && code.bytes().all(|c| c.is_ascii_digit()))
            .and_then(|code| code.parse().ok())
            .filter(|code| (400..=599).contains(code));
    }

    fn result(&self, status: Status, active: usize) -> Option<Value> {
        let duration = elapsed(self.start);
        if !(1..=100_000).contains(&self.index) || active > 2 || duration > WEEK_MS {
            return None;
        }
        let mut event = json!({"event":"item-result","index":self.index,"active":active,
            "durationMs":duration,"state":status.key()});
        match status {
            Status::Updated | Status::Unchanged => {}
            Status::Skipped(
                reason @ ("missing" | "changed" | "cancelled" | "noModel" | "empty" | "busy"
                | "protected"),
            )
            | Status::Failed(
                reason @ ("rateLimited" | "timedOut" | "authentication" | "emptyResponse"
                | "requestFailed"),
            ) => {
                event["reason"] = reason.into();
            }
            _ => return None,
        }
        if let Some(phase) = self.phase {
            event["phase"] = phase.into();
        }
        if let Some(code) = self.code {
            event["statusCode"] = code.into();
        }
        if let Some(model) = self.model {
            event["attempt"] = self.attempt.into();
            event["prepareMs"] = (model.duration_since(self.start).as_millis() as u64).into();
        }
        if let Some(n) = self.budget.filter(|n| (1..=100_000).contains(n)) {
            event["maxOutputTokens"] = n.into();
        }
        if let Some(n) = self.estimate.filter(|n| (1..=100_000).contains(n)) {
            event["estimatedInputTokens"] = n.into();
        }
        if let Some(n) = self.input.filter(|n| *n <= 1_000_000) {
            event["inputTokens"] = n.into();
        }
        if let Some(reason) = self.finish {
            event["finishReason"] = reason.as_str().into();
        }
        if let Some((ms, visible, usable)) = self.response {
            event["modelMs"] = ms.into();
            event["hasVisibleText"] = visible.into();
            event["usableTitle"] = usable.into();
        }
        Some(event)
    }
}
