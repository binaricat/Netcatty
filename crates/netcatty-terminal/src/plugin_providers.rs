//! Pure-terminal plugin provider consumer hooks (zero dependency on `plugin_host` / `netcatty-transport`).
//!
//! Provides a DDD-clean trait & registry covering all 9 browser-allowed terminal provider kinds:
//! - `Completion`, `Decoration`, `Link`, `Hover`, `Matcher`, `Semantic`, `Prompt`, `Background`, `Theme`
//!
//! Features:
//! - Priority ordering (`preferred_provider_ids`, then `(plugin_id, provider_id)`, max 32/request)
//! - Deterministic conflict resolution (higher-priority provider wins)
//! - Deadline & cooperative cancellation (`CancelFlag`), rejecting slow or stale responses
//! - Immediate cleanup & in-flight cancellation on plugin disable/unload

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::RwLock;

use crate::autocomplete::{merge_plugin_completions, Suggestion};

pub const DEFAULT_PROVIDER_DEADLINE: Duration = Duration::from_millis(1_500);
pub const MAX_PROVIDERS_PER_REQUEST: usize = 32;
pub const MAX_COMPLETIONS: usize = 100;
pub const MAX_DECORATION_RULES: usize = 64;
pub const MAX_LINKS: usize = 64;
pub const MAX_HOVERS: usize = 64;
pub const MAX_MATCHES: usize = 64;
pub const MAX_ANNOTATIONS: usize = 8;
pub const MAX_BACKGROUND_LAYERS: usize = 4;
pub const MAX_BACKGROUND_OPACITY: f64 = 0.35;
pub const MIN_BACKGROUND_REFRESH_MS: u64 = 250;
pub const MAX_BACKGROUND_REFRESH_MS: u64 = 60_000;

/// Cooperative cancellation flag usable without Tokio inside `netcatty-terminal`.
#[derive(Clone, Default, Debug)]
pub struct CancelFlag(Arc<AtomicBool>);

impl CancelFlag {
    pub fn new() -> Self {
        Self(Arc::new(AtomicBool::new(false)))
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// Which of the 9 browser-allowed terminal provider capabilities a registration serves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TerminalProviderSurface {
    Completion,
    Decoration,
    Link,
    Hover,
    Matcher,
    Semantic,
    Prompt,
    Background,
    Theme,
}

/// Bounded session metadata passed to terminal providers (never raw output or command text).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TerminalSessionMeta {
    pub session_id: String,
    pub host_id: Option<String>,
    pub workspace_id: Option<String>,
    pub protocol: String,
    pub status: String,
    pub cwd: Option<String>,
    pub title: Option<String>,
    pub shell_type: Option<String>,
    pub cols: Option<u16>,
    pub rows: Option<u16>,
    pub alternate_screen: Option<bool>,
}

/// Per-request cancellation and deadline context supplied to a provider implementation.
#[derive(Clone, Debug)]
pub struct ProviderCallContext {
    pub session: TerminalSessionMeta,
    pub cancel: CancelFlag,
    pub deadline: Instant,
}

impl ProviderCallContext {
    pub fn remaining(&self) -> Duration {
        self.deadline.saturating_duration_since(Instant::now())
    }

    pub fn is_expired_or_cancelled(&self) -> bool {
        self.cancel.is_cancelled() || Instant::now() >= self.deadline
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CompletionItem {
    pub text: String,
    pub description: Option<String>,
    pub score: f64,
}

impl CompletionItem {
    pub fn into_suggestion(self) -> Suggestion {
        Suggestion {
            label: self.text.clone(),
            text: self.text,
            detail: self.description.unwrap_or_default(),
            kind: "plugin",
            score: if self.score.is_finite() {
                self.score
            } else {
                0.0
            },
            snippet: None,
            frequency: 0,
            history_match: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecorationRule {
    pub id: String,
    pub label: String,
    pub patterns: Vec<String>,
    pub color: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkMatch {
    pub start: usize,
    pub length: usize,
    pub uri: String,
    pub label: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HoverMatch {
    pub start: usize,
    pub length: usize,
    pub contents: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatcherLine {
    pub line_id: String,
    pub line: String,
    pub buffer_line_number: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchSeverity {
    Info,
    Warning,
    Error,
    Success,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputMatch {
    pub line_id: String,
    pub start: usize,
    pub length: usize,
    pub label: String,
    pub severity: Option<MatchSeverity>,
    pub color: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptAnnotation {
    pub text: String,
    pub color: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SemanticInfo {
    pub classification: Option<String>,
    pub description: Option<String>,
    pub destructive: Option<bool>,
    pub idempotent: Option<bool>,
    pub annotations: Vec<PromptAnnotation>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BackgroundLayer {
    pub id: String,
    pub color: String,
    pub opacity: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BackgroundOverlay {
    pub refresh_after_ms: Option<u64>,
    pub layers: Vec<BackgroundLayer>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TerminalThemeOverride {
    pub colors: BTreeMap<String, String>,
}

/// Request union for dispatching to registered terminal plugin providers.
#[derive(Clone, Debug)]
pub enum TerminalProviderRequest<'a> {
    Completion {
        input: &'a str,
        cursor: usize,
        maximum: usize,
    },
    Decoration {
        reason: &'a str,
    },
    Link {
        line: &'a str,
        buffer_line_number: usize,
    },
    Hover {
        line: &'a str,
        buffer_line_number: usize,
    },
    Matcher {
        lines: &'a [MatcherLine],
    },
    Semantic {
        command: &'a str,
    },
    Prompt {
        prompt_line: Option<&'a str>,
        buffer_line_number: Option<usize>,
    },
    Background {
        reason: &'a str,
        terminal_background: Option<&'a str>,
    },
    Theme {
        reason: &'a str,
        dark: bool,
    },
}

/// Typed response returned by one terminal plugin provider invocation.
#[derive(Clone, Debug, PartialEq)]
pub enum TerminalProviderResponse {
    Completions(Vec<CompletionItem>),
    Decorations(Vec<DecorationRule>),
    Links(Vec<LinkMatch>),
    Hovers(Vec<HoverMatch>),
    Matches(Vec<OutputMatch>),
    Semantic(SemanticInfo),
    PromptAnnotations(Vec<PromptAnnotation>),
    Background(BackgroundOverlay),
    Theme(TerminalThemeOverride),
}

/// Host adapter trait implemented by `app/src/shell/` to bridge `netcatty-transport`'s
/// `TerminalProviderDispatcher` into `netcatty-terminal` without violating crate boundaries.
pub trait TerminalPluginProvider: Send + Sync {
    fn plugin_id(&self) -> &str;
    fn provider_id(&self) -> &str;
    fn surface(&self) -> TerminalProviderSurface;
    fn provide(
        &self,
        request: &TerminalProviderRequest<'_>,
        ctx: &ProviderCallContext,
    ) -> Option<TerminalProviderResponse>;
}

struct RegisteredProvider {
    generation: u64,
    provider: Arc<dyn TerminalPluginProvider>,
    active_calls: RwLock<Vec<CancelFlag>>,
}

impl RegisteredProvider {
    fn cancel_all(&self) {
        let flags = std::mem::take(&mut *self.active_calls.write());
        for flag in flags {
            flag.cancel();
        }
    }
}

/// Thread-safe registry managing all 9 terminal plugin provider surfaces, priority ordering,
/// conflict resolution, deadline enforcement, and cleanup on plugin disable/unload.
#[derive(Default)]
pub struct TerminalPluginProviderRegistry {
    providers: RwLock<Vec<Arc<RegisteredProvider>>>,
    preferred_ids: RwLock<Vec<String>>,
    generation: AtomicU64,
}

impl TerminalPluginProviderRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_preferred_provider_ids(&self, ids: Vec<String>) {
        *self.preferred_ids.write() = ids;
    }

    pub fn register(&self, provider: Arc<dyn TerminalPluginProvider>) {
        let gen = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let mut guard = self.providers.write();
        // Replace any existing registration with the same (plugin_id, provider_id, surface).
        guard.retain(|existing| {
            let same = existing.provider.plugin_id() == provider.plugin_id()
                && existing.provider.provider_id() == provider.provider_id()
                && existing.provider.surface() == provider.surface();
            if same {
                existing.cancel_all();
            }
            !same
        });
        guard.push(Arc::new(RegisteredProvider {
            generation: gen,
            provider,
            active_calls: RwLock::new(Vec::new()),
        }));
    }

    /// Remove all providers belonging to `plugin_id` and immediately cancel their in-flight calls.
    pub fn unregister_plugin(&self, plugin_id: &str) -> usize {
        self.generation.fetch_add(1, Ordering::AcqRel);
        let mut guard = self.providers.write();
        let before = guard.len();
        guard.retain(|entry| {
            if entry.provider.plugin_id() == plugin_id {
                entry.cancel_all();
                false
            } else {
                true
            }
        });
        before - guard.len()
    }

    pub fn clear(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        let entries = std::mem::take(&mut *self.providers.write());
        for entry in entries {
            entry.cancel_all();
        }
    }

    pub fn provider_count(&self, surface: TerminalProviderSurface) -> usize {
        self.providers
            .read()
            .iter()
            .filter(|e| e.provider.surface() == surface)
            .count()
    }

    fn ordered_providers(&self, surface: TerminalProviderSurface) -> Vec<Arc<RegisteredProvider>> {
        let preferred = self.preferred_ids.read();
        let rank: HashMap<&str, usize> = preferred
            .iter()
            .enumerate()
            .map(|(i, id)| (id.as_str(), i))
            .collect();
        let mut items: Vec<Arc<RegisteredProvider>> = self
            .providers
            .read()
            .iter()
            .filter(|entry| entry.provider.surface() == surface)
            .cloned()
            .collect();
        items.sort_by(|left, right| {
            let lr = rank
                .get(left.provider.provider_id())
                .copied()
                .unwrap_or(usize::MAX);
            let rr = rank
                .get(right.provider.provider_id())
                .copied()
                .unwrap_or(usize::MAX);
            lr.cmp(&rr)
                .then_with(|| left.provider.plugin_id().cmp(right.provider.plugin_id()))
                .then_with(|| left.provider.provider_id().cmp(right.provider.provider_id()))
        });
        items.truncate(MAX_PROVIDERS_PER_REQUEST);
        items
    }

    fn is_entry_still_registered(&self, target: &Arc<RegisteredProvider>) -> bool {
        self.providers.read().iter().any(|e| {
            e.generation == target.generation
                && e.provider.plugin_id() == target.provider.plugin_id()
                && e.provider.provider_id() == target.provider.provider_id()
        })
    }

    fn collect_responses(
        &self,
        surface: TerminalProviderSurface,
        request: &TerminalProviderRequest<'_>,
        session: &TerminalSessionMeta,
        deadline: Duration,
        cancel: &CancelFlag,
    ) -> Vec<TerminalProviderResponse> {
        let providers = self.ordered_providers(surface);
        let mut out = Vec::new();
        for entry in providers {
            if cancel.is_cancelled() {
                break;
            }
            let call_cancel = CancelFlag::new();
            let call_deadline = Instant::now() + deadline;
            entry.active_calls.write().push(call_cancel.clone());
            let ctx = ProviderCallContext {
                session: session.clone(),
                cancel: call_cancel.clone(),
                deadline: call_deadline,
            };
            let reply = entry.provider.provide(request, &ctx);
            entry
                .active_calls
                .write()
                .retain(|flag| !Arc::ptr_eq(&flag.0, &call_cancel.0));

            // Discard slow responses exceeding the deadline, cancelled calls, or providers
            // disabled/unloaded while the call was in flight.
            if Instant::now() > call_deadline {
                call_cancel.cancel();
                continue;
            }
            if cancel.is_cancelled()
                || call_cancel.is_cancelled()
                || !self.is_entry_still_registered(&entry)
            {
                continue;
            }
            if let Some(response) = reply {
                out.push(response);
            }
        }
        out
    }

    pub fn provide_completions(
        &self,
        session: &TerminalSessionMeta,
        input: &str,
        cursor: usize,
        maximum: usize,
        deadline: Duration,
        cancel: &CancelFlag,
    ) -> Vec<CompletionItem> {
        let cap = maximum.clamp(1, MAX_COMPLETIONS);
        let req = TerminalProviderRequest::Completion {
            input,
            cursor,
            maximum: cap,
        };
        let mut seen = HashSet::new();
        let mut merged = Vec::new();
        for resp in self.collect_responses(
            TerminalProviderSurface::Completion,
            &req,
            session,
            deadline,
            cancel,
        ) {
            if let TerminalProviderResponse::Completions(items) = resp {
                for item in items {
                    if !item.text.is_empty() && seen.insert(item.text.clone()) {
                        merged.push(item);
                        if merged.len() >= cap {
                            return merged;
                        }
                    }
                }
            }
        }
        merged
    }

    /// Convenience helper combining plugin completions with built-in autocomplete suggestions
    /// while preserving built-in precedence on colliding `text`.
    pub fn merge_completions_into(
        &self,
        built_in: &mut Vec<Suggestion>,
        session: &TerminalSessionMeta,
        input: &str,
        cursor: usize,
        limit: usize,
        deadline: Duration,
        cancel: &CancelFlag,
    ) {
        let plugin_items: Vec<Suggestion> = self
            .provide_completions(session, input, cursor, limit, deadline, cancel)
            .into_iter()
            .map(CompletionItem::into_suggestion)
            .collect();
        merge_plugin_completions(built_in, plugin_items, limit);
    }

    pub fn provide_decorations(
        &self,
        session: &TerminalSessionMeta,
        reason: &str,
        deadline: Duration,
        cancel: &CancelFlag,
    ) -> Vec<DecorationRule> {
        let req = TerminalProviderRequest::Decoration { reason };
        let mut seen_ids = HashSet::new();
        let mut merged = Vec::new();
        for resp in self.collect_responses(
            TerminalProviderSurface::Decoration,
            &req,
            session,
            deadline,
            cancel,
        ) {
            if let TerminalProviderResponse::Decorations(rules) = resp {
                for rule in rules {
                    if !rule.id.is_empty()
                        && !rule.patterns.is_empty()
                        && seen_ids.insert(rule.id.clone())
                    {
                        merged.push(rule);
                        if merged.len() >= MAX_DECORATION_RULES {
                            return merged;
                        }
                    }
                }
            }
        }
        merged
    }

    pub fn provide_links(
        &self,
        session: &TerminalSessionMeta,
        line: &str,
        buffer_line_number: usize,
        deadline: Duration,
        cancel: &CancelFlag,
    ) -> Vec<LinkMatch> {
        let req = TerminalProviderRequest::Link {
            line,
            buffer_line_number,
        };
        let mut merged: Vec<LinkMatch> = Vec::new();
        for resp in self.collect_responses(
            TerminalProviderSurface::Link,
            &req,
            session,
            deadline,
            cancel,
        ) {
            if let TerminalProviderResponse::Links(links) = resp {
                for link in links {
                    if link.length == 0
                        || merged.iter().any(|existing| {
                            ranges_overlap(existing.start, existing.length, link.start, link.length)
                        })
                    {
                        continue;
                    }
                    merged.push(link);
                    if merged.len() >= MAX_LINKS {
                        return merged;
                    }
                }
            }
        }
        merged
    }

    pub fn provide_hovers(
        &self,
        session: &TerminalSessionMeta,
        line: &str,
        buffer_line_number: usize,
        deadline: Duration,
        cancel: &CancelFlag,
    ) -> Vec<HoverMatch> {
        let req = TerminalProviderRequest::Hover {
            line,
            buffer_line_number,
        };
        let mut merged: Vec<HoverMatch> = Vec::new();
        for resp in self.collect_responses(
            TerminalProviderSurface::Hover,
            &req,
            session,
            deadline,
            cancel,
        ) {
            if let TerminalProviderResponse::Hovers(hovers) = resp {
                for hover in hovers {
                    if hover.length == 0
                        || merged.iter().any(|existing| {
                            ranges_overlap(
                                existing.start,
                                existing.length,
                                hover.start,
                                hover.length,
                            )
                        })
                    {
                        continue;
                    }
                    merged.push(hover);
                    if merged.len() >= MAX_HOVERS {
                        return merged;
                    }
                }
            }
        }
        merged
    }

    pub fn provide_matches(
        &self,
        session: &TerminalSessionMeta,
        lines: &[MatcherLine],
        deadline: Duration,
        cancel: &CancelFlag,
    ) -> Vec<OutputMatch> {
        let req = TerminalProviderRequest::Matcher { lines };
        let mut merged: Vec<OutputMatch> = Vec::new();
        for resp in self.collect_responses(
            TerminalProviderSurface::Matcher,
            &req,
            session,
            deadline,
            cancel,
        ) {
            if let TerminalProviderResponse::Matches(matches) = resp {
                for m in matches {
                    if m.length == 0
                        || merged.iter().any(|existing| {
                            existing.line_id == m.line_id
                                && ranges_overlap(existing.start, existing.length, m.start, m.length)
                        })
                    {
                        continue;
                    }
                    merged.push(m);
                    if merged.len() >= MAX_MATCHES {
                        return merged;
                    }
                }
            }
        }
        merged
    }

    pub fn provide_semantics(
        &self,
        session: &TerminalSessionMeta,
        command: &str,
        deadline: Duration,
        cancel: &CancelFlag,
    ) -> Option<SemanticInfo> {
        let req = TerminalProviderRequest::Semantic { command };
        let mut combined: Option<SemanticInfo> = None;
        for resp in self.collect_responses(
            TerminalProviderSurface::Semantic,
            &req,
            session,
            deadline,
            cancel,
        ) {
            if let TerminalProviderResponse::Semantic(info) = resp {
                let target = combined.get_or_insert_with(SemanticInfo::default);
                if target.classification.is_none() {
                    target.classification = info.classification;
                }
                if target.description.is_none() {
                    target.description = info.description;
                }
                if target.destructive.is_none() {
                    target.destructive = info.destructive;
                }
                if target.idempotent.is_none() {
                    target.idempotent = info.idempotent;
                }
                for ann in info.annotations {
                    if target.annotations.len() >= MAX_ANNOTATIONS {
                        break;
                    }
                    target.annotations.push(ann);
                }
            }
        }
        combined
    }

    pub fn provide_prompt_annotations(
        &self,
        session: &TerminalSessionMeta,
        prompt_line: Option<&str>,
        buffer_line_number: Option<usize>,
        deadline: Duration,
        cancel: &CancelFlag,
    ) -> Vec<PromptAnnotation> {
        let req = TerminalProviderRequest::Prompt {
            prompt_line,
            buffer_line_number,
        };
        let mut merged = Vec::new();
        for resp in self.collect_responses(
            TerminalProviderSurface::Prompt,
            &req,
            session,
            deadline,
            cancel,
        ) {
            if let TerminalProviderResponse::PromptAnnotations(annotations) = resp {
                for ann in annotations {
                    if merged.len() >= MAX_ANNOTATIONS {
                        return merged;
                    }
                    merged.push(ann);
                }
            }
        }
        merged
    }

    pub fn provide_backgrounds(
        &self,
        session: &TerminalSessionMeta,
        reason: &str,
        terminal_background: Option<&str>,
        deadline: Duration,
        cancel: &CancelFlag,
    ) -> BackgroundOverlay {
        let req = TerminalProviderRequest::Background {
            reason,
            terminal_background,
        };
        let mut seen_ids = HashSet::new();
        let mut overlay = BackgroundOverlay::default();
        for resp in self.collect_responses(
            TerminalProviderSurface::Background,
            &req,
            session,
            deadline,
            cancel,
        ) {
            if let TerminalProviderResponse::Background(bg) = resp {
                if let Some(ms) = bg.refresh_after_ms {
                    let clamped = ms.clamp(MIN_BACKGROUND_REFRESH_MS, MAX_BACKGROUND_REFRESH_MS);
                    overlay.refresh_after_ms = Some(
                        overlay
                            .refresh_after_ms
                            .map_or(clamped, |prev| prev.min(clamped)),
                    );
                }
                for mut layer in bg.layers {
                    if overlay.layers.len() >= MAX_BACKGROUND_LAYERS {
                        break;
                    }
                    if !layer.id.is_empty() && seen_ids.insert(layer.id.clone()) {
                        layer.opacity = if layer.opacity.is_finite() {
                            layer.opacity.clamp(0.0, MAX_BACKGROUND_OPACITY)
                        } else {
                            0.0
                        };
                        overlay.layers.push(layer);
                    }
                }
            }
        }
        overlay
    }

    pub fn provide_theme_overrides(
        &self,
        session: &TerminalSessionMeta,
        reason: &str,
        dark: bool,
        deadline: Duration,
        cancel: &CancelFlag,
    ) -> TerminalThemeOverride {
        let req = TerminalProviderRequest::Theme { reason, dark };
        let mut merged = TerminalThemeOverride::default();
        for resp in self.collect_responses(
            TerminalProviderSurface::Theme,
            &req,
            session,
            deadline,
            cancel,
        ) {
            if let TerminalProviderResponse::Theme(theme) = resp {
                for (key, value) in theme.colors {
                    // Higher-priority provider wins conflicts per key.
                    merged.colors.entry(key).or_insert(value);
                }
            }
        }
        merged
    }
}

fn ranges_overlap(a_start: usize, a_len: usize, b_start: usize, b_len: usize) -> bool {
    let a_end = a_start.saturating_add(a_len);
    let b_end = b_start.saturating_add(b_len);
    a_start < b_end && b_start < a_end
}

#[cfg(test)]
#[path = "plugin_providers_tests.rs"]
mod tests;
