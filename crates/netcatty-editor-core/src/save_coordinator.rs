//! Editor save coordinator and snapshot guards ported from official Netcatty:
//! - `application/state/textEditorSaveCoordinator.ts`
//! - `application/state/editorTabSave.ts`
//! - `components/TextEditorModal.tsx` (`TextEditorModalSnapshot`, `createTextEditorModalSnapshot`)
//! - `components/editor/TextEditorPane.tsx` (`isTextEditorReadOnly`, `canPromoteTextEditor`)

use std::collections::{HashMap, VecDeque};

/// Per-tab saving lifecycle (`application/state/editorTabStore.ts:16`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EditorSavingState {
    #[default]
    Idle,
    Saving,
    Error,
}

/// Captured editor viewport/cursor state preserved across promote-to-tab and pop-out/dock
/// (`components/TextEditorModal.tsx:34,215-222`, `components/editor/TextEditorPane.tsx:366`).
#[derive(Debug, Clone, PartialEq)]
pub struct EditorViewState {
    pub cursor_line: usize,
    pub cursor_col: usize,
    pub scroll_y: f64,
    pub selection_start: usize,
    pub selection_end: usize,
    pub selection_reversed: bool,
    pub extra_selections: Vec<std::ops::Range<usize>>,
    pub folded_lines: Vec<(usize, usize)>,
    pub scroll_x: f32,
}

impl Default for EditorViewState {
    fn default() -> Self {
        Self {
            cursor_line: 1,
            cursor_col: 1,
            scroll_y: 0.0,
            selection_start: 0,
            selection_end: 0,
            selection_reversed: false,
            extra_selections: Vec::new(),
            folded_lines: Vec::new(),
            scroll_x: 0.,
        }
    }
}

/// Official `isTextEditorReadOnly({ saving })` (`TextEditorPane.tsx:176`).
pub fn is_text_editor_read_only(saving: bool) -> bool {
    saving
}

/// Official `canPromoteTextEditor({ saving })` (`TextEditorPane.tsx:178`).
pub fn can_promote_text_editor(saving: bool) -> bool {
    !saving
}

/// Snapshot passed to `onPromoteToTab` / `onPopOut` (`TextEditorModal.tsx:22-35`).
#[derive(Debug, Clone, PartialEq)]
pub struct TextEditorModalSnapshot {
    pub file_name: String,
    pub baseline_content: String,
    pub content: String,
    pub language_id: String,
    pub word_wrap: bool,
    pub view_state: Option<EditorViewState>,
}

/// Source data for `create_text_editor_modal_snapshot` (`TextEditorModal.tsx:37-45`).
pub struct TextEditorModalSnapshotSource<'a> {
    pub file_name: &'a str,
    pub baseline_content: &'a str,
    pub content: &'a str,
    pub language_id: &'a str,
    pub word_wrap: bool,
    pub view_state: Option<EditorViewState>,
    pub saving: bool,
}

/// Returns `None` while `saving` is true; otherwise snapshots using the latest
/// saved baseline (`TextEditorModal.tsx:47-59`, `TextEditorModal.test.tsx:7-45`).
pub fn create_text_editor_modal_snapshot(
    source: TextEditorModalSnapshotSource<'_>,
) -> Option<TextEditorModalSnapshot> {
    if source.saving {
        return None;
    }
    Some(TextEditorModalSnapshot {
        file_name: source.file_name.to_string(),
        baseline_content: source.baseline_content.to_string(),
        content: source.content.to_string(),
        language_id: source.language_id.to_string(),
        word_wrap: source.word_wrap,
        view_state: source.view_state,
    })
}

/// Outcome of calling `TextEditorSaveCoordinator::request_save`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveRequestDecision {
    /// No save was in flight; caller must run the async write with this `generation` and `content`.
    Start { generation: u64, content: String },
    /// A save is already running with identical content; coalesce without starting a duplicate write.
    CoalescedInFlight,
    /// A save is already running with older content; queued to run immediately if the current write succeeds.
    QueuedFollowUp,
}

/// Outcome of completing an in-flight save in `TextEditorSaveCoordinator`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveFinishDecision {
    /// Generation no longer matches (coordinator was `reset()` after opening a new file or closing the tab).
    StaleDropped,
    /// Save succeeded and no follow-up is pending; coordinator is now idle.
    SucceededIdle { saved_content: String },
    /// Save succeeded AND a newer edit was queued during the write; caller must immediately dispatch the follow-up.
    SucceededStartFollowUp {
        saved_content: String,
        next_generation: u64,
        next_content: String,
    },
    /// Save failed; coordinator is now idle and any queued follow-up was dropped (matches official `if (!ok) return false`).
    Failed { error: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct InFlightSave {
    generation: u64,
    content: String,
}

/// Serialized save coordinator matching `application/state/textEditorSaveCoordinator.ts:20-90`:
/// - Never runs two overlapping writes for the same document.
/// - If content changes during an in-flight save, queues a follow-up write after success.
/// - Drops stale completions when `reset()` increments `generation`.
/// - Clears pending follow-up on error so failures are surfaced instead of overwritten.
#[derive(Debug, Clone, Default)]
pub struct TextEditorSaveCoordinator {
    in_flight: Option<InFlightSave>,
    pending: VecDeque<String>,
    generation: u64,
}

impl TextEditorSaveCoordinator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_saving(&self) -> bool {
        self.in_flight.is_some()
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn request_save(&mut self, content: String) -> SaveRequestDecision {
        if let Some(current) = &self.in_flight {
            if current.content == content {
                return SaveRequestDecision::CoalescedInFlight;
            }
            if !self.pending.contains(&content) {
                self.pending.push_back(content);
            }
            return SaveRequestDecision::QueuedFollowUp;
        }
        let gen = self.generation;
        self.in_flight = Some(InFlightSave {
            generation: gen,
            content: content.clone(),
        });
        SaveRequestDecision::Start {
            generation: gen,
            content,
        }
    }

    pub fn complete_success(&mut self, generation: u64) -> SaveFinishDecision {
        if generation != self.generation {
            return SaveFinishDecision::StaleDropped;
        }
        let Some(finished) = self.in_flight.take() else {
            return SaveFinishDecision::StaleDropped;
        };
        if finished.generation != generation {
            self.in_flight = Some(finished);
            return SaveFinishDecision::StaleDropped;
        }
        if let Some(next_content) = self.pending.pop_front() {
            self.in_flight = Some(InFlightSave {
                generation,
                content: next_content.clone(),
            });
            return SaveFinishDecision::SucceededStartFollowUp {
                saved_content: finished.content,
                next_generation: generation,
                next_content,
            };
        }
        SaveFinishDecision::SucceededIdle {
            saved_content: finished.content,
        }
    }

    pub fn complete_error(&mut self, generation: u64, error: String) -> SaveFinishDecision {
        if generation != self.generation {
            return SaveFinishDecision::StaleDropped;
        }
        let Some(finished) = self.in_flight.take() else {
            return SaveFinishDecision::StaleDropped;
        };
        if finished.generation != generation {
            self.in_flight = Some(finished);
            return SaveFinishDecision::StaleDropped;
        }
        self.pending.clear();
        SaveFinishDecision::Failed { error }
    }

    /// Increment generation and discard any in-flight/queued state
    /// (`textEditorSaveCoordinator.ts:82-88`).
    pub fn reset(&mut self) {
        self.generation = self.generation.saturating_add(1);
        self.in_flight = None;
        self.pending.clear();
    }
}

/// Per-tab save coordinator registry (`application/state/editorTabSave.ts:25-73`).
#[derive(Debug, Clone, Default)]
pub struct EditorTabSaveRegistry {
    coordinators: HashMap<String, TextEditorSaveCoordinator>,
}

impl EditorTabSaveRegistry {
    pub fn coordinator_mut(&mut self, tab_id: &str) -> &mut TextEditorSaveCoordinator {
        self.coordinators
            .entry(tab_id.to_string())
            .or_default()
    }

    pub fn is_saving(&self, tab_id: &str) -> bool {
        self.coordinators
            .get(tab_id)
            .is_some_and(TextEditorSaveCoordinator::is_saving)
    }

    /// Reset and remove the coordinator when a tab closes (`editorTabSave.ts:68-72`).
    pub fn release_tab(&mut self, tab_id: &str) {
        if let Some(mut coord) = self.coordinators.remove(tab_id) {
            coord.reset();
        }
    }

    pub fn clear(&mut self) {
        for coord in self.coordinators.values_mut() {
            coord.reset();
        }
        self.coordinators.clear();
    }

    pub fn len(&self) -> usize {
        self.coordinators.len()
    }

    pub fn is_empty(&self) -> bool {
        self.coordinators.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_coordinator_keeps_distinct_requested_revisions_in_order() {
        let mut coordinator = TextEditorSaveCoordinator::new();
        let SaveRequestDecision::Start { generation, .. } = coordinator.request_save("A".into()) else {
            panic!("first save should start");
        };
        for requested in ["B", "C", "B", "A", "D"] {
            coordinator.request_save(requested.into());
        }
        for (saved, next) in [("A", "B"), ("B", "C"), ("C", "D")] {
            assert_eq!(
                coordinator.complete_success(generation),
                SaveFinishDecision::SucceededStartFollowUp {
                    saved_content: saved.into(),
                    next_generation: generation,
                    next_content: next.into(),
                }
            );
        }
        assert_eq!(coordinator.complete_success(generation),
            SaveFinishDecision::SucceededIdle { saved_content: "D".into() });
        assert!(!coordinator.is_saving());
    }

    #[test]
    fn save_coordinator_serializes_queues_followup_and_drops_stale_reset() {
        let mut coord = TextEditorSaveCoordinator::new();
        let SaveRequestDecision::Start { generation: g0, .. } = coord.request_save("v1".into())
        else {
            panic!("expected Start");
        };
        assert_eq!(
            coord.request_save("v1".into()),
            SaveRequestDecision::CoalescedInFlight
        );
        assert_eq!(
            coord.request_save("v2".into()),
            SaveRequestDecision::QueuedFollowUp
        );

        // First save finishes -> immediately dispatches queued follow-up "v2"
        assert_eq!(
            coord.complete_success(g0),
            SaveFinishDecision::SucceededStartFollowUp {
                saved_content: "v1".into(),
                next_generation: g0,
                next_content: "v2".into(),
            }
        );
        assert!(coord.is_saving());

        // Reset invalidates in-flight save
        coord.reset();
        assert!(!coord.is_saving());
        assert_eq!(coord.complete_success(g0), SaveFinishDecision::StaleDropped);

        // Error drops queued follow-up and marks idle
        let SaveRequestDecision::Start { generation: g1, .. } = coord.request_save("v3".into())
        else {
            panic!("expected Start");
        };
        assert_eq!(
            coord.request_save("v4".into()),
            SaveRequestDecision::QueuedFollowUp
        );
        assert_eq!(
            coord.complete_error(g1, "permission denied".into()),
            SaveFinishDecision::Failed {
                error: "permission denied".into()
            }
        );
        assert!(!coord.is_saving());
    }
}
