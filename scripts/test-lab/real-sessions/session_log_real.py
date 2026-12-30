"""QIS-21 real-session harness: drive the GPUI window against local sshd, telnetd, socat serial, mosh and ET.

Usage (repo root): Q_PROTO=ssh|telnet|serial|mosh|et Q_MODE=auto|manual Q_FMT=txt|raw
  python3 ~/.capy/work/qis21/harness/qis21_session.py target/debug/netcatty-gpui
"""
import json
import os
from pathlib import Path
import re
import runpy
import shutil
import subprocess
import sys
import time

ROOT = Path(os.environ.get("Q_ROOT") or os.path.expanduser("~/.capy/work/qis21"))
REPO = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(REPO / "scripts/test-lab"))
from native_x11 import native_window, run_private  # noqa: E402

KEYS = ROOT / "keys"
SERIAL_A = str(ROOT / "serial" / "ttyA")
PW = (KEYS / "nctlab.password").read_text().strip()
KEY = str(KEYS / "id_ed25519")
desktop = runpy.run_path(str(REPO / "scripts/test-lab/note-export-x11.py"))
gtk = runpy.run_path(str(REPO / "scripts/test-lab/note-export-chooser.py"))

PROTO = os.environ.get("Q_PROTO", "ssh")
MODE = os.environ.get("Q_MODE", "auto")
FMT = os.environ.get("Q_FMT", "txt")
EXT = "log" if FMT == "raw" else FMT
LABEL = f"QIS21 {PROTO} {MODE} {FMT}"
PROMPT = b"bash-5.2#" if PROTO == "local" else b"@ubuntu-lenovo:"
SCENARIO = os.environ.get("Q_SCENARIO", "basic")
SCENARIOS = ("basic", "replace-decline", "replace-accept", "app-overwrite", "app-overwrite-cancel", "close")
assert SCENARIO in SCENARIOS, SCENARIO


def host_for():
    host = {"id": "qis21-" + PROTO, "label": LABEL, "os": "linux", "tags": []}
    if PROTO == "ssh":
        host.update(hostname=os.environ.get("Q_SSH_HOST", "127.0.0.1"), protocol="ssh", port=2222, username="nctlab",
                    authMethod="password", password=PW, charset="UTF-8")
    elif PROTO == "mosh":
        host.update(hostname="127.0.0.1", protocol="mosh", port=2222, username="nctlab",
                    authMethod="password", password=PW, moshEnabled=True)
    elif PROTO == "et":
        host.update(hostname="127.0.0.1", protocol="et", port=2222, etPort=2022, etEnabled=True,
                    username="nctlab", authMethod="key", identityFilePaths=[KEY])
    elif PROTO == "telnet":
        host.update(hostname="127.0.0.1", protocol="telnet", telnetPort=2323, telnetEnabled=True,
                    charset="UTF-8")
    elif PROTO == "local":
        host.update(hostname="localhost", protocol="local", localShell="/bin/bash",
                    localShellArgs=["--noprofile", "--norc"], localStartDir=str(ROOT))
    elif PROTO == "serial":
        host.update(hostname="serial", protocol="serial",
                    serialConfig={"path": SERIAL_A, "baudRate": 115200}, charset="UTF-8")
    else:
        raise SystemExit("unknown protocol " + PROTO)
    return host


def choose_path(ui, suggested, destination, decision):
    title = "Save File"
    window = ui.wait("real GTK save dialog", lambda: desktop["picker_id"](title))
    ui.xdo("windowfocus", "--sync", window)
    subprocess.run(["/usr/bin/python3", str(REPO / "scripts/test-lab/note-export-chooser.py"), title, suggested,
                    str(destination), decision], check=True, timeout=60)
    ui.wait("save dialog closed", lambda: not desktop["picker_id"](title))
    ui.xdo("windowfocus", "--sync", ui.window)


def save_dialog(ui, suggested, destination, decision):
    choose_path(ui, suggested, destination, decision)
    if decision != "decline":
        ui.wait("written " + destination.name, lambda: destination.is_file() and destination.read_bytes() != b"KEEP")


def finish_window(ui):
    ui.request_close()
    rc = ui.process.wait(timeout=20)
    assert rc == 0, rc
    print("window closed, exit", rc, flush=True)


def reset_serial_line():
    fd = os.open(str(ROOT / "serial" / "ttyA"), os.O_RDWR | os.O_NOCTTY)
    try:
        os.write(fd, b"exit\r")
        time.sleep(1.5)
    finally:
        os.close(fd)


def exercise(binary, profile):
    if PROTO == "serial":
        reset_serial_line()
    out = profile / "auto logs"
    manual_dir = profile / "manual logs"
    out.mkdir()
    manual_dir.mkdir()
    (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
        "hosts": [host_for()], "keys": [], "snippets": [], "syncedAt": 0}}))
    (profile / "settings.json").write_text(json.dumps({"settings": {
        "systemPrefs": {"sessionLogsEnabled": MODE == "auto", "sessionLogsDir": str(out),
                        "sessionLogsFormat": FMT, "sessionLogsTimestamps": False, "closeToTray": False},
        "terminalSettings": {"verifyHostKeys": False},
    }}))
    planned = manual_dir / f"manual session.{EXT}"

    def reads(path):
        return path.read_bytes() if path.is_file() else b""

    def auto_files():
        return sorted(p for p in out.rglob("*." + EXT))

    def log_bytes():
        if MODE == "manual":
            return reads(planned)
        return b"".join(reads(p) for p in auto_files())

    try:
        run_session(binary, profile, out, manual_dir, planned, reads, auto_files, log_bytes)
    finally:
        evidence = Path(os.environ.get("Q_EVIDENCE", str(ROOT / "evidence")))
        evidence.mkdir(parents=True, exist_ok=True)
        dest = evidence / f"{PROTO}-{MODE}-{FMT}"
        shutil.rmtree(dest, ignore_errors=True)
        shutil.copytree(profile, dest)


def run_session(binary, profile, out, manual_dir, planned, reads, auto_files, log_bytes):
    with desktop["desktop_portal"](), native_window(binary) as ui:
        ui.control("frame", "Vaults")
        ui.key("ctrl+j")
        entry = ui.control("entry", "Search hosts, open tabs, ssh user@host:port, or commands...")
        ui.type_text(LABEL)
        ui.wait("saved host selected", lambda: ui.atspi.Text.get_text(entry, 0, -1) == LABEL)
        ui.key("Return")
        ui.control("frame", LABEL)
        print("connected tab", LABEL, flush=True)

        def suggested():
            picker = gtk["gtk_title"]("Save File")
            if picker:
                for node in gtk["nodes"](picker):
                    if node.get_text_iface() and gtk["showing"](node):
                        value = ui.atspi.Text.get_text(node, 0, -1)
                        if re.fullmatch(r".+_\d{4}-\d{2}-\d{2}T\d{2}-\d{2}-\d{2}\." + EXT, value):
                            return value

        if MODE == "manual":
            ui.wait("session log toggle enabled once connected", lambda: (node := ui.find("toggle button", "Start session log")) and node.get_state_set().contains(ui.atspi.StateType.ENABLED))
            if SCENARIO != "basic" and SCENARIO != "close":
                planned.write_bytes(b"KEEP")
            ui.click_control("toggle button", "Start session log")
            source = ui.wait("real save chooser names the log", suggested)
            if SCENARIO == "replace-decline":
                choose_path(ui, source, planned, "decline")
                assert planned.read_bytes() == b"KEEP", planned.read_bytes()
                ui.control("toggle button", "Start session log")
                print("RESULT replace-decline: KEEP kept, toggle still Start session log", flush=True)
                return finish_window(ui)
            if SCENARIO in ("app-overwrite", "app-overwrite-cancel"):
                choose_path(ui, source, manual_dir / "manual session", "save")
                label = "Overwrite" if SCENARIO == "app-overwrite" else "Cancel"
                button = ui.wait("GPUI overwrite prompt button " + label, lambda: ui.find("push button", label))
                print("prompt button found:", label, flush=True)
                button.get_action_iface().do_action(0)
                if SCENARIO == "app-overwrite-cancel":
                    ui.wait("prompt dismissed", lambda: ui.find("push button", label) is None)
                    assert planned.read_bytes() == b"KEEP", planned.read_bytes()
                    ui.control("toggle button", "Start session log")
                    print("RESULT app-overwrite-cancel: KEEP kept, toggle still Start session log", flush=True)
                    return finish_window(ui)
                ui.wait("overwritten by the new log", lambda: planned.is_file() and planned.read_bytes() != b"KEEP")
            else:
                save_dialog(ui, source, planned, "accept" if SCENARIO == "replace-accept" else "save")
            ui.control("toggle button", "Stop session log")
            if SCENARIO in ("replace-accept", "app-overwrite"):
                print("RESULT", SCENARIO, "toggle Stop, file replaced:", planned.read_bytes() != b"KEEP", flush=True)
            print("manual log accepted at", planned, flush=True)

        def count(token):
            return log_bytes().count(token)

        def nudge_login_prompt(expect, baseline):
            for _ in range(8):
                if count(expect) > baseline:
                    return
                ui.click(650, 390)
                ui.key("Return")
                time.sleep(1.2)
            ui.wait("new login prompt " + expect.decode(), lambda: count(expect) > baseline)

        def login():
            if PROTO in ("telnet", "serial"):
                base = count(b"login:")
                deadline = time.monotonic() + 5
                while count(b"login:") <= base and time.monotonic() < deadline:
                    time.sleep(.2)
                if count(b"login:") <= base and PROTO == "serial":
                    nudge_login_prompt(b"login:", base)
                echo_base = count(b"nctlab")
                pw_base = count(b"Password:")
                ui.click(650, 390)
                ui.type_text("nctlab")
                ui.key("Return")
                ui.wait("username echoed by the remote login", lambda: count(b"nctlab") > echo_base)
                ui.wait("password prompt", lambda: count(b"Password:") > pw_base)
                ui.type_text(PW)
                ui.key("Return")
            shell_base = count(PROMPT)
            nudge_login_prompt(PROMPT, shell_base)

        def command(token, expected):
            ui.click(650, 390)
            ui.type_text(f"echo QIS21_$((40+2))_{token}")
            ui.key("Return")
            ui.wait("command output " + token, lambda: expected in log_bytes())

        login()
        print("logged in", PROTO, flush=True)
        command("A", b"QIS21_42_A")
        print("command A output observed", flush=True)

        if MODE == "auto":
            ui.click(650, 390)
            ui.type_text("exit")
            ui.key("Return")
            time.sleep(2)
            tab = ui.control("page tab", LABEL)
            bounds = tab.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            ui.open_menu(bounds.x + bounds.width / 2, bounds.y + bounds.height / 2, "Reconnect")
            ui.click_control("menu item", "Reconnect")
            print("reconnect requested", flush=True)
            login()
            command("B", b"QIS21_42_B")
            print("command B output after reconnect observed", flush=True)
            files = auto_files()
            print("auto files:", [str(p.relative_to(out)) for p in files], flush=True)
            assert any(b"QIS21_42_A" in reads(p) for p in files)
            assert any(b"QIS21_42_B" in reads(p) for p in files)
        else:
            if SCENARIO == "close":
                ui.request_close()
                rc = ui.process.wait(timeout=20)
                assert rc == 0, rc
                assert b"QIS21_42_A" in reads(planned), reads(planned)[:200]
                print("RESULT close: exit", rc, "manual file bytes", len(reads(planned)), "contains A", flush=True)
                return
            ui.click_control("toggle button", "Stop session log")
            ui.click(650, 390)
            ui.type_text("echo QIS21_$((40+2))_MANUAL_OFF")
            ui.key("Return")
            time.sleep(3)
            assert b"QIS21_42_MANUAL_OFF" not in reads(planned)
            assert b"QIS21_42_A" in reads(planned)

        print("DONE", PROTO, MODE, FMT, flush=True)
        ui.request_close()
        try:
            ui.process.wait(timeout=12)
        except Exception:
            pass
    print("bytes", {p.name: len(reads(p)) for p in auto_files()} if MODE == "auto" else len(reads(planned)), flush=True)

if __name__ == "__main__":
    os.environ["Q_ROOT"] = str(ROOT)
    os.environ["HOME"] = str(ROOT / "home")
    run_private(exercise, "qis21_session.py PATH_TO_BINARY")
