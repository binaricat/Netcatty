//! The pane shows the five latest parent tasks. Its count and Clear button
//! describe the entire queue for this owner, including off-screen transfers.
use super::*;

pub(super) fn header(state: &SftpWorkspaceState, parents: &[&SftpTransferItem]) -> (usize, bool) {
    let active = parents
        .iter()
        .filter(|row| row.status.counts_as_active())
        .count();
    let settled = |row: &SftpTransferItem| {
        matches!(
            row.status,
            SftpTransferStatus::Completed | SftpTransferStatus::Cancelled
        )
    };
    if parents.iter().any(|row| settled(row)) {
        return (active, true);
    }
    let ids: std::collections::HashSet<_> = parents.iter().map(|row| row.id.as_str()).collect();
    let has_child = state.transfers.iter().any(|row| {
        !row.details.dismissed_child
            && settled(row)
            && row
                .details
                .parent_id
                .as_deref()
                .is_some_and(|id| ids.contains(id))
    });
    (active, has_child)
}

pub(super) fn limit_parents(state: &SftpWorkspaceState, rows: &mut Vec<&SftpTransferItem>) {
    // SftpView reverses append order. GPUI inserts new rows at the front.
    // A folder that leaves this queue should default to expanded if it
    // returns. Never reset the choices of other open terminal sidebars.
    if rows.len() > 5 {
        let mut collapsed = state.collapsed_transfer_parents.borrow_mut();
        for parent in &rows[5..] {
            if collapsed.is_empty() {
                break;
            }
            collapsed.remove(&parent.id);
        }
        rows.truncate(5);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use SftpTransferStatus::*;

    #[::core::prelude::v1::test]
    fn queue_visible_limit_keeps_the_full_count_and_expanded_children() {
        let mut state = SftpWorkspaceState::seeded_for_test();
        let mut row = state.transfers.remove(0);
        row.details = Default::default();
        state.transfers.clear();
        for (index, status) in [
            Completed, Failed, Paused, Active, Queued, Queued, Pausing, Active, Active,
        ]
        .into_iter()
        .enumerate()
        {
            row.id = index.to_string();
            row.status = status;
            state.transfers.insert(0, row.clone());
        }
        row.details.parent_id = Some("8".into());
        for (i, status) in [Completed, Cancelled, Failed].into_iter().enumerate() {
            row.id = format!("child-{i}");
            row.status = status;
            row.details.start_time = i as u64;
            state.transfers.insert(0, row.clone());
        }
        let mut parents: Vec<_> = state
            .transfers
            .iter()
            .filter(|t| t.details.parent_id.is_none())
            .collect();
        assert_eq!(header(&state, &parents), (6, true));
        state.collapsed_transfer_parents.borrow_mut().extend([
            "7".to_owned(), "3".to_owned(), "another-sidebar".to_owned(),
        ]);
        limit_parents(&state, &mut parents);
        assert!(!state.transfer_children_expanded("7"));
        assert!(state.transfer_children_expanded("3"));
        assert!(!state.transfer_children_expanded("another-sidebar"));
        assert_eq!(
            parents.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            ["8", "7", "6", "5", "4"]
        );
        let groups = queue_children::group(&state, &parents);
        assert_eq!(
            groups["8"]
                .iter()
                .map(|t| t.id.as_str())
                .collect::<Vec<_>>(),
            ["child-2", "child-0"]
        );
        state.apply(SftpAction::ClearCompletedTransfers);
        assert!(state.transfers.iter().all(|row| row.id != "0"));
        assert_eq!(state.queue_active_count(), 6);
        let parents: Vec<_> = state
            .transfers
            .iter()
            .filter(|t| t.details.parent_id.is_none())
            .collect();
        assert_eq!(header(&state, &parents), (6, true));
    }

    #[::core::prelude::v1::test]
    fn queue_visible_clear_failed_folder_preserves_retry_manifest_and_other_owners() {
        let mut state = SftpWorkspaceState::seeded_for_test();
        let mut parent = state.transfers.remove(0);
        parent.details = Default::default();
        parent.status = Failed;
        parent.details.is_directory = true;
        state.transfers.clear();
        let key = "host:alpha#sidebar=one";
        for (name, owner, target) in [
            ("main", "main-sftp-view", "local"),
            ("side", "sidebar", key),
        ] {
            parent.id = name.into();
            parent.details.owner_id = Some(owner.into());
            parent.source_label = "local".into();
            parent.details.target_connection_id = Some(target.into());
            state.transfers.push(parent.clone());
            for (i, status) in [Completed, Cancelled, Failed].into_iter().enumerate() {
                let mut child = parent.clone();
                child.id = format!("{name}-{i}");
                child.details.is_directory = false;
                child.details.parent_id = Some(name.into());
                child.status = status;
                state.transfers.push(child);
            }
        }
        assert!(state.completed_transfer_ids().is_empty());
        assert_eq!(header(&state, &[&state.transfers[0]]), (0, true));
        state.apply(SftpAction::ClearCompletedTransfers);
        assert_eq!(header(&state, &[&state.transfers[0]]), (0, false));
        assert_eq!(header(&state, &state.sidebar_transfers(key)), (0, true));
        state.apply(SftpAction::ClearSidebarCompleted(key.into()));
        assert_eq!(header(&state, &state.sidebar_transfers(key)), (0, false));
        assert_eq!(state.transfers.len(), 8);
        for row in &state.transfers {
            assert_eq!(row.details.dismissed_child, row.status != Failed);
        }
    }
}
