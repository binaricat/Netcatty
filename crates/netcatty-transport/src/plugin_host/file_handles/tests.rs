use super::*;
use std::sync::Arc;

fn make(path: &Path, generation: &str) -> PluginFiles {
    PluginFiles::new(
        path,
        "org.example.books",
        generation,
        CancellationToken::new(),
    )
}

#[test]
fn same_plugin_restart_keeps_only_bound_files_until_revoked() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.txt");
    fs::write(&path, b"chapter").unwrap();
    let first = Arc::new(make(dir.path(), "one"));
    let pending = Arc::downgrade(&first);
    let id = first.selected(&path).unwrap();
    let previous = first.access(&id).unwrap();
    assert_eq!(previous.read(7).unwrap(), b"chapter");
    assert!(previous.read(6).is_err());
    let (token, name) = first.bind(&id).unwrap();
    assert_eq!(name, "fixture.txt");
    let raw = fs::read_to_string(&first.records).unwrap();
    assert!(!raw.contains(&token));
    let second = make(dir.path(), "one");
    assert!(second.access(&id).is_err());
    second.close(&id);
    assert!(previous.valid());
    drop(first);
    assert!(!previous.valid());
    assert!(pending.upgrade().is_none());
    let other = PluginFiles::new(
        dir.path(),
        "org.example.other",
        "one",
        CancellationToken::new(),
    );
    assert!(other.reopen(&token).unwrap().is_none());
    assert!(make(dir.path(), "two").reopen(&token).unwrap().is_none());
    let reopened = second.reopen(&token).unwrap().unwrap();
    assert_ne!(reopened, id);
    let access = second.access(&reopened).unwrap();
    assert_eq!(access.read(7).unwrap(), b"chapter");
    assert!(second.revoke(&token).unwrap());
    assert!(!second.revoke(&token).unwrap());
    assert!(!access.valid());
    assert!(second.access(&reopened).is_err());
    assert!(make(dir.path(), "one").reopen(&token).unwrap().is_none());
}

#[test]
fn cancelling_a_worker_rejects_late_dialog_results_and_binding_updates() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sample");
    fs::write(&path, b"hello").unwrap();
    let files = make(dir.path(), "a");
    let id = files.selected(&path).unwrap();
    let (token, _) = files.bind(&id).unwrap();
    let access = files.access(&id).unwrap();
    files.stop.cancel();
    clear(dir.path()).unwrap();
    assert!(access.read(5).is_err());
    assert!(!access.valid());
    assert!(files.selected(&path).is_err());
    assert!(files.bind(&id).is_err());
    assert!(files.reopen(&token).is_err());
    assert!(files.revoke(&token).is_err());
    assert!(!files.records.exists());
    assert!(make(dir.path(), "a").reopen(&token).unwrap().is_none());
}

#[test]
fn quotas_reject_without_evicting_and_release_on_close_or_worker_drop() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("quota.txt");
    fs::write(&path, b"quota").unwrap();
    for _ in 0..100 {
        let files = make(dir.path(), "a");
        assert!(files.selected(dir.path()).is_err());
        let ids: Vec<_> = (0..MAX_HANDLES)
            .map(|_| files.selected(&path).unwrap())
            .collect();
        assert_eq!(files.selected(&path), Err(FULL));
        let held = files.access(&ids[0]).unwrap();
        files.close(&ids[0]);
        assert!(held.stop.is_cancelled());
        files.selected(&path).unwrap();
        for id in &ids[1..] {
            assert!(files.access(id).is_ok());
        }
    }
}

#[cfg(unix)]
#[test]
fn replacing_a_selected_path_with_a_symlink_does_not_redirect_the_grant() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("selected");
    let other = dir.path().join("other");
    fs::write(&path, b"one").unwrap();
    fs::write(&other, b"two").unwrap();
    let files = make(dir.path(), "a");
    let id = files.selected(&path).unwrap();
    let (token, _) = files.bind(&id).unwrap();
    fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink(other, &path).unwrap();
    assert!(!files.access(&id).unwrap().valid());
    let reopened = files.reopen(&token).unwrap().unwrap();
    assert!(files.access(&reopened).unwrap().read(99).is_err());
}

#[test]
fn transfer_direction_ticket_size_and_abort_are_enforced() {
    let dir = tempfile::tempdir().unwrap();
    let profile = tempfile::tempdir().unwrap();
    let path = dir.path().join("chapter");
    fs::write(&path, b"old").unwrap();
    let files = make(profile.path(), "one");
    let id = files.selected(&path).unwrap();
    let file = files.access(&id).unwrap();
    assert!(file.begin_write(PluginFiles::MAX_FILE_BYTES + 1).is_err());
    let (token, len) = file.begin_read(3).unwrap();
    assert_eq!(len, 3);
    assert!(file.begin_write(3).is_err());
    assert!(file.chunk("other", None).is_err());
    assert!(file.chunk(&token, Some(b"bad")).is_err());
    let token = file.begin_write(3).unwrap();
    assert!(file.chunk(&token, Some(b"extra")).is_err());
    let mut block = vec![15; CHUNK];
    for _ in 0..20 {
        let token = file.begin_write(CHUNK as u64 + 1).unwrap();
        file.chunk(&token, Some(&block)).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"old");
        file.abort_transfer(&token);
        assert!(file.chunk(&token, Some(&[1])).is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
    let token = file.begin_write(CHUNK as u64 + 1).unwrap();
    file.chunk(&token, Some(&block)).unwrap();
    file.chunk(&token, Some(&[23])).unwrap();
    block.push(23);
    assert_eq!(file.read(block.len() as u64).unwrap(), block);
    assert!(file.chunk(&token, Some(&[1])).is_err());
    let token = file.begin_write(0).unwrap();
    file.chunk(&token, Some(&[])).unwrap();
    assert!(file.read(0).unwrap().is_empty());
}

#[test]
fn closing_a_handle_or_runtime_discards_incomplete_staged_writes() {
    let dir = tempfile::tempdir().unwrap();
    let profile = tempfile::tempdir().unwrap();
    let path = dir.path().join("saved");
    fs::write(&path, b"safe").unwrap();
    for action in 0..4 {
        let files = make(profile.path(), "one");
        let id = files.selected(&path).unwrap();
        let file = files.access(&id).unwrap();
        let token = file.begin_write(CHUNK as u64 + 1).unwrap();
        file.chunk(&token, Some(&vec![0; CHUNK])).unwrap();
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
        match action {
            0 => files.close(&id),
            1 => drop(files),
            2 => file.abort_transfer(&token),
            _ => files.stop.cancel(),
        }
        assert!(file.chunk(&token, Some(&[0])).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"safe");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}

#[test]
fn two_handles_cannot_overwrite_an_intervening_commit_even_at_the_same_size() {
    let dir = tempfile::tempdir().unwrap();
    let profile = tempfile::tempdir().unwrap();
    let path = dir.path().join("records");
    fs::write(&path, b"base").unwrap();
    let files = make(profile.path(), "one");
    let first = files.access(&files.selected(&path).unwrap()).unwrap();
    let other = files.access(&files.selected(&path).unwrap()).unwrap();
    assert_eq!(first.read(4).unwrap(), b"base");
    assert_eq!(other.read(4).unwrap(), b"base");
    let saved_time = fs::metadata(&path).unwrap().modified().unwrap();
    let pending = first.begin_write(4).unwrap();
    let winner = other.begin_write(4).unwrap();
    other.chunk(&winner, Some(b"next")).unwrap();
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(saved_time)
        .unwrap();
    assert!(first.chunk(&pending, Some(b"lost")).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"next");
    // Retrying without reloading must not take ownership of external edits.
    let retry = first.begin_write(4).unwrap();
    assert!(first.chunk(&retry, Some(b"lost")).is_err());
    assert_eq!(first.read(4).unwrap(), b"next");
    for data in [b"mine", b"more"] {
        let save = first.begin_write(4).unwrap();
        first.chunk(&save, Some(data)).unwrap();
        assert_eq!(fs::read(&path).unwrap(), data);
    }
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn deletion_and_new_files_during_transfer_are_preserved() {
    let dir = tempfile::tempdir().unwrap();
    let profile = tempfile::tempdir().unwrap();
    let path = dir.path().join("report");
    let files = make(profile.path(), "one");
    let file = files.access(&files.selected(&path).unwrap()).unwrap();
    let pending = file.begin_write(CHUNK as u64 + 1).unwrap();
    file.chunk(&pending, Some(&vec![0; CHUNK])).unwrap();
    fs::write(&path, b"new").unwrap();
    assert!(file.chunk(&pending, Some(b"!")).is_err());
    assert_eq!(file.read(3).unwrap(), b"new");
    fs::remove_file(&path).unwrap();
    let save = file.begin_write(3).unwrap();
    assert!(file.chunk(&save, Some(b"old")).is_err());
    assert!(!path.exists());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn failed_read_cannot_authorize_a_different_version_for_writing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("report");
    fs::write(&path, b"old").unwrap();
    let files = make(dir.path(), "one");
    let file = files.access(&files.selected(&path).unwrap()).unwrap();
    assert_eq!(file.read(3).unwrap(), b"old");
    fs::write(&path, vec![7; CHUNK + 1]).unwrap();
    let (ticket, _) = file.begin_read(CHUNK as u64 + 1).unwrap();
    file.chunk(&ticket, None).unwrap();
    fs::write(&path, vec![9; CHUNK + 2]).unwrap();
    assert!(file.chunk(&ticket, None).is_err());
    let write = file.begin_write(3).unwrap();
    assert!(file.chunk(&write, Some(b"new")).is_err());
    assert_eq!(fs::read(&path).unwrap(), vec![9; CHUNK + 2]);
}

#[test]
fn sqlite_main_file_is_not_a_standalone_snapshot_while_wal_has_pages() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("no-extension");
    let wal = root.path().join("no-extension-wal");
    let shm = root.path().join("no-extension-shm");
    let db = b"SQLite format 3\0\x10\x00\x02\x02";
    fs::write(&path, db).unwrap();
    let files = make(root.path(), "one");
    let id = files.selected(&path).unwrap();
    let file = files.access(&id).unwrap();
    let (token, _) = files.bind(&id).unwrap();
    fs::write(&wal, b"independent data").unwrap();
    assert!(file.read(100).is_err());
    let restored = files
        .access(&files.reopen(&token).unwrap().unwrap())
        .unwrap();
    assert!(restored.read(100).is_err());
    fs::write(&wal, []).unwrap();
    assert_eq!(restored.read(100).unwrap(), db);
    for marker in [&wal, &shm] {
        fs::write(marker, []).unwrap();
        let save = restored.begin_write(db.len() as u64).unwrap();
        assert!(restored.chunk(&save, Some(db)).is_err());
        fs::remove_file(marker).unwrap();
    }
    let save = restored.begin_write(db.len() as u64).unwrap();
    restored.chunk(&save, Some(db)).unwrap();
    assert_eq!(restored.read(100).unwrap(), db);
}

#[test]
fn sqlite_wal_appearing_during_a_chunked_read_or_save_as_prevents_publication() {
    journal_during_transfer("data.db-wal");
}

#[test]
fn sqlite_rollback_during_a_chunked_read_or_save_as_prevents_publication() {
    journal_during_transfer("data.db-journal");
}

fn journal_during_transfer(name: &str) {
    let root = tempfile::tempdir().unwrap();
    let profile = tempfile::tempdir().unwrap();
    let path = root.path().join("data.db");
    let journal = root.path().join(name);
    let mut db = vec![0; CHUNK + 1];
    db[..20].copy_from_slice(b"SQLite format 3\0\x10\x00\x02\x02");
    fs::write(&path, &db).unwrap();
    let files = make(profile.path(), "one");
    let file = files.access(&files.selected(&path).unwrap()).unwrap();
    let (read, _) = file.begin_read(db.len() as u64).unwrap();
    file.chunk(&read, None).unwrap();
    fs::write(&journal, b"pending").unwrap();
    assert!(file.chunk(&read, None).is_err());
    fs::remove_file(&journal).unwrap();
    let other = files.access(&files.selected(&path).unwrap()).unwrap();
    let write = other.begin_write(db.len() as u64).unwrap();
    other.chunk(&write, Some(&db[..CHUNK])).unwrap();
    fs::write(&journal, b"pending").unwrap();
    assert!(other.chunk(&write, Some(&[7])).is_err());
    assert_eq!(fs::read(&path).unwrap(), db);
    assert_eq!(fs::read(&journal).unwrap(), b"pending");
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 2);
    if name.ends_with("-journal") {
        fs::write(&journal, []).unwrap();
        assert_eq!(file.read(db.len() as u64).unwrap(), db);
        let save = file.begin_write(db.len() as u64).unwrap();
        file.chunk(&save, Some(&db[..CHUNK])).unwrap();
        file.chunk(&save, Some(&[7])).unwrap();
        assert_eq!(fs::read(&path).unwrap()[CHUNK], 7);
        assert_eq!(fs::metadata(journal).unwrap().len(), 0);
    }
}

#[test]
fn ordinary_selected_files_are_unaffected_by_similarly_named_neighbors() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("report.sqlite");
    fs::write(&path, b"some report").unwrap();
    fs::write(root.path().join("report.sqlite-journal"), b"unrelated").unwrap();
    fs::write(root.path().join("report.sqlite-wal"), b"unrelated").unwrap();
    let files = make(root.path(), "one");
    let file = files.access(&files.selected(&path).unwrap()).unwrap();
    assert_eq!(file.read(100).unwrap(), b"some report");
    let save = file.begin_write(4).unwrap();
    file.chunk(&save, Some(b"next")).unwrap();
    assert_eq!(file.read(100).unwrap(), b"next");
}

#[test]
fn external_revocation_blocks_staged_write_and_rebinding_but_preserves_other_grants() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("document");
    fs::write(&path, b"old").unwrap();
    let issuer = make(root.path(), "one");
    let selected = issuer.selected(&path).unwrap();
    let grant = issuer.bind(&selected).unwrap().0;
    let independent = issuer.bind(&selected).unwrap().0;
    let worker = make(root.path(), "one");
    let id = worker.reopen(&grant).unwrap().unwrap();
    let file = worker.access(&id).unwrap();
    let kept = worker
        .access(&worker.reopen(&independent).unwrap().unwrap())
        .unwrap();
    let token = file.begin_write(CHUNK as u64 + 1).unwrap();
    file.chunk(&token, Some(&vec![1; CHUNK])).unwrap();
    assert!(issuer.revoke(&grant).unwrap());
    assert_eq!(file.chunk(&token, Some(b"a")), Err(INVALID));
    assert_eq!(worker.bind(&id), Err(INVALID));
    assert_eq!(file.read(10), Err(INVALID));
    assert_eq!(kept.read(10).unwrap(), b"old");
    assert_eq!(issuer.access(&selected).unwrap().read(10).unwrap(), b"old");
    assert_eq!(fs::read(&path).unwrap(), b"old");
    assert_eq!(worker.load().unwrap().entries.len(), 1);
    assert!(!fs::read_dir(root.path()).unwrap().any(|e| e
        .unwrap()
        .file_name()
        .to_string_lossy()
        .starts_with(".tmp")));
}

#[test]
fn another_worker_clearing_grants_interrupts_chunked_read_and_releases_slots() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("document");
    fs::write(&path, vec![1; CHUNK + 1]).unwrap();
    let issuer = make(root.path(), "one");
    let grant = issuer.bind(&issuer.selected(&path).unwrap()).unwrap().0;
    let worker = make(root.path(), "one");
    let handles: Vec<_> = (0..MAX_HANDLES)
        .map(|_| {
            let id = worker.reopen(&grant).unwrap().unwrap();
            worker.access(&id).unwrap()
        })
        .collect();
    let (token, _) = handles[0].begin_read(CHUNK as u64 + 1).unwrap();
    handles[0].chunk(&token, None).unwrap();
    clear(root.path()).unwrap();
    assert_eq!(handles[0].chunk(&token, None), Err(INVALID));
    for _ in 0..MAX_HANDLES {
        worker.selected(&path).unwrap();
    }
    assert!(handles.iter().all(|a| !a.valid()));
}

#[test]
fn changed_binding_target_or_package_generation_invalidates_existing_leases() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("source");
    fs::write(&path, b"old").unwrap();
    let worker = make(root.path(), "one");
    let selected = worker.selected(&path).unwrap();
    for change_owner in [false, true] {
        let grant = worker.bind(&selected).unwrap().0;
        let id = worker.reopen(&grant).unwrap().unwrap();
        let lease = worker.access(&id).unwrap();
        let mut records = worker.load().unwrap();
        if change_owner {
            records.owner.push_str("-updated");
        } else {
            records.entries.insert(
                package::hash(grant.as_bytes()),
                root.path().join("different"),
            );
        }
        worker.save(&records).unwrap();
        assert_eq!(worker.bind(&id), Err(INVALID));
        assert!(!lease.valid());
    }
}

#[test]
fn competing_registry_update_cannot_publish_or_reissue_grants() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("document");
    fs::write(&path, b"old").unwrap();
    let worker = make(root.path(), "one");
    let selected = worker.selected(&path).unwrap();
    let grant = worker.bind(&selected).unwrap().0;
    let id = worker.reopen(&grant).unwrap().unwrap();
    let lease = worker.access(&id).unwrap();
    let ticket = lease.begin_write(3).unwrap();
    let lock = lock_registry(root.path()).unwrap();
    assert!(worker.revoke(&grant).is_err());
    assert!(worker.bind(&id).is_err());
    assert!(clear(root.path()).is_err());
    assert_eq!(lease.chunk(&ticket, Some(b"new")), Err(STORAGE));
    assert_eq!(fs::read(&path).unwrap(), b"old");
    drop(lock);
    let retry = lease.begin_write(3).unwrap();
    lease.chunk(&retry, Some(b"new")).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"new");
}

#[test]
fn revoke_all_expires_picker_grants_even_without_a_saved_binding() {
    let profile = tempfile::tempdir().unwrap();
    let docs = tempfile::tempdir().unwrap();
    let path = docs.path().join("document");
    fs::write(&path, b"old").unwrap();
    let worker = make(profile.path(), "one");
    let id = worker.selected(&path).unwrap();
    let lease = worker.access(&id).unwrap();
    let pending = lease.begin_write(CHUNK as u64 + 1).unwrap();
    lease.chunk(&pending, Some(&vec![0; CHUNK])).unwrap();
    assert!(!worker.records.exists());
    clear(profile.path()).unwrap();
    let fresh = worker.selected(&path).unwrap();
    assert_eq!(worker.bind(&id), Err(INVALID));
    assert_eq!(lease.chunk(&pending, Some(b"!")), Err(INVALID));
    assert_eq!(lease.read(3), Err(INVALID));
    assert_eq!(fs::read(&path).unwrap(), b"old");
    assert_eq!(fs::read_dir(docs.path()).unwrap().count(), 1);
    let current = worker.access(&fresh).unwrap();
    assert_eq!(current.read(3).unwrap(), b"old");
    let ticket = current.begin_write(3).unwrap();
    current.chunk(&ticket, Some(b"new")).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"new");
}

#[test]
fn revoke_all_releases_untouched_picker_slots_and_blocks_old_reads() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("large");
    fs::write(&path, vec![3; CHUNK + 1]).unwrap();
    let worker = make(root.path(), "one");
    let ids: Vec<_> = (0..MAX_HANDLES)
        .map(|_| worker.selected(&path).unwrap())
        .collect();
    let file = worker.access(&ids[0]).unwrap();
    let (token, _) = file.begin_read(CHUNK as u64 + 1).unwrap();
    file.chunk(&token, None).unwrap();
    clear(root.path()).unwrap();
    for _ in 0..MAX_HANDLES {
        worker.selected(&path).unwrap();
    }
    assert_eq!(file.chunk(&token, None), Err(INVALID));
    assert!(ids.iter().all(|id| worker.access(id).is_err()));
}

#[test]
fn picker_publication_rechecks_authority_and_fails_closed_on_invalid_marker() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("document");
    fs::write(&path, b"old").unwrap();
    let worker = make(root.path(), "one");
    let id = worker.selected(&path).unwrap();
    let lease = worker.access(&id).unwrap();
    let ticket = lease.begin_write(3).unwrap();
    let lock = lock_registry(root.path()).unwrap();
    assert_eq!(lease.chunk(&ticket, Some(b"new")), Err(STORAGE));
    assert_eq!(fs::read(&path).unwrap(), b"old");
    drop(lock);
    fs::write(root.path().join(PICKER_GENERATION), b"invalid").unwrap();
    assert_eq!(worker.bind(&id), Err(INVALID));
    assert_eq!(lease.read(3), Err(INVALID));
    assert_eq!(worker.selected(&path), Err(STORAGE));
    clear(root.path()).unwrap();
    assert!(worker.selected(&path).is_ok());
}

#[test]
fn dialog_results_cannot_cross_revocation_or_new_picker_generation() {
    let profile = tempfile::tempdir().unwrap();
    let docs = tempfile::tempdir().unwrap();
    let path = docs.path().join("sample");
    fs::write(&path, b"ok").unwrap();
    let files = Arc::new(make(profile.path(), "one"));
    let first = files.prepare_picker().unwrap();
    let second = files.prepare_picker().unwrap();
    clear(profile.path()).unwrap();
    assert!(matches!(first.selected(&path), Err(INVALID)));
    assert_eq!(generation(profile.path()).unwrap(), None);
    let fresh = files.prepare_picker().unwrap();
    assert!(matches!(second.selected(&path), Err(INVALID)));
    assert!(files.handles.lock().is_empty());
    let (owner, id) = fresh.selected(&path).unwrap();
    assert!(Arc::ptr_eq(&owner, &files));
    assert_eq!(owner.access(&id).unwrap().read(2).unwrap(), b"ok");
}

#[test]
fn outstanding_picker_does_not_keep_worker_alive_or_depend_on_individual_binding() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("doc");
    fs::write(&path, b"ok").unwrap();
    let files = Arc::new(make(root.path(), "one"));
    let id = files.selected(&path).unwrap();
    let grant = files.bind(&id).unwrap().0;
    let independent = files.prepare_picker().unwrap();
    assert!(files.revoke(&grant).unwrap());
    assert!(independent.selected(&path).is_ok());
    let cancelled = files.prepare_picker().unwrap();
    let abandoned = files.prepare_picker().unwrap();
    let weak = Arc::downgrade(&files);
    files.stop.cancel();
    assert!(matches!(cancelled.selected(&path), Err(INVALID)));
    drop(files);
    assert!(weak.upgrade().is_none());
    assert!(matches!(abandoned.selected(&path), Err(INVALID)));
}

#[tokio::test]
async fn revoked_idle_transfers_and_unanswered_dialogs_are_released_without_another_call() {
    let root = tempfile::tempdir().unwrap();
    let docs = tempfile::tempdir().unwrap();
    let path = docs.path().join("doc");
    fs::write(&path, b"old").unwrap();
    let files = Arc::new(make(root.path(), "one"));
    files.observe_revocations(&tokio::runtime::Handle::current());
    let selected = files.selected(&path).unwrap();
    let grant = files.bind(&selected).unwrap().0;
    let saved = files.reopen(&grant).unwrap().unwrap();
    let picker = files.prepare_picker().unwrap();
    let leases = [
        files.access(&selected).unwrap(),
        files.access(&saved).unwrap(),
    ];
    for file in &leases {
        let ticket = file.begin_write(CHUNK as u64 + 1).unwrap();
        file.chunk(&ticket, Some(&vec![0; CHUNK])).unwrap();
    }
    assert_eq!(fs::read_dir(docs.path()).unwrap().count(), 3);
    clear(root.path()).unwrap();
    let fresh = files.prepare_picker().unwrap();
    let (_, id) = fresh.selected(&path).unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(4), async {
        picker.revoked().await;
        while fs::read_dir(docs.path()).unwrap().count() != 1 {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert!(leases.iter().all(|lease| lease.stop.is_cancelled()));
    assert_eq!(files.handles.lock().len(), 1);
    assert_eq!(files.access(&id).unwrap().read(3).unwrap(), b"old");
    assert!(matches!(picker.selected(&path), Err(INVALID)));
}

#[test]
fn idle_sweep_removes_only_the_withdrawn_token_and_forgets_dismissed_dialogs() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("doc");
    fs::write(&path, b"ok").unwrap();
    let files = Arc::new(make(root.path(), "one"));
    for _ in 0..100 {
        drop(files.prepare_picker().unwrap());
    }
    files.check_revocations();
    assert!(files.pickers.lock().is_empty());
    let id = files.selected(&path).unwrap();
    let grant = files.bind(&id).unwrap().0;
    let other = files.bind(&id).unwrap().0;
    let removed = files.reopen(&grant).unwrap().unwrap();
    let kept = files.reopen(&other).unwrap().unwrap();
    let pending = files.prepare_picker().unwrap();
    make(root.path(), "one").revoke(&grant).unwrap();
    files.check_revocations();
    assert!(files.access(&removed).is_err());
    assert_eq!(files.access(&kept).unwrap().read(2).unwrap(), b"ok");
    assert_eq!(files.access(&id).unwrap().read(2).unwrap(), b"ok");
    assert!(pending.selected(&path).is_ok());
}
