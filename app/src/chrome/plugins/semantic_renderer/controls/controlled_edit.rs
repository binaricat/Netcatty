//! A new request identifies one author-initiated edit to the current
//! document. External values (including a different document) still reset
//! the field. Never store a second copy of the native undo stack.
use super::*;

const HISTORY_BYTES: usize = 4 * 1024 * 1024;

#[derive(Default)]
pub(super) struct ControlledEdit {
    receipt: Cell<u64>,
    bytes: Cell<usize>,
}

impl ControlledEdit {
    // Consume even if the update was stale, unchanged or arrived during IME.
    pub(super) fn take(&self, props: &Value) -> bool {
        let Some(id) = props["editRequest"].as_u64() else {
            return false;
        };
        self.receipt.replace(id) != id
    }

    pub(super) fn reset(&self) {
        self.bytes.set(0);
    }

    pub(super) fn apply<M: InputModeKind>(
        &self,
        input: &mut InputBaseState<M>,
        value: &str,
        window: &mut Window,
        cx: &mut Context<InputBaseState<M>>,
    ) {
        let old = input.value();
        let (start, suffix) = common_edges(&old, value);
        let end = old.len() - suffix;
        let replacement = &value[start..value.len() - suffix];
        let cost = end - start + replacement.len();
        // Native history caps the transaction count. Also bound the payload
        // of large scripted edits, keeping the newest edit undoable.
        if self.bytes.get() + cost > HISTORY_BYTES {
            input.set_value(old, window, cx);
            self.reset();
        }
        self.bytes.set(self.bytes.get() + cost);
        input.set_selected_range(start..end, cx);
        input.replace(replacement.to_owned(), window, cx);
    }
}

// Leave unchanged text out of the native undo record. Work in bytes but
// never split a code point, even when two emoji share three leading bytes.
fn common_edges(old: &str, new: &str) -> (usize, usize) {
    let mut start = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(start) {
        start -= 1;
    }
    let mut tail = old[start..]
        .bytes()
        .rev()
        .zip(new[start..].bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(old.len() - tail) {
        tail -= 1;
    }
    (start, tail)
}

#[cfg(test)]
mod tests {
    use super::common_edges;
    #[test]
    fn differences_preserve_scalar_boundaries_and_nonoverlapping_suffixes() {
        for old in ["", "a", "ab", "🌱🌱", "a叶🍊ab", "文b", "草🌱"] {
            for new in ["", "abb", "🌲🌱", "a叶🍉ab", "斈b", "草🌲", "🌱"] {
                let (a, b) = common_edges(old, new);
                assert_eq!(
                    format!(
                        "{}{}{}",
                        &old[..a],
                        &new[a..new.len() - b],
                        &old[old.len() - b..]
                    ),
                    new
                );
            }
        }
    }
}
