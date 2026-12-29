//! domain/vaultOrder.ts resolves missing positions in the original array,
//! before the view applies any filtering or sorting.
use super::{Note, PortForwardRule};
use crate::collation::compare;
use std::collections::{HashMap, HashSet};

pub(super) const STEP: i64 = 1000;

fn indexed(index: usize) -> i64 {
    (index as i64 + 1).saturating_mul(STEP)
}

pub fn next_note_order(notes: &[Note]) -> i64 {
    next_order(notes.iter().map(|note| note.order))
}

pub fn next_snippet_order(snippets: &[super::Snippet]) -> i64 {
    next_order(snippets.iter().map(|row| row.order))
}

fn next_order(orders: impl Iterator<Item = Option<i64>>) -> i64 {
    orders.enumerate()
        .map(|(i, order)| order.unwrap_or_else(|| indexed(i)))
        .fold(0, i64::max)
        .saturating_add(STEP)
}

pub(super) fn orders(values: impl Iterator<Item = Option<i64>>) -> Vec<i64> {
    let values: Vec<_> = values.collect();
    let mut used: HashSet<_> = values.iter().flatten().copied().collect();
    let mut next = STEP;
    values
        .into_iter()
        .enumerate()
        .map(|(i, order)| {
            order.unwrap_or_else(|| {
                next = next.max(indexed(i));
                while !used.insert(next) {
                    next += STEP;
                }
                next
            })
        })
        .collect()
}

fn ordered<T>(
    items: &[T],
    order: impl Fn(&T) -> Option<i64>,
    names: impl Fn(&T) -> (&str, &str),
) -> Vec<&T> {
    let mut rows: Vec<_> = orders(items.iter().map(order))
        .into_iter()
        .zip(items)
        .collect();
    rows.sort_by(|(a, left), (b, right)| {
        a.cmp(b).then_with(|| {
            let (label_a, id_a) = names(left);
            let (label_b, id_b) = names(right);
            compare(label_a, label_b).then_with(|| compare(id_a, id_b))
        })
    });
    rows.into_iter().map(|(_, item)| item).collect()
}

pub fn ordered_notes(notes: &[Note]) -> Vec<&Note> {
    ordered(notes, |n| n.order, |n| ("", &n.id))
}

pub fn ordered_forward_rules(rules: &[PortForwardRule]) -> Vec<&PortForwardRule> {
    ordered(rules, |r| r.order, |r| (&r.label, &r.id))
}

pub fn next_forward_order(rules: &[PortForwardRule]) -> i64 {
    orders(rules.iter().map(|r| r.order))
        .into_iter()
        .fold(0, i64::max)
        .saturating_add(STEP)
}

/// Preserve sparse ranks across unrelated saves. A drag can exchange two
/// equal-ranked rows, so compare their original relative positions as well.
fn apply_order<T>(
    previous: &[T],
    current: &mut [T],
    id: impl Fn(&T) -> &str,
    order: impl Fn(&mut T) -> &mut Option<i64>,
    ranks: Vec<i64>,
    sorted: Vec<&T>,
) {
    let positions: HashMap<_, _> = previous.iter().map(&id).zip(ranks).collect();
    let mut last = positions.values().copied().max().unwrap_or(0).max(0);
    let indices: HashMap<_, _> = sorted
        .into_iter()
        .enumerate()
        .map(|(i, item)| (id(item), i))
        .collect();
    let moved = !current
        .iter()
        .map(|item| indices.get(id(item)).copied().unwrap_or(usize::MAX))
        .is_sorted();
    for (i, item) in current.iter_mut().enumerate() {
        let value = if moved {
            indexed(i)
        } else {
            positions.get(id(item)).copied().unwrap_or_else(|| {
                last = last.saturating_add(STEP);
                last
            })
        };
        *order(item) = Some(value);
    }
}

pub fn apply_note_order(previous: &[Note], current: &mut [Note]) {
    apply_order(
        previous,
        current,
        |n| &n.id,
        |n| &mut n.order,
        orders(previous.iter().map(|n| n.order)),
        ordered_notes(previous),
    );
}

pub fn apply_forward_order(previous: &[PortForwardRule], current: &mut [PortForwardRule]) {
    let displayed = ordered_forward_rules(previous);
    if current.iter().map(|r| &r.id).eq(displayed.iter().map(|r| &r.id)) {
        // Missing ranks depend on the stored array positions, not the display
        // positions. Editing a rule must preserve both parts of that ordering.
        let slots: HashMap<_, _> = previous.iter().enumerate().map(|(i, r)| (&r.id, i)).collect();
        current.sort_by_key(|r| slots[&r.id]);
        for (rule, old) in current.iter_mut().zip(previous) {
            rule.order = old.order;
        }
        return;
    }
    apply_order(
        previous,
        current,
        |r| &r.id,
        |r| &mut r.order,
        orders(previous.iter().map(|r| r.order)),
        displayed,
    );
}
