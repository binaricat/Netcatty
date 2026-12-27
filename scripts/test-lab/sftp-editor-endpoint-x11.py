"""Pin saved built-in editor tabs to authenticated servers across concurrent surfaces and reconnect."""

from contextlib import ExitStack
from pathlib import Path
import json, os, runpy, time, subprocess, sys, tempfile
from native_x11 import native_window, run_private
from sftp_editor_reconnect_checks import enable_verification, retry_fault

lab = Path(__file__).parent
ssh = runpy.run_path(str(lab / "remote-copy-x11.py"))
docker, openssh = ssh["docker"], ssh["openssh"]
name = "endpoint-proof.txt"
path = "/home/nctclone/" + name
primary = os.environ.get("NETCATTY_SFTP_PRIMARY_SURFACE", "sidebar")
fault = os.environ.get("NETCATTY_EDITOR_RECONNECT_CASE")


def exercise(binary, profile, reference=None):
    with ExitStack() as stack:
        hosts, containers, fingerprints = [], [], []
        for letter in "AB":
            c, port, _, password = stack.enter_context(openssh(log_sftp=True))
            containers.append(c)
            docker(
                "exec",
                c,
                "sh",
                "-eu",
                "-c",
                "rm /etc/ssh/ssh_host_*; ssh-keygen -A >/dev/null; kill -HUP $(cat /run/sshd.pid)",
            )
            fingerprints.append(
                docker(
                    "exec", c, "ssh-keygen", "-lf", "/etc/ssh/ssh_host_ed25519_key.pub"
                ).split()[1]
            )
            docker(
                "exec",
                "-i",
                "-u",
                "nctclone",
                c,
                "sh",
                "-c",
                'cat > "$1"; touch "$2"',
                "sh",
                path,
                "/home/nctclone/only-" + letter,
                input="ORIGINAL-" + letter,
            )
            hosts.append(
                dict(
                    id="owner-" + letter,
                    label=(
                        "Same name"
                        if os.environ.get("NETCATTY_EDITOR_SAME_LABEL")
                        else "Endpoint " + letter
                    ),
                    protocol="ssh",
                    hostname="127.0.0.1",
                    port=port,
                    username="nctclone",
                    authMethod="password",
                    password=password,
                    tags=[],
                )
            )
        assert len(set(fingerprints)) == 2
        print("Different SSH service fingerprints", fingerprints, flush=True)
        if reference:
            checkout, dist = (
                Path(argument).resolve(strict=True) for argument in reference
            )
            assets = profile / "renderer"
            assets.mkdir()
            for entry in dist.iterdir():
                (assets / entry.name).symlink_to(entry)
            if not (assets / "monaco").exists():
                (assets / "monaco").mkdir()
                (assets / "monaco/vs").symlink_to(
                    checkout / "node_modules/monaco-editor/min/vs"
                )
            subprocess.run(
                [
                    "dbus-run-session",
                    "--",
                    "xvfb-run",
                    "-a",
                    "-s",
                    "-screen 0 1440x1000x24",
                    "node",
                    str(lab / "session-window-reference.cjs"),
                    str(checkout),
                    str(assets),
                ],
                env={
                    **os.environ,
                    "NETCATTY_SFTP_SIDEBAR_SPEC": json.dumps(
                        dict(
                            mode="editor-endpoint",
                            hosts=[dict(h, autoOpenSftpPanel=True) for h in hosts],
                            containers=containers,
                            surface=primary,
                        )
                    ),
                },
                check=True,
            )
            return
        vault_hosts = [dict(host) for host in hosts]
        if fault == "credentials":
            vault_hosts[0].pop("password")
        (profile / "vault.json").write_text(
            json.dumps(
                dict(
                    schemaVersion=1,
                    payload=dict(hosts=vault_hosts, keys=[], snippets=[], syncedAt=0),
                )
            )
        )
        (profile / "settings.json").write_text(
            json.dumps(
                {
                    "settings": {
                        "fileAssociations": [
                            {"extension": "txt", "opener": "builtin-editor"}
                        ],
                        "sftpFollowTerminalCwd": False,
                        "terminalSettings": {"verifyHostKeys": fault != "reverify"},
                    }
                }
            )
        )
        with native_window(binary) as ui:

            def box(n):
                return n.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)

            def point(n):
                r = box(n)
                return r.x + r.width // 2, r.y + r.height // 2

            def document(text):
                return next(
                    (
                        n
                        for n in ui.elements()
                        if n.get_role_name() == "entry"
                        and n.get_text_iface()
                        and ui.atspi.Text.get_text(n, 0, -1) == text
                        and box(n).width > 0
                    ),
                    None,
                )

            def focus(text):
                r = box(ui.wait("editor text " + text, lambda: document(text)))
                ui.click(r.x + 20, r.y + 10)

            def trust_or(done):
                def check():
                    if done():
                        return True
                    if fault == "credentials" and ui.find(
                        "dialog", "SSH authentication"
                    ):
                        ui.type_text(hosts[0]["password"])
                        ui.key("Return")
                        ui.wait(
                            "initial SFTP credential response accepted",
                            lambda: ui.find("dialog", "SSH authentication") is None,
                        )
                        return False
                    for n in ui.elements():
                        if n.get_role_name() == "button" and n.get_name() in (
                            "Add and continue",
                            "Add and Continue",
                            "Save & Connect",
                            "Trust & Continue",
                            "Save",
                        ):
                            print("Accept known fixture host", n.get_name(), flush=True)
                            ui.click(*point(n))
                            return False
                    if (once := ui.find("button", "Continue")) and ui.find(
                        "button", "Show logs"
                    ):
                        r = box(once)
                        ui.click(r.x + r.width + 32, r.y + r.height // 2)
                        print("Persisted terminal host key", flush=True)
                    return False

                try:
                    ui.wait("host authenticated and owner connected", check)
                except AssertionError:
                    print(
                        [
                            (n.get_role_name(), n.get_name())
                            for n in ui.elements()
                            if n.get_name()
                            and n.get_role_name()
                            in ("button", "alert", "label", "dialog")
                        ][:70],
                        flush=True,
                    )
                    raise

            def source(index, surface):
                label = hosts[index]["label"]
                unique = "only-" + "AB"[index]
                ui.key("ctrl+1")
                ui.control("button", label)
                if os.environ.get("NETCATTY_EDITOR_SAME_LABEL"):
                    cards = sorted(
                        (
                            n
                            for n in ui.elements()
                            if n.get_role_name() == "button" and n.get_name() == label
                        ),
                        key=lambda n: (box(n).y, box(n).x),
                    )
                    assert len(cards) == 2
                    card = cards[index]
                else:
                    card = ui.control("button", label)
                if surface == "sidebar":
                    x, y = point(card)
                    ui.xdo(
                        "mousemove",
                        "--window",
                        ui.window,
                        x,
                        y,
                        "click",
                        "--repeat",
                        2,
                        1,
                    )
                    trust_or(
                        lambda: bool(ui.find("toggle button", "Compose Bar"))
                        and bool(
                            docker(
                                "exec",
                                containers[index],
                                "sh",
                                "-c",
                                "test -f /tmp/remote-copy-sshd.log && sed -n '/Accepted password/p' /tmp/remote-copy-sshd.log",
                            )
                        )
                    )
                    x, y = point(ui.control("toggle button", "Compose Bar"))
                    ui.click(x - 52, y)
                else:
                    ui.open_menu(*point(card), "Open SFTP")
                    ui.click_control("menu item", "Open SFTP")
                trust_or(lambda: ui.find(None, unique))
                entry = ui.wait(
                    "this owner's visible file listing",
                    lambda: next(
                        (
                            n
                            for n in ui.elements()
                            if n.get_name() == name
                            and n.get_role_name() in ("list item", "tree item")
                        ),
                        None,
                    ),
                )
                ui.open_menu(*point(entry), "Open")
                ui.click_control("menu item", "Open")
                ui.wait(
                    "dialog loaded " + label,
                    lambda: document("ORIGINAL-" + "AB"[index]),
                )
                ui.click_control("button", "Maximize")
                ui.control("page tab", name)
                focus("ORIGINAL-" + "AB"[index])
                ui.key("ctrl+a")
                ui.type_text("DRAFT-" + "AB"[index])
                ui.wait(
                    "promoted draft " + label, lambda: document("DRAFT-" + "AB"[index])
                )
                if os.environ.get("NETCATTY_EDITOR_MEASURE_SAVE"):
                    save_button = box(ui.control("button", "Save to Remote"))
                    assert save_button.height == 24, save_button.height
                    print(
                        f"Save button {surface} {save_button.width}×{save_button.height} px",
                        flush=True,
                    )
                print(label, "promoted", surface, flush=True)

            source(0, primary)
            source(1, {"sidebar": "dual", "dual": "sidebar"}[primary])

            def read(c):
                return docker("exec", c, "cat", path)

            if os.environ.get("NETCATTY_EDITOR_MEASURE_SAVE"):
                ui.click_control("button", "Save to Remote")
            else:
                ui.key("ctrl+s")
            ui.wait(
                "B saved while A remains pending",
                lambda: read(containers[1]) == "DRAFT-B",
            )
            assert read(containers[0]) == "ORIGINAL-A"

            def attempted(container):
                return docker(
                    "exec", container, "cat", "/tmp/remote-copy-sshd.log"
                ).count("Connection from ")

            b_before = attempted(containers[1])
            edited_endpoint = bool(os.environ.get("NETCATTY_EDITOR_CHANGED_ENDPOINT"))
            if edited_endpoint:
                ui.key("ctrl+1")
                ui.open_menu(*point(ui.control("button", hosts[0]["label"])), "Edit")
                ui.click_control("menu item", "Edit")
                field = ui.wait(
                    "the current A port in the saved form",
                    lambda: document(str(hosts[0]["port"])),
                )
                r = box(field)
                ui.click(r.x + r.width // 2, r.y + r.height // 2)
                ui.key("ctrl+a")
                ui.type_text(str(hosts[1]["port"]))
                if ui.find("button", "Save"):
                    ui.click_control("button", "Save")
                else:
                    ui.click(965, 770)
                ui.wait(
                    "Vault A same ID saved with B port",
                    lambda: next(
                        h
                        for h in json.loads((profile / "vault.json").read_text())[
                            "payload"
                        ]["hosts"]
                        if h["id"] == hosts[0]["id"]
                    )["port"]
                    == hosts[1]["port"],
                )
                print(
                    "Edited Vault A port via its actual form to B:",
                    hosts[0]["port"],
                    hosts[1]["port"],
                    flush=True,
                )

            def promoted_tabs():
                return sorted(
                    (
                        n
                        for n in ui.elements()
                        if n.get_role_name() == "page tab" and n.get_name() == name
                    ),
                    key=lambda n: box(n).x,
                )

            tabs = ui.wait(
                "both promoted tabs after Vault dismissal",
                lambda: tabs if len(tabs := promoted_tabs()) == 2 else None,
            )
            for n in tabs:
                ui.click(*point(n))
                time.sleep(0.18)
                if document("DRAFT-A"):
                    break
            focus("DRAFT-A")
            c = containers[0]
            pids = docker("exec", c, "ps", "-C", "sftp-server", "-o", "pid=").split()
            assert pids, pids
            login_count = lambda: docker(
                "exec", c, "cat", "/tmp/remote-copy-sshd.log"
            ).count("Accepted password")
            previous_logins = login_count()
            known = json.loads((profile / "vault.json").read_text())["payload"].get(
                "knownHosts", []
            )
            print(
                "Pinned host keys",
                [(entry["port"], entry["fingerprint"]) for entry in known],
                flush=True,
            )
            if fault == "reverify":
                assert not known
                enable_verification(ui, profile / "settings.json")
                focus("DRAFT-A")
            for j, h in enumerate(hosts if fault != "reverify" else []):
                stored = next(
                    entry["fingerprint"]
                    for entry in known
                    if entry["port"] == h["port"]
                )
                assert stored.removeprefix("SHA256:") == fingerprints[j].removeprefix(
                    "SHA256:"
                ), (known, fingerprints)
            if os.environ.get("NETCATTY_SFTP_DROP") == "tcp":
                live = [
                    line.split()[1]
                    for line in docker(
                        "exec", c, "ps", "-u", "nctclone", "-o", "comm=,pid="
                    ).splitlines()
                    if line.split()[0] in ("sshd", "sshd-session", "sshd-auth")
                ]
                assert live
                print("Disconnect active authenticated SSH worker", live, flush=True)
                docker("exec", c, "kill", "-TERM", *live)
            else:
                docker("exec", c, "kill", "-TERM", *pids)
            ui.key("ctrl+s")

            def save_error():
                notes = [
                    n.get_name()
                    for n in ui.elements()
                    if n.get_role_name() in ("alert", "status bar")
                ]
                return next(
                    (
                        note
                        for note in notes
                        if note
                        and not any(
                            ok in note for ok in ("Saved successfully", "Showing ")
                        )
                    ),
                    None,
                )

            try:
                result = ui.wait(
                    "A file or explicit error after channel/transport loss",
                    lambda: save_error() or (read(c) == "DRAFT-A"),
                )
                print("Original editor first save result", result, flush=True)
            except AssertionError:
                print(
                    [
                        (n.get_role_name(), n.get_name())
                        for n in ui.elements()
                        if n.get_name()
                    ][:90],
                    flush=True,
                )
                print("remote writes", read(c), read(containers[1]), flush=True)
                raise
            if read(c) != "DRAFT-A":
                assert document("DRAFT-A") and read(containers[1]) == "DRAFT-B"
                print(
                    "A draft retained after actual channel failure, B unchanged",
                    flush=True,
                )
                if os.environ.get("NETCATTY_EDITOR_AFTER_AUTH"):
                    ui.wait(
                        "authenticated TCP restored while old editor stays selected",
                        lambda: login_count() > previous_logins,
                    )
                    print(
                        "A SSH reauthenticated in background",
                        previous_logins,
                        login_count(),
                        flush=True,
                    )
                if os.environ.get("NETCATTY_EDITOR_REFRESH") and primary == "sidebar":
                    ui.click(*point(ui.control("page tab", hosts[0]["label"])))

                    def fresh():
                        return set(
                            docker(
                                "exec",
                                c,
                                "sh",
                                "-c",
                                "ps -C sftp-server -o pid= || true",
                            ).split()
                        ) - set(pids)

                    def authenticated_again():
                        return login_count() > previous_logins

                    if not authenticated_again():
                        tab = ui.control("page tab", hosts[0]["label"])
                        ui.open_menu(*point(tab), "Reconnect")
                        ui.click_control("menu item", "Reconnect")
                        if confirm := ui.find("button", "Reconnect"):
                            ui.click(*point(confirm))
                    ui.wait(
                        "same pinned destination reauthenticated SSH transport",
                        authenticated_again,
                    )
                    ui.wait(
                        "reconnected source listing is attached to new worker", fresh
                    )
                    for tab in sorted(
                        (
                            n
                            for n in ui.elements()
                            if n.get_role_name() == "page tab" and n.get_name() == name
                        ),
                        key=lambda n: box(n).x,
                    ):
                        ui.click(*point(tab))
                        time.sleep(0.18)
                        if document("DRAFT-A"):
                            break
                    focus("DRAFT-A")
                closed = retry_fault(
                    ui,
                    fault,
                    docker,
                    hosts,
                    fingerprints,
                    containers,
                    read,
                    document,
                    focus,
                    profile / "settings.json",
                )
                if closed:
                    assert attempted(containers[1]) == b_before
                    return
                if read(c) != "DRAFT-A":
                    ui.key("ctrl+s")
                if edited_endpoint:
                    changed = ui.wait(
                        "explicit modified endpoint refusal or original A disk written",
                        lambda: next(
                            (
                                n.get_name()
                                for n in ui.elements()
                                if n.get_role_name() in ("alert", "status bar")
                                and "changed while editing" in n.get_name()
                            ),
                            None,
                        )
                        or (read(c) == "DRAFT-A"),
                    )
                    print(
                        "Modified Vault endpoint old editor result:",
                        changed,
                        flush=True,
                    )
                    if changed is not True:
                        assert (
                            document("DRAFT-A")
                            and read(c) == "ORIGINAL-A"
                            and read(containers[1]) == "DRAFT-B"
                        )
                        assert attempted(containers[1]) == b_before, (
                            "old A attempted a fresh connection to B"
                        )
                        assert (
                            os.environ.get("NETCATTY_EDITOR_EXPECT_OLD_REFUSAL") == "1"
                        ), changed
                        print(
                            "Refusal kept A's draft and both physical server files; no new TCP to B",
                            flush=True,
                        )
                        return
            ui.wait(
                "A's same draft saved to reauthenticated/reopened A",
                lambda: read(c) == "DRAFT-A",
            )
            assert read(containers[1]) == "DRAFT-B"
            assert attempted(containers[1]) == b_before, (
                "old A attempted a fresh connection to B"
            )
            later = docker("exec", c, "ps", "-C", "sftp-server", "-o", "pid=").split()
            assert later and set(later).isdisjoint(pids), (later, pids)
            for c in containers:
                print(
                    "Owner verified writes",
                    docker(
                        "exec",
                        c,
                        "sh",
                        "-c",
                        "sed -n '/endpoint-proof.txt.*written [1-9]/p' /tmp/netcatty-sftp-requests.log",
                    ),
                    flush=True,
                )
            print(
                primary,
                "two owners with same path; B then A exact bytes, original worker",
                pids,
                "replaced by",
                later,
                flush=True,
            )


if __name__ == "__main__":
    if len(sys.argv) == 4 and sys.argv[1] == "--reference":
        with tempfile.TemporaryDirectory(prefix="sftp-editor-endpoint-") as tmp:
            exercise(None, Path(tmp), sys.argv[2:])
    else:
        run_private(exercise, __doc__)
