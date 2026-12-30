"""Verify SQLite files across fresh GPUI processes with an independent reader."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import time
import json
import os
from pathlib import Path
import shutil
import sqlite3
import subprocess
import sys
import tempfile


def run(packages, phase):
    print("SQLite phase", phase, flush=True)
    result = subprocess.run(
        [os.environ["NETCATTY_TEST_BINARY"], "--ignored", "--exact",
         "shell::plugin_settings_tests::source_live::cold_drafts::sqlite_file::original_sqlite_file",
         "--nocapture", "--test-threads=1"],
        env=dict(os.environ, NETCATTY_SOURCE_PACKAGES=str(packages), NETCATTY_SQLITE_PHASE=phase,
                 NETCATTY_SQLITE_PYTHON=sys.executable),
        stdout=subprocess.PIPE, text=True, timeout=120,
    )
    print(result.stdout, flush=True)
    result.check_returncode()
    if "test result: ok. 1 passed;" not in result.stdout:
        raise RuntimeError("missing SQLite file test")


def check(path, expected, *, standalone=False):
    # A standalone WAL-mode export has no sidecars. Some SQLite builds need
    # write access to create them even for a read-only query. First inspect
    # the closed copy without sidecars, then open normally and recheck it.
    options = "?mode=ro"
    if standalone:
        assert not any(Path(str(path) + suffix).exists() for suffix in ("-wal", "-shm", "-journal"))
        options += "&immutable=1"
    db = sqlite3.connect(path.as_uri() + options, uri=True)
    try:
        assert db.execute("PRAGMA integrity_check").fetchall() == [("ok",)]
        assert db.execute("SELECT id,title,length(payload) FROM fixture").fetchall() == [
            (1, expected, 270000)
        ]
    finally:
        db.close()


def check_binding(base, expected):
    record, = (base / "profile").rglob("file_bindings.json")
    entries = json.loads(record.read_text())["entries"]
    assert list(entries.values()) == [str(expected)], "unexpected retained file grants"


def journal_scenario(packages, rollback=False):
    shutil.copyfile(Path(os.environ["NETCATTY_SOURCE_PACKAGES"]) / "database.ncpkg",
                    packages / "database.ncpkg")
    base = packages / "sqlite-file"
    base.mkdir()
    original = base / "sample.sqlite"
    journal = base / ("sample.sqlite-journal" if rollback else "sample.sqlite-wal")
    db = sqlite3.connect(original)
    try:
        mode = "delete" if rollback else "wal"
        assert db.execute("PRAGMA journal_mode=" + mode).fetchone() == (mode,)
        db.execute("PRAGMA wal_autocheckpoint=0")
        db.executescript("""
            CREATE TABLE fixture(id INTEGER PRIMARY KEY, title TEXT, payload BLOB);
            INSERT INTO fixture VALUES(1, 'old-main', zeroblob(270000));
        """)
        if rollback:
            # Force dirty pages into the main file before rollback. Reading
            # that file as a snapshot would expose an uncommitted row.
            with db:
                db.execute("UPDATE fixture SET title='checkpointed'")
            db.executescript("CREATE TABLE spill(x BLOB); PRAGMA cache_size=4; PRAGMA cache_spill=4;")
            db.execute("UPDATE fixture SET title='uncommitted!'")
            for _ in range(20):
                db.execute("INSERT INTO spill VALUES(zeroblob(50000))")
            assert db.in_transaction and b"uncommitted!" in original.read_bytes()
        else:
            db.execute("PRAGMA wal_checkpoint(TRUNCATE)")
            with db:
                db.execute("UPDATE fixture SET title='checkpointed'")
            check(original, "checkpointed")
        assert journal.stat().st_size > 0
        with ThreadPoolExecutor(max_workers=1) as pool:
            test = pool.submit(run, packages, "rollback" if rollback else "wal")
            for marker in ("checkpoint", "commit"):
                deadline = time.monotonic() + 40
                while not (base / marker).exists():
                    if test.done():
                        test.result()
                        raise RuntimeError("missing journal test step " + marker)
                    if time.monotonic() > deadline:
                        raise TimeoutError(marker)
                    time.sleep(0.02)
                if marker == "checkpoint":
                    if rollback:
                        db.rollback()
                        # Keep the second write in cache so only the journal,
                        # not the main file revision, can reveal the writer.
                        db.execute("PRAGMA cache_spill=OFF")
                        assert not journal.exists()
                        check(original, "checkpointed")
                    else:
                        assert db.execute("PRAGMA wal_checkpoint(TRUNCATE)").fetchone()[0] == 0
                        assert journal.stat().st_size == 0
                else:
                    previous = original.read_bytes()
                    db.execute("UPDATE fixture SET title='external-row'")
                    if not rollback:
                        db.commit()
                    assert journal.stat().st_size > 0 and original.read_bytes() == previous
                    pending = journal.read_bytes()
                (base / (marker + ".ready")).touch()
            test.result()
        assert original.read_bytes() == previous and journal.read_bytes() == pending
        db.commit()
        check(original, "external-row")
        copy = base / "copy.sqlite"
        snapshot = copy.read_bytes()
        check(copy, "plugin-work", standalone=True)
        reader = sqlite3.connect(copy.as_uri() + "?mode=rw", uri=True)
        try:
            reader.execute("PRAGMA query_only=ON")
            assert reader.execute("SELECT title FROM fixture").fetchall() == [("plugin-work",)]
            check(copy, "plugin-work")
        finally:
            reader.close()
        assert copy.read_bytes() == snapshot
    finally:
        db.close()
    check(original, "external-row")
    print("Verified", mode, "commit before and after writer close, and separate plugin copy")


def exercise(packages, check_release, conflict=False, revoke=False, picker_revoke=False, pending=None, quick_failure=False, replace_package=None, transaction=False, save_race=False, disconnect=False):
    shutil.copyfile(Path(os.environ["NETCATTY_SOURCE_PACKAGES"]) / "database.ncpkg",
                    packages / "database.ncpkg")
    base = packages / "sqlite-file"
    base.mkdir()
    original, copy = base / "sample.sqlite", base / "copy.sqlite"
    db = sqlite3.connect(original)
    with db:
        db.execute("CREATE TABLE fixture(id INTEGER PRIMARY KEY, title TEXT, payload BLOB)")
        db.execute("INSERT INTO fixture VALUES(1, 'initial-value', zeroblob(270000))")
    db.close()
    if disconnect:
        run(packages, "disconnect")
        check(original, "first-write")
        check_binding(base, original)
        print("Verified saved edit survives discard and reconnect, original grant retained")
        return
    if save_race:
        run(packages, "save-race")
        check(original, "initial-value")
        check(base / "snapshot.sqlite", "first-write")
        check(copy, "newer-edit")
        check_binding(base, copy)
        print("Verified original, saved snapshot, subsequent edit and current file grant")
        return
    if transaction:
        run(packages, "transaction")
        check(original, "pending-tx")
        print("Independent SQLite reader verified explicit commit")
        return
    if quick_failure:
        run(packages, "quick-failure")
        check(original, "retry-ok")
        check_binding(base, original)
        return
    if pending:
        (base / "test-revocation").touch()
        run(packages, pending)
        check(original, "initial-value")
        assert not copy.exists()
        if pending.endswith("-save"):
            check(base / "recovered.sqlite", "pending-edit")
            check_binding(base, base / "recovered.sqlite")
        else:
            check_binding(base, original)
        return
    if picker_revoke:
        (base / "test-revocation").touch()
        run(packages, "picker-revoke")
        check(original, "initial-value")
        check(base / "recovered.sqlite", "pending-edit")
        check_binding(base, base / "recovered.sqlite")
        print("First picker grant expired and explicit Save As survived revocation")
        return
    if conflict:
        run(packages, "conflict")
        check(original, "outside-write")
        check(copy, "first-write")
        print("Independent readback confirmed both commits and database integrity", flush=True)
        return
    run(packages, "save")
    check(original, "first-write")
    check(copy, "copy-only")
    if revoke:
        (base / "test-revocation").touch()
        run(packages, "revoke")
        check(original, "first-write")
        check(copy, "copy-only")
        check(base / "recovered.sqlite", "pending-edit")
        check_binding(base, base / "recovered.sqlite")
        print("Revocation stopped stale writes, only the explicitly selected copy is bound")
        return
    storage = base / "profile/plugins/data/com.binaricat.netcatty-database/storage.json"
    raw = storage.read_text()
    conn, = json.loads(json.loads(raw)["netcatty.database.connections.v1"])
    assert conn["sqliteMode"] == "file" and conn["sqliteFileName"] == "copy.sqlite"
    assert conn["sqliteFileBindingToken"].startswith("fb_")
    assert "sqliteFileHandleId" not in conn and str(base) not in raw
    # Exercise both directions with a binding issued by the preceding package.
    phases = ("forward", "rollback", "forward") if replace_package is not None else ()
    for phase in phases:
        replace_package(phase)
        assert storage.read_text() == raw
        run(packages, "upgrade-relink")
        check_binding(base, copy)
        check(copy, "copy-only")
        previous = conn
        raw = storage.read_text()
        conn, = json.loads(json.loads(raw)["netcatty.database.connections.v1"])
        assert conn["id"] == previous["id"]
        assert conn["sqliteFileBindingToken"] != previous["sqliteFileBindingToken"]
        assert conn["sqliteFileBindingToken"].startswith("fb_")
        assert conn["sqliteFileName"] == "copy.sqlite"
        assert "sqliteFileHandleId" not in conn and str(base) not in raw
    if check_release:
        check_binding(base, copy)
    db = sqlite3.connect(copy)
    with db:
        db.execute("UPDATE fixture SET title='outside-change'")
    db.close()
    if os.name == "posix":
        # The parent owns the writer lock while a second GPUI process
        # reads the catalog and tries to persist a refreshed connection.
        import fcntl
        with ThreadPoolExecutor(max_workers=1) as pool:
            with storage.with_name(".storage.lock").open("r+b") as writer:
                fcntl.flock(writer, fcntl.LOCK_EX | fcntl.LOCK_NB)
                test = pool.submit(run, packages, "snapshot")
                deadline = time.monotonic() + 40
                while not (base / "writer-busy").exists():
                    if test.done():
                        test.result()
                        raise RuntimeError("missing blocked connection write")
                    if time.monotonic() > deadline:
                        raise TimeoutError("blocked connection write")
                    time.sleep(0.02)
                assert storage.read_bytes() == raw.encode()
                check(copy, "outside-change")
            (base / "writer-released").touch()
            test.result()
        check(copy, "outside-change")
        restored, = json.loads(json.loads(storage.read_text())["netcatty.database.connections.v1"])
        assert restored["id"] == conn["id"]
        assert restored["sqliteFileBindingToken"] == conn["sqliteFileBindingToken"]
        assert "sqliteFileHandleId" not in restored
    run(packages, "restore")
    check(original, "first-write")
    check(copy, "outside-change")
    moved = copy.rename(base / "moved.sqlite")
    db = sqlite3.connect(moved)
    with db:
        db.execute("UPDATE fixture SET title='moved-value'")
    db.close()
    run(packages, "relink")
    updated, = json.loads(json.loads(storage.read_text())["netcatty.database.connections.v1"])
    assert updated["sqliteFileName"] == "moved.sqlite"
    assert updated["sqliteFileBindingToken"] != conn["sqliteFileBindingToken"]
    run(packages, "reopen")
    check(moved, "moved-value")
    check(original, "first-write")
    assert not copy.exists()
    if check_release:
        check_binding(base, moved)
        for phase in ("cancel", "duplicate", "edit", "verify"):
            print("Checking SQLite", phase, flush=True)
            run(packages, phase)
            expected = original if phase in ("edit", "verify") else moved
            check_binding(base, expected)
            raw = storage.read_text()
            saved, = json.loads(json.loads(raw)["netcatty.database.connections.v1"])
            assert saved["id"] == updated["id"] and saved["sqliteMode"] == "file"
            assert saved["sqliteFileName"] == expected.name
            assert "sqliteFileHandleId" not in saved and str(base) not in raw
            if phase == "edit":
                assert saved["sqliteFileBindingToken"] != updated["sqliteFileBindingToken"]
            else:
                assert saved["sqliteFileBindingToken"] == updated["sqliteFileBindingToken"]
            updated = saved
            check(original, "first-write")
            check(moved, "moved-value")

        def assert_unchanged():
            current, = json.loads(json.loads(storage.read_text())["netcatty.database.connections.v1"])
            assert current == updated
            check_binding(base, original)
            check(original, "first-write")
            check(moved, "moved-value")

        for phase in ("active", "late"):
            run(packages, phase)
            assert_unchanged()
        # Fill only this temporary profile's registry. Existing grants still work.
        record, = (base / "profile").rglob("file_bindings.json")
        before = record.read_bytes()
        full = json.loads(before)
        for i in range(127):
            full["entries"][f"{i:064x}"] = str(original)
        assert len(full["entries"]) == 128
        record.write_text(json.dumps(full))
        run(packages, "full")
        assert json.loads(record.read_text()) == full
        record.write_bytes(before)
        assert_unchanged()

        run(packages, "locked")
        check(original, "first-write")
        check(moved, "moved-value")
        check(base / "export.sqlite", "exported")
        check(base / "retry.sqlite", "exported")
        check_binding(base, base / "retry.sqlite")
        run(packages, "retry")
        check_binding(base, base / "retry.sqlite")
        check(original, "first-write")


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("SQLite verification requires enabled Python assertions")
    parser = argparse.ArgumentParser()
    parser.add_argument("--check-release", action="store_true")
    case = parser.add_mutually_exclusive_group()
    case.add_argument("--conflict-only", action="store_true")
    case.add_argument("--quick-failure-only", action="store_true")
    case.add_argument("--restore-only", action="store_true")
    case.add_argument("--rollback-only", action="store_true")
    case.add_argument("--wal-only", action="store_true")
    case.add_argument("--revoke-only", action="store_true")
    case.add_argument("--transaction-only", action="store_true")
    case.add_argument("--save-race-only", action="store_true")
    case.add_argument("--disconnect-only", action="store_true")
    args = parser.parse_args()
    if args.disconnect_only:
        with tempfile.TemporaryDirectory(prefix="sqlite-disconnect-") as tmp:
            exercise(Path(tmp).resolve(), args.check_release, disconnect=True)
        raise SystemExit(0)
    if args.save_race_only:
        with tempfile.TemporaryDirectory(prefix="sqlite-save-race-") as tmp:
            exercise(Path(tmp).resolve(), args.check_release, save_race=True)
        raise SystemExit(0)
    if args.transaction_only:
        with tempfile.TemporaryDirectory(prefix="sqlite-transaction-") as tmp:
            exercise(Path(tmp).resolve(), args.check_release, transaction=True)
        raise SystemExit(0)
    if args.quick_failure_only or (args.check_release and not any((
            args.restore_only, args.conflict_only, args.revoke_only, args.wal_only, args.rollback_only))):
        with tempfile.TemporaryDirectory(prefix="sqlite-quick-") as tmp:
            exercise(Path(tmp).resolve(), args.check_release, quick_failure=True)
        if args.quick_failure_only:
            raise SystemExit(0)
    if args.restore_only:
        with tempfile.TemporaryDirectory(prefix="sqlite-restore-") as tmp:
            exercise(Path(tmp).resolve(), args.check_release)
        raise SystemExit(0)
    if not (args.conflict_only or args.revoke_only or args.wal_only):
        with tempfile.TemporaryDirectory(prefix="sqlite-rollback-") as tmp:
            journal_scenario(Path(tmp).resolve(), rollback=True)
    if args.rollback_only:
        raise SystemExit(0)
    if not (args.conflict_only or args.wal_only):
        for pending in ("pending-open", "pending-save", "idle-open", "idle-save"):
            with tempfile.TemporaryDirectory(prefix="sqlite-pending-") as tmp:
                exercise(Path(tmp).resolve(), args.check_release, pending=pending)
        with tempfile.TemporaryDirectory(prefix="sqlite-picker-revoke-") as tmp:
            exercise(Path(tmp).resolve(), args.check_release, picker_revoke=True)
        with tempfile.TemporaryDirectory(prefix="sqlite-revoke-") as tmp:
            exercise(Path(tmp).resolve(), args.check_release, revoke=True)
    if args.revoke_only:
        raise SystemExit(0)
    if not args.conflict_only:
        with tempfile.TemporaryDirectory(prefix="sqlite-wal-") as tmp:
            journal_scenario(Path(tmp).resolve())
    if args.wal_only:
        raise SystemExit(0)
    with tempfile.TemporaryDirectory(prefix="sqlite-conflict-") as tmp:
        exercise(Path(tmp).resolve(), args.check_release, conflict=True)
    if args.conflict_only:
        raise SystemExit(0)
    with tempfile.TemporaryDirectory(prefix="sqlite-gpui-") as tmp:
        exercise(Path(tmp).resolve(), args.check_release)
