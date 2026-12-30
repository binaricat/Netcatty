use super::*;

fn valid_identity(id: &str) -> bool {
    id.len() == 64
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

fn indexed(task: &PersistedTransferTask) -> bool {
    task.directory_entry_index
        .is_some_and(|index| index < MAX_CHILDREN as u64)
        && task
            .directory_entry_identity
            .as_deref()
            .is_some_and(valid_identity)
}

/// A checkpoint covers every indexed entry up to the first missing index.
/// Only completed entries without cleanup warnings disappear from the snapshot.
pub(in super::super) fn compact_indexed(
    tasks: &mut Vec<PersistedTransferTask>,
    eligible: impl Fn(&PersistedTransferTask) -> bool,
) {
    let mut groups = HashMap::<String, Vec<usize>>::new();
    let mut parents = Vec::new();
    for (i, task) in tasks.iter().enumerate() {
        if let Some(id) = &task.parent_task_id {
            groups.entry(id.clone()).or_default().push(i);
        } else if task.is_directory && !task.status.is_terminal() && eligible(task) {
            parents.push(i);
        }
    }
    let mut remove = vec![false; tasks.len()];
    for parent in parents {
        let Some(mut children) = groups.remove(&tasks[parent].id) else {
            continue;
        };
        if children.len() > MAX_CHILDREN {
            continue;
        }
        let prior = tasks[parent].directory_checkpoint.as_ref();
        if prior.is_some_and(|cp| {
            !valid_identity(&cp.manifest)
                || cp.completed > cp.covered
                || cp.covered > MAX_CHILDREN
                || !matches!(cp.version, 1 | 2)
        }) {
            continue;
        }
        if prior.is_none() && children.iter().any(|&i| !indexed(&tasks[i])) {
            children.sort_by(|&i, &j| {
                traversal::compare(&tasks[i].source_path, &tasks[j].source_path)
            });
            for (index, &i) in children.iter().enumerate() {
                let row = &mut tasks[i];
                row.directory_entry_index = Some(index as u64);
                row.directory_entry_identity = Some(hex_digest(
                    json!([
                        row.source_path,
                        row.target_path,
                        row.total_bytes,
                        row.source_last_modified.unwrap_or(0)
                    ])
                    .to_string(),
                ));
            }
        }
        let mut entries = HashMap::with_capacity(children.len());
        let mut duplicate = false;
        for &i in &children {
            let row = &tasks[i];
            if indexed(row)
                && entries
                    .insert(row.directory_entry_index.unwrap() as usize, i)
                    .is_some()
            {
                duplicate = true;
                break;
            }
        }
        // Ambiguous rows must never cause two files to be counted as one.
        if duplicate {
            continue;
        }
        let prior = tasks[parent].directory_checkpoint.as_ref();
        let start = prior.map_or(0, |cp| cp.covered);
        let mut covered = start;
        while entries.contains_key(&covered) {
            covered += 1;
        }
        let mut folded = 0;
        for (&index, &i) in &entries {
            let row = &tasks[i];
            if index < covered
                && row.status == TransferTaskStatus::Completed
                && row.warning.as_deref().is_none_or(str::is_empty)
            {
                folded += 1;
                remove[i] = true;
            }
        }
        if covered == start && folded == 0 {
            continue;
        }
        let version = prior.map_or(2, |cp| cp.version);
        let completed = covered.min(prior.map_or(0, |cp| cp.completed) + folded);
        let manifest = extend_manifest(
            version,
            prior.map(|cp| cp.manifest.as_str()),
            (start..covered).map(|i| tasks[entries[&i]].directory_entry_identity.clone().unwrap()),
        );
        let parent = &mut tasks[parent];
        parent.directory_checkpoint = Some(DirectoryCheckpoint {
            version,
            covered,
            completed,
            manifest,
        });
        parent.transferred_bytes = parent.transferred_bytes.max(completed as u64);
    }
    let mut flags = remove.into_iter();
    tasks.retain(|_| !flags.next().unwrap());
}
