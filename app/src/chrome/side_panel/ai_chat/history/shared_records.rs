//! Different panels in a profile can display the same history. Share only
//! complete, immutable records that are still owned by a live panel.
use serde_json::Value;
use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Weak},
};

#[derive(Default)]
struct Records {
    profile: PathBuf,
    rows: HashMap<String, Weak<Value>>,
}

thread_local! {
    static RECORDS: RefCell<Records> = RefCell::default();
}

pub(super) fn reuse(profile: &Path, records: Vec<Value>) -> Vec<Arc<Value>> {
    RECORDS.with_borrow_mut(|index| {
        if index.profile != profile {
            *index = Records {
                profile: profile.to_owned(),
                ..Default::default()
            };
        }
        index.rows.retain(|_, row| row.strong_count() != 0);
        if index.rows.len() < index.rows.capacity() / 4 {
            index.rows.shrink_to_fit();
        }
        records
            .into_iter()
            .map(|record| {
                let Some(id) = record["id"].as_str() else {
                    return Arc::new(record);
                };
                // A timestamp can be reused by a concurrent edit or restore.
                if let Some(shared) = index
                    .rows
                    .get(id)
                    .and_then(Weak::upgrade)
                    .filter(|s| **s == record)
                {
                    return shared;
                }
                let id = id.to_owned();
                let row = Arc::new(record);
                index.rows.insert(id, Arc::downgrade(&row));
                row
            })
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn share_only_same_profile_same_revision_without_retaining_closed_panels() {
        let load = |profile: &str, message: &str| {
            reuse(
                Path::new(profile),
                vec![json!({"id":"a","updatedAt":1,"messages":[message]})],
            )
            .remove(0)
        };
        let a = load("first", "one");
        assert!(Arc::ptr_eq(&a, &load("first", "one")));
        assert!(!Arc::ptr_eq(&a, &load("first", "edit")));
        let b = load("second", "one");
        assert!(!Arc::ptr_eq(&a, &b));
        let weak = Arc::downgrade(&b);
        drop(b);
        assert!(weak.upgrade().is_none());
    }
}
