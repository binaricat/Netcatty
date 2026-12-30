use super::*;
use netcatty_domain::host_tree::order::sort_hosts_by_saved_order;
use std::collections::BTreeMap;

// Electron normalizeVaultOrder keeps explicit ties and skips every reserved slot.
pub(in crate::runtime::vault_runtime) fn fill_order<T>(
    rows: &mut [T],
    field: impl Fn(&mut T) -> &mut Option<i64>,
) {
    let mut used: std::collections::BTreeSet<_> =
        rows.iter_mut().filter_map(|row| *field(row)).collect();
    for (index, row) in rows.iter_mut().enumerate() {
        let order = field(row);
        if order.is_none() {
            let mut next = (index as i64 + 1) * 1000;
            while !used.insert(next) {
                next += 1000;
            }
            *order = Some(next);
        }
    }
}

// Normalize a projection so a new row never rewrites an unrelated record
// being edited or deleted in another window.
pub(in crate::runtime::vault_runtime) fn appended_order(existing: impl Iterator<Item = Option<i64>>) -> Option<i64> {
    let mut orders: Vec<_> = existing.chain([None]).collect();
    fill_order(&mut orders, |order| order);
    orders.pop().flatten()
}

type Ranks = BTreeMap<String, usize>;
fn ranks(mut rows: Vec<(&str, &str, Option<i64>)>) -> Ranks {
    fill_order(&mut rows, |row| &mut row.2);
    sort_hosts_by_saved_order(&mut rows, |r| r.2, |r| (r.1, r.0));
    rows.into_iter()
        .enumerate()
        .map(|(index, (id, _, _))| (id.into(), index))
        .collect()
}

impl VaultRuntime {
    pub(crate) fn keychain_ranks(&self) -> (Ranks, Ranks) {
        let p = self.payload();
        (
            ranks(
                p.keys
                    .iter()
                    .map(|k| (k.id.as_str(), k.label.as_str(), k.order))
                    .collect(),
            ),
            ranks(
                p.identities
                    .iter()
                    .map(|i| (i.id.as_str(), i.label.as_str(), i.order))
                    .collect(),
            ),
        )
    }

    pub(crate) fn reorder_keychain(
        &mut self,
        identities: bool,
        source: &str,
        target: &str,
        after: bool,
    ) -> Result<Option<SyncPayload>, DomainError> {
        if source == target {
            return Ok(None);
        }
        let snapshot = self.store.edit_snapshot_if_changed(|snap| {
            let p = &mut snap.payload;
            macro_rules! reorder {
                ($rows:expr) => {{
                    let rows = &mut $rows;
                    if !rows.iter().any(|r| r.id == source) || !rows.iter().any(|r| r.id == target)
                    {
                        return Err(DomainError::Storage("The item no longer exists.".into()));
                    }
                    fill_order(rows, |row| &mut row.order);
                    sort_hosts_by_saved_order(rows, |r| r.order, |r| (&r.label, &r.id));
                    let index = rows.iter().position(|r| r.id == source).unwrap();
                    let item = rows.remove(index);
                    let dest = rows.iter().position(|r| r.id == target).unwrap();
                    rows.insert(dest + usize::from(after), item);
                    for (i, item) in rows.iter_mut().enumerate() {
                        item.order = Some((i as i64 + 1) * 1000);
                    }
                }};
            }
            if identities {
                reorder!(p.identities)
            } else {
                reorder!(p.keys)
            }
            p.synced_at = chrono::Utc::now().timestamp_millis();
            Ok(true)
        })?;
        let previous = std::mem::replace(&mut self.snapshot, snapshot.into());
        *self.last_saved.lock() = self.snapshot.clone();
        Ok(Some(Arc::unwrap_or_clone(previous.0).payload))
    }
}

#[test]
fn keychain_order_skips_occupied_slots_and_preserves_existing_ties() {
    let rows = vec![("a", "Z", Some(2000)), ("b", "A", None), ("c", "B", None)];
    assert_eq!(appended_order(rows.iter().map(|row| row.2)), Some(5000));
    let ranked = ranks(rows);
    assert_eq!([ranked["a"], ranked["b"], ranked["c"]], [0, 1, 2]);
    let mut orders = [None, Some(1000), None, Some(1000), Some(3000)];
    fill_order(&mut orders, |order| order);
    assert_eq!(orders, [2000, 1000, 4000, 1000, 3000].map(Some));
}
