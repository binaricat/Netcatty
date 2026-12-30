//! Snapshot semantics for one direction of a note's edit history. The newest
//! revision is self-contained, so replacing the live note during sync cannot
//! change what a later undo restores. Older revisions store reverse edits.
use std::{collections::VecDeque, sync::Arc};

const MAX_REVISIONS: usize = 100;

#[derive(Debug, Clone, Default)]
pub struct NoteHistory {
    latest: Option<Arc<String>>,
    older: VecDeque<Edit>,
}

#[derive(Debug, Clone)]
struct Edit {
    prefix: usize,
    suffix: usize,
    removed: Arc<str>,
}

impl NoteHistory {
    pub fn latest(&self) -> Option<&str> {
        self.latest.as_deref().map(String::as_str)
    }

    pub fn push(&mut self, text: String) {
        if let Some(previous) = self.latest() {
            let edit = Edit::between(previous, &text);
            if self.older.len() == MAX_REVISIONS - 1 {
                self.older.pop_front();
            }
            self.older.push_back(edit);
        }
        self.latest = Some(Arc::new(text));
    }

    pub fn pop(&mut self) -> Option<String> {
        let latest = self.latest.take()?;
        self.latest = self
            .older
            .pop_back()
            .map(|edit| Arc::new(edit.restore(&latest)));
        Some(Arc::unwrap_or_clone(latest))
    }
}

impl Edit {
    fn between(old: &str, new: &str) -> Self {
        // Compare equal runs a block at a time. A byte mismatch can be in
        // the middle of a scalar, including in the shared suffix.
        let common = old.len().min(new.len());
        let mut prefix = 0;
        while common - prefix >= 1024
            && old.as_bytes()[prefix..prefix + 1024] == new.as_bytes()[prefix..prefix + 1024]
        {
            prefix += 1024;
        }
        while prefix < common && old.as_bytes()[prefix] == new.as_bytes()[prefix] {
            prefix += 1;
        }
        while !old.is_char_boundary(prefix) {
            prefix -= 1;
        }
        let mut suffix = 0;
        let tail = |s: &str, offset: usize| s.len() - offset;
        while common - prefix - suffix >= 1024 {
            let (a, b) = (tail(old, suffix), tail(new, suffix));
            if old.as_bytes()[a - 1024..a] != new.as_bytes()[b - 1024..b] {
                break;
            }
            suffix += 1024;
        }
        while suffix < common - prefix
            && old.as_bytes()[old.len() - 1 - suffix] == new.as_bytes()[new.len() - 1 - suffix]
        {
            suffix += 1;
        }
        while !old.is_char_boundary(old.len() - suffix) {
            suffix -= 1;
        }
        Self {
            prefix,
            suffix,
            removed: Arc::from(&old[prefix..old.len() - suffix]),
        }
    }

    fn restore(&self, text: &str) -> String {
        let mut previous = String::with_capacity(self.prefix + self.removed.len() + self.suffix);
        previous.push_str(&text[..self.prefix]);
        previous.push_str(&self.removed);
        previous.push_str(&text[text.len() - self.suffix..]);
        previous
    }
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
