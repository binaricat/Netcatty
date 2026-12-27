use super::*;

type Children = HashMap<String, Vec<SftpTransferItem>>;

#[derive(Default)]
struct Snapshot {
    transferred: u64,
    total: u64,
    current: Vec<SftpTransferItem>,
}

// Acknowledgements still advance durable progress during a soft pause. Freeze
// only this window's display, never the writer, its checkpoints or the controls.
pub(super) fn freeze(
    rows: &mut [SftpTransferItem],
    children: &Children,
    window: &mut Window,
    cx: &mut App,
) -> Children {
    let state = window.use_keyed_state("tc-pause-display", cx, |_, _| {
        HashMap::<String, Snapshot>::new()
    });
    state.update(cx, |saved, _| project(saved, rows, children))
}

fn project(
    saved: &mut HashMap<String, Snapshot>,
    rows: &mut [SftpTransferItem],
    children: &Children,
) -> Children {
    let mut prior = std::mem::take(saved);
    let mut summaries = Children::new();
    for row in rows.iter_mut().filter(|t| t.status == Status::Pausing && !t.pause_failed()) {
        let snapshot = prior.remove(&row.id).unwrap_or_else(|| Snapshot {
            transferred: row.transferred_bytes,
            total: row.total_bytes,
            current: children.get(&row.id).map_or_else(Vec::new, |tasks| {
                folders::summaries(tasks).into_iter().cloned().collect()
            }),
        });
        row.transferred_bytes = snapshot.transferred;
        row.total_bytes = snapshot.total;
        row.speed_bytes_per_sec = 0;
        row.details.phase = None;
        if row.details.is_directory {
            summaries.insert(row.id.clone(), snapshot.current.clone());
        }
        saved.insert(row.id.clone(), snapshot);
    }
    summaries
}

#[cfg(test)]
#[path = "pause_display_tests.rs"]
mod tests;
