"""Check independent external applications, their edits, and per-open ownership."""

import json
import os
import runpy
from pathlib import Path
import time


def run_case(
    mode,
    ui,
    item,
    close_owner,
    workers,
    remote,
    docker,
    container,
    profile,
    opener,
    other_owner,
):
    if mode == "external-close-pending":
        item("pending-open.txt", "Open")
        held = ui.wait(
            "external read held before launch", lambda: remote("/tmp/stalled-transfer")
        )
        assert not list(profile.glob("started-*.json"))
        close_owner()
        docker(
            "exec",
            container,
            "sh",
            "-c",
            'kill -CONT "$1" 2>/dev/null || true',
            "sh",
            held,
        )
        ui.wait("pending worker released", lambda: not workers())
        root = Path(os.environ["XDG_CACHE_HOME"]) / "netcatty-gpui/temp"
        ui.wait(
            "unregistered pending external temp cleaned",
            lambda: not list(root.glob("*pending-open.txt")),
        )
        time.sleep(0.4)
        assert not list(profile.glob("started-*.json"))
        print("closed pending open left no external app or temporary file", flush=True)
        return
    if mode in (
        "external-opens",
        "external-failure",
        "external-same-save",
        "external-publish-failure",
        "external-save-permission",
        "external-save-target-change",
        "external-cross-source",
    ):

        def receipts():
            return [
                json.loads(p.read_text())
                for p in sorted(
                    profile.glob("started-*.json"), key=lambda p: p.stat().st_mtime_ns
                )
            ]

        def write_from(record, text, remote_path):
            (profile / f"write-{record['pid']}").write_text(text)
            ui.wait(
                "external program saved " + text,
                lambda: remote("/home/nctclone/" + remote_path) == text,
            )

        if mode == "external-opens" and os.environ.get("NETCATTY_SFTP_TEMP_NAME"):
            source_name = "report:notes?.txt"
            item(source_name, "Open")
            record = ui.wait("external program received the temporary copy", lambda: next(iter(receipts()), None))
            path = Path(record["path"])
            assert record["bytes"] == "ordered\n" and path.read_text() == record["bytes"]
            assert path.name.endswith("report_notes_.txt"), path.name
            assert path.parent.resolve() == (Path(os.environ["XDG_CACHE_HOME"]) / "netcatty-gpui/temp").resolve()
            write_from(record, "edited portable copy", source_name)
            print("External editor received portable filename and saved to the original remote name.", flush=True)
            return

        item("opens-probe.txt", "Open")
        if mode in (
            "external-publish-failure",
            "external-save-permission",
            "external-save-target-change",
        ):
            users = ui.wait(
                "open external app",
                lambda: receipts() if len(receipts()) == 1 else None,
            )
            runpy.run_path(
                str(Path(__file__).with_name("sftp-external-publish-failure.py"))
            )["verify"](
                profile,
                container,
                show_error=lambda: ui.wait(
                    "file sync error shown in the application",
                    lambda: any(
                        "Failed to sync file:" in node.get_name()
                        and (
                            mode != "external-save-target-change"
                            or "changed" in node.get_name().lower()
                        )
                        for node in ui.elements()
                    ),
                ),
                show_success=lambda: ui.wait(
                    "file sync success shown in the application",
                    lambda: any(
                        "File synced to remote: opens-probe.txt" in node.get_name()
                        for node in ui.elements()
                    ),
                ),
            )
        elif mode in ("external-same-save", "external-cross-source"):
            ui.wait("first external editor", lambda: len(receipts()) == 1)
            if mode == "external-cross-source":
                other_owner()
            item("opens-probe.txt", "Open")
            users = ui.wait(
                "second independent editor",
                lambda: receipts() if len(receipts()) == 2 else None,
            )
            runpy.run_path(str(Path(__file__).with_name("sftp-external-same-save.py")))[
                "verify"
            ](profile, container)
            if mode == "external-cross-source":
                rejected = ui.wait(
                    "destination change visible after competing publications",
                    lambda: next(
                        (
                            n.get_name()
                            for n in ui.elements()
                            if "Failed to sync file:" in n.get_name()
                            and "changed" in n.get_name().lower()
                        ),
                        None,
                    ),
                )
                print(
                    "Native overlap error shown by the terminal window:",
                    rejected,
                    flush=True,
                )
        elif mode == "external-opens":
            held = ui.wait(
                "first real file read", lambda: remote("/tmp/stalled-transfer")
            )
            assert not receipts()
            item("opens-probe.txt", "Open")
            docker("exec", container, "kill", "-CONT", held)
            users = ui.wait(
                "two external programs",
                lambda: receipts() if len(receipts()) == 2 else None,
            )
            print("overlapped opens", users, flush=True)
            assert all(r["bytes"] == "one\n" for r in users)
            item("other-open.txt", "Open")
            users = ui.wait(
                "third open on another file",
                lambda: receipts() if len(receipts()) == 3 else None,
            )
            assert users[2]["bytes"] == "other\n"
            write_from(users[2], "independent", "other-open.txt")
            write_from(users[0], "first-written", "opens-probe.txt")
            write_from(users[1], "second-written", "opens-probe.txt")
        else:
            first = ui.wait("original app opened", lambda: next(iter(receipts()), None))
            keep = Path(first["path"])
            before = {
                p for p in keep.parent.iterdir() if p.name.endswith("opens-probe.txt")
            }
            executable = Path(opener)
            disabled = executable.with_suffix(".held")
            executable.rename(disabled)
            item("opens-probe.txt", "Open")
            error = ui.wait(
                "failed external launch feedback",
                lambda: next(
                    (
                        e.get_name()
                        for e in ui.elements()
                        if "No such file" in e.get_name()
                    ),
                    None,
                ),
            )
            assert len(receipts()) == 1 and keep.read_text() == "one\n"
            assert {
                p for p in keep.parent.iterdir() if p.name.endswith("opens-probe.txt")
            } == before
            write_from(first, "original-after-failure", "opens-probe.txt")
            disabled.rename(executable)
            item("opens-probe.txt", "Open")
            users = ui.wait(
                "opened successfully after failure",
                lambda: receipts() if len(receipts()) == 2 else None,
            )
            assert users[1]["bytes"] == "original-after-failure"
            write_from(users[1], "recovered-write", "opens-probe.txt")
            print(
                "failed launch retained original editor and recovered",
                error,
                flush=True,
            )
        documents = [Path(r["path"]) for r in users]
        print("retained external paths", documents, flush=True)
        assert len(set(documents)) == len(documents)
        close_owner()
        ui.wait(
            "all owned temps removed", lambda: all(not p.exists() for p in documents)
        )
        return
