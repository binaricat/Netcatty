#!/usr/bin/env python3
"""Real end-to-end runs for the Catty tools wired up by QIS-64.

Each scenario launches the real GPUI app in a private X server with an isolated profile,
points the AI provider at a scripted local mock (`catty-tool-mock-llm.py`), and lets the
app execute the tools for real against real targets: a private loopback sshd with a
dedicated test account, or a private Xvnc server. The mock log holds every tool result the
app produced, and the gates let the driver inspect the real world between tool calls.

usage: python3 scripts/test-lab/catty-tools-e2e.py BINARY SCENARIO --out DIR
scenarios: imports | portforward | snippets | desktop
"""
import argparse
import json
import os
import secrets
import shutil
import socket
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from native_x11 import X11Window  # noqa: E402

SSH_TARGET_SCRIPT = Path(__file__).with_name("ssh-target.sh")
SSH_PORT = 23064
SSH_USER = "qis64ssh"
SSH_ROOT = Path("/tmp/qis64-ssh")
VNC_DISPLAY = 77
VNC_PORT = 5900 + VNC_DISPLAY
WINDOW = (1400, 900)
# Same clicks the pixel harness uses to open the AI side panel and focus its composer.
AI_PANEL_STEPS = [(1215, 65, 4.0), (1166, 22, 3.0), (200, 800, 1.0)]
DIALOG_BUTTONS = ("Add and continue", "Continue", "Accept", "Trust and continue")


def free_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def banner(port, timeout=1.0):
    try:
        with socket.create_connection(("127.0.0.1", port), timeout=timeout) as conn:
            conn.settimeout(timeout)
            return conn.makefile("rb").readline().decode("ascii", "replace").strip()
    except (OSError, UnicodeError):
        return ""


# ---------------------------------------------------------------- targets


def ssh_target_env():
    """The shared test lab target, on its own root, port and account so it never collides."""
    return {**os.environ, "NETCATTY_TESTLAB_SSH_ROOT": str(SSH_ROOT),
            "NETCATTY_TESTLAB_SSH_PORT": str(SSH_PORT),
            "NETCATTY_TESTLAB_SSH_USERS": SSH_USER,
            "NETCATTY_TESTLAB_SSH_EMPTY_USERS": SSH_USER}


def start_ssh_target(out):
    result = subprocess.run(["bash", str(SSH_TARGET_SCRIPT), "start"], env=ssh_target_env(),
                            capture_output=True, text=True, timeout=180)
    (out / "ssh-target-start.txt").write_text(result.stdout + result.stderr)
    if result.returncode != 0:
        raise SystemExit("ssh-target.sh start failed: " + result.stdout + result.stderr)
    for _ in range(50):
        if banner(SSH_PORT):
            break
        time.sleep(0.2)
    else:
        raise SystemExit("sshd target did not start")
    probe = subprocess.run(
        ["ssh", "-i", str(SSH_ROOT / "client_key"), "-p", str(SSH_PORT), "-o", "StrictHostKeyChecking=no",
         "-o", "UserKnownHostsFile=/dev/null", "-o", "BatchMode=yes", f"{SSH_USER}@127.0.0.1",
         "echo SSH_TARGET_OK; id -un"],
        capture_output=True, text=True, timeout=30)
    (out / "ssh-target-check.txt").write_text(probe.stdout + probe.stderr)
    if "SSH_TARGET_OK" not in probe.stdout:
        raise SystemExit("sshd target is not reachable: " + probe.stdout + probe.stderr)
    public_key = (SSH_ROOT / "etc" / "host_key.pub").read_text().strip()
    fingerprint = subprocess.run(["ssh-keygen", "-lf", str(SSH_ROOT / "etc" / "host_key.pub")],
                                 capture_output=True, text=True, check=True).stdout.split()[1]
    return {"port": SSH_PORT, "user": SSH_USER, "key": str(SSH_ROOT / "client_key"),
            "host_key_type": public_key.split()[0], "host_public_key": public_key,
            "host_fingerprint": fingerprint}


def stop_ssh_target():
    subprocess.run(["bash", str(SSH_TARGET_SCRIPT), "stop"], env=ssh_target_env(),
                   capture_output=True, text=True, timeout=120)


def start_vnc_target(out):
    subprocess.run(["pkill", "-f", f"Xvnc :{VNC_DISPLAY}"], capture_output=True)
    time.sleep(1.0)
    for stale in (f"/tmp/.X{VNC_DISPLAY}-lock", f"/tmp/.X11-unix/X{VNC_DISPLAY}"):
        if os.path.exists(stale):
            os.remove(stale)
    log = open(out / "xvnc.log", "w")
    proc = subprocess.Popen(
        ["Xvnc", f":{VNC_DISPLAY}", "-geometry", "1280x800", "-depth", "24", "-localhost", "yes",
         "-SecurityTypes", "None", "-rfbport", str(VNC_PORT), "-NeverShared"],
        stdout=log, stderr=subprocess.STDOUT, start_new_session=True)
    (out / "xvnc.pid").write_text(str(proc.pid))
    for _ in range(60):
        if banner(VNC_PORT) or _port_open(VNC_PORT):
            break
        time.sleep(0.2)
    else:
        raise SystemExit("Xvnc target did not start")
    # A fullscreen receiver records the pointer and key input the app injects over VNC.
    events = out / "receiver-events.txt"
    with events.open("w") as stream:
        receiver = subprocess.Popen(
            [sys.executable, "-u", str(Path(__file__).with_name("fixtures") / "qis64-desktop-receiver.py")],
            env={**os.environ, "DISPLAY": f":{VNC_DISPLAY}"}, stdout=stream, stderr=subprocess.STDOUT,
            start_new_session=True)
    (out / "receiver.pid").write_text(str(receiver.pid))
    for _ in range(60):
        if "READY" in events.read_text():
            break
        time.sleep(0.2)
    else:
        raise SystemExit("remote desktop receiver did not start")
    return {"port": VNC_PORT, "display": f":{VNC_DISPLAY}", "events": str(events)}


def stop_vnc_target(out):
    pid_file = out / "xvnc.pid"
    if pid_file.exists():
        try:
            os.killpg(int(pid_file.read_text().strip()), 15)
        except (ValueError, ProcessLookupError, PermissionError):
            pass
    subprocess.run(["pkill", "-f", f"Xvnc :{VNC_DISPLAY}"], capture_output=True)
    subprocess.run(["pkill", "-f", "qis64-desktop-receiver.py"], capture_output=True)


def _port_open(port):
    try:
        with socket.create_connection(("127.0.0.1", port), timeout=0.5):
            return True
    except OSError:
        return False


# ---------------------------------------------------------------- scenarios


def empty_payload():
    return {key: [] for key in ("keys", "identities", "proxyProfiles", "snippetPackages", "customGroups",
                                "noteGroups", "groupConfigs", "portForwardingRules", "knownHosts",
                                "remoteDesktopCerts")}


def known_host(target):
    """Pin the target's host key so no confirmation dialog blocks the handshake."""
    return {"id": "kh-qis64", "hostname": "127.0.0.1", "port": target["port"],
            "keyType": target["host_key_type"], "publicKey": target["host_public_key"],
            "fingerprint": target["host_fingerprint"], "discoveredAt": 1700000000000}


def ssh_host(host_id, label, target):
    return {"id": host_id, "label": label, "hostname": "127.0.0.1", "port": target["port"],
            "username": target["user"], "tags": [], "os": "linux", "protocol": "ssh",
            "authMethod": "key", "authPolicyVersion": 1, "identityFilePaths": [target["key"]],
            "useSshAgent": False, "savePassword": False, "createdAt": 1700000000000}


def scenario_imports(ctx):
    payload = empty_payload()
    payload["hosts"] = [{
        "id": "existing-1", "label": "Existing One", "hostname": "10.0.0.9", "port": 22,
        "username": "root", "group": "prod", "tags": [], "protocol": "ssh",
        "authMethod": "password", "createdAt": 1700000000000}]
    payload["notes"] = [{"id": "note-existing", "title": "Existing note", "content": "before\n",
                         "tags": [], "createdAt": 1700000000000, "updatedAt": 1700000000000}]
    payload["syncedAt"] = 0
    csv_text = ("Groups,Label,Tags,Notes,Hostname/IP,Protocol,Port,Username\n"
                "prod,Imported One,web,first,10.0.0.1,ssh,2222,alice\n"
                "prod,Imported Two,,second,10.0.0.2,ssh,22,bob\n"
                "prod,Existing One,,dup,10.0.0.9,ssh,22,root\n")
    documents = json.dumps([
        {"fileName": "runbook.md", "content": "# Runbook\n\nstep one\n"},
        {"fileName": "plain.md", "content": "no heading here\n"}])
    plan = {"steps": [
        {"tool": "vault_hosts_import", "arguments": {"format": "csv", "text": csv_text}},
        {"tool": "vault_hosts_import", "arguments": {"format": "auto", "text": csv_text, "dryRun": "true"},
         "gate": "after-hosts-import"},
        {"tool": "vault_notes_import", "arguments": {"documents": documents, "group": "Imported"},
         "gate": "after-hosts-dry-run"},
        {"tool": "vault_notes_import", "arguments": {"content": "# Single\n\nbody\n", "title": "Single note"},
         "gate": "after-notes-batch"},
    ], "final": "imports done"}
    gates = {"after-hosts-import": snapshot_vault, "after-hosts-dry-run": snapshot_vault,
             "after-notes-batch": snapshot_vault}
    return {"payload": payload, "plan": plan, "gates": gates}


def scenario_import_stats(ctx):
    """The QIS-64 stats fixture: in-source duplicate, empty hostname, invalid hostname and a
    host that already exists in the vault, so the tool result has to report Electron's numbers."""
    payload = empty_payload()
    # No group on either side: the Electron baseline seeds this host through the New Host
    # dialog, which has no group field, and the merge key includes the group.
    payload["hosts"] = [{
        "id": "existing-beta", "label": "Beta", "hostname": "beta.example.com", "port": 22,
        "username": "root", "tags": [], "protocol": "ssh",
        "authMethod": "password", "createdAt": 1700000000000}]
    payload["syncedAt"] = 0
    csv_text = ("Groups,Label,Hostname,Username,Port,Tags\n"
                "prod,Alpha,alpha.example.com,root,22,one\n"
                "prod,Alpha again,alpha.example.com,root,22,two\n"
                ",No host,,root,22,\n"
                ",Broken,bad host name,root,22,\n"
                ",Beta,beta.example.com,root,22,\n")
    plan = {"steps": [
        {"tool": "vault_hosts_import", "arguments": {"format": "csv", "text": csv_text},
         "gate": "after-hosts-import"},
        {"tool": "vault_hosts_import", "arguments": {"format": "csv", "text": csv_text, "dryRun": "true"},
         "gate": "after-dry-run"},
    ], "final": "import stats done"}
    gates = {"after-hosts-import": snapshot_vault, "after-dry-run": snapshot_vault}
    return {"payload": payload, "plan": plan, "gates": gates}


def scenario_portforward(ctx):
    target = ctx["ssh"]
    local_port = ctx.get("local_port") or free_port()
    payload = empty_payload()
    payload["hosts"] = [ssh_host("qis64-ssh", "QIS64 SSH", target)]
    payload["knownHosts"] = [known_host(target)]
    payload["portForwardingRules"] = [{
        "id": "rule-qis64", "label": "QIS64 tunnel", "type": "local", "localPort": local_port,
        "bindAddress": "127.0.0.1", "remoteHost": "127.0.0.1", "remotePort": target["port"],
        "hostId": "qis64-ssh", "autoStart": False, "autoReconnect": False, "status": "inactive",
        "createdAt": 1}]
    payload["syncedAt"] = 0
    plan = {"steps": [
        {"tool": "portforward_tunnels_list", "arguments": {}},
        {"tool": "portforward_start", "arguments": {"ruleId": "rule-qis64"}},
        {"tool": "portforward_start", "arguments": {"ruleId": "rule-qis64"}, "gate": "after-start"},
        {"tool": "portforward_tunnels_list", "arguments": {}},
        {"tool": "portforward_stop", "arguments": {"ruleId": "rule-qis64"}, "gate": "after-second-start"},
        {"tool": "portforward_tunnels_list", "arguments": {}, "gate": "after-stop"},
        {"tool": "portforward_stop", "arguments": {"ruleId": "rule-qis64"}},
    ], "final": "port forwarding done"}

    def probe_port(_ctx, out, expect_open):
        """The listener can bind a moment after the tool call returns; poll for it."""
        timeline = []
        deadline = time.monotonic() + 15
        opened = False
        while time.monotonic() < deadline:
            line = banner(local_port)
            opened = bool(line) or _port_open(local_port)
            timeline.append({"t": round(time.monotonic(), 2), "open": opened, "banner": line})
            if opened == expect_open:
                break
            time.sleep(0.5)
        listeners = subprocess.run(["ss", "-ltnp"], capture_output=True, text=True).stdout.splitlines()
        pid = _ctx.get("app_pid")
        owned = [ln for ln in listeners if pid and f"pid={pid}," in ln]
        ports = []
        for line in owned:
            for field in line.split():
                if ":" in field and field.rsplit(":", 1)[-1].isdigit():
                    ports.append(int(field.rsplit(":", 1)[-1]))
        probes = {port: banner(port) for port in sorted(set(ports))}
        return {"local_port": local_port, "expect_open": expect_open, "open": opened,
                "banner": timeline[-1]["banner"] if timeline else "",
                "timeline": timeline[-6:],
                "rule_port_listener": [ln for ln in listeners if f":{local_port} " in ln or ln.endswith(f":{local_port}")],
                "app_listeners": owned, "app_listener_banners": probes,
                "vault": snapshot_vault(_ctx, out)}

    def probe_started(_ctx, out):
        return probe_port(_ctx, out, True)

    def probe_stopped(_ctx, out):
        return probe_port(_ctx, out, False)

    gates = {"after-start": probe_started, "after-second-start": probe_started, "after-stop": probe_stopped}
    return {"payload": payload, "plan": plan, "gates": gates, "local_port": local_port}


def scenario_snippets(ctx):
    target = ctx["ssh"]
    payload = empty_payload()
    payload["hosts"] = [ssh_host("qis64-ssh", "QIS64 SSH", target)]
    payload["knownHosts"] = [known_host(target)]
    payload["snippets"] = [
        {"id": "snip-cmd", "label": "QIS64 command", "command": "echo qis64-{{who}}-$((6*7)); exit 3",
         "tags": []},
        {"id": "snip-script", "label": "QIS64 script", "kind": "script", "language": "javascript",
         "command": "console.log('qis64-script-ok')", "tags": []},
    ]
    payload["syncedAt"] = 0
    plan = {"steps": [
        {"tool": "get_environment", "arguments": {}},
        {"tool": "snippets_run", "arguments": {"snippetId": "snip-cmd", "sessionId": "@0.hosts[0].sessionId",
                                               "variables": json.dumps({"who": "world"})}},
        {"tool": "snippets_run", "arguments": {"snippetId": "snip-script", "sessionId": "@0.hosts[0].sessionId",
                                               "wait": "true"}},
        {"tool": "scripts_runs_list", "arguments": {"sessionId": "@0.hosts[0].sessionId"}},
    ], "final": "snippets done"}
    return {"payload": payload, "plan": plan, "gates": {}, "workspace": "QIS64 SSH"}


def scenario_desktop(ctx):
    payload = empty_payload()
    payload["hosts"] = [{
        "id": "qis64-vnc", "label": "QIS64 VNC", "hostname": "127.0.0.1", "username": "",
        "tags": [], "protocol": "vnc", "port": ctx["vnc"]["port"],
        "vncConfig": {"port": ctx["vnc"]["port"], "viewOnly": False}, "password": "",
        "authMethod": "password"}]
    payload["syncedAt"] = 0
    actions = json.dumps([
        {"type": "move", "x": 250, "y": 750},
        {"type": "wait", "ms": 200},
        {"type": "click", "x": 250, "y": 750},
        {"type": "wait", "ms": 200},
        {"type": "type", "text": "ab"},
        {"type": "key", "key": "Return"},
    ])
    plan = {"steps": [
        {"tool": "get_environment", "arguments": {}},
        {"tool": "remote_desktop_read_screen", "arguments": {"sessionId": "@0.sessionId"}},
        {"tool": "remote_desktop_read_screen", "arguments": {"sessionId": "@0.sessionId", "grid": "true"},
         "gate": "after-read"},
        {"tool": "remote_desktop_act", "arguments": {"sessionId": "@0.sessionId", "actions": actions}},
        {"tool": "remote_desktop_read_screen", "arguments": {"sessionId": "@0.sessionId", "quality": "high"},
         "gate": "after-act"},
    ], "final": "remote desktop done"}
    def remote_screen(_ctx, out):
        xwd = subprocess.run(["xwd", "-root", "-silent", "-display", ctx["vnc"]["display"]],
                             capture_output=True)
        if xwd.returncode == 0 and xwd.stdout:
            subprocess.run(["convert", "xwd:-", f"png:{out / 'remote-screen.png'}"], input=xwd.stdout,
                           capture_output=True)
        events = Path(ctx["vnc"]["events"]).read_text().splitlines()
        info = subprocess.run(["xdpyinfo", "-display", ctx["vnc"]["display"]], capture_output=True, text=True).stdout
        dims = [line.strip() for line in info.splitlines() if "dimensions:" in line or "resolution:" in line]
        return {"remote_screen": "remote-screen.png", "receiver_events": events[-40:], "remote_display": dims}

    gates = {"after-read": remote_screen, "after-act": remote_screen}
    return {"payload": payload, "plan": plan, "gates": gates, "workspace": "QIS64 VNC"}


SCENARIOS = {"imports": scenario_imports, "import-stats": scenario_import_stats,
             "portforward": scenario_portforward,
             "snippets": scenario_snippets, "desktop": scenario_desktop}
NEEDS = {"imports": (), "import-stats": (), "portforward": ("ssh",),
         "snippets": ("ssh",), "desktop": ("vnc",)}


def snapshot_vault(ctx, out):
    path = ctx["profile"] / "vault.json"
    if not path.exists():
        return {"exists": False}
    data = json.loads(path.read_text())
    payload = data.get("payload", {})
    return {
        "exists": True,
        "hosts": [{"id": h.get("id"), "label": h.get("label"), "hostname": h.get("hostname"),
                   "port": h.get("port"), "username": h.get("username")} for h in payload.get("hosts", [])],
        "notes": [{"id": n.get("id"), "title": n.get("title"), "group": n.get("group"),
                   "content": n.get("content")} for n in payload.get("notes", [])],
        "rules": payload.get("portForwardingRules", []),
    }


# ---------------------------------------------------------------- run


def read_log(path):
    if not path.exists():
        return []
    entries = []
    for line in path.read_text().splitlines():
        line = line.strip()
        if line:
            try:
                entries.append(json.loads(line))
            except ValueError:
                pass
    return entries


def dismiss_dialogs(ui):
    try:
        for name in DIALOG_BUTTONS:
            node = ui.find("button", name)
            if node is not None:
                ui.click_control("button", name)
                return name
    except Exception as error:  # the app can exit or rebuild its tree mid-scan
        return f"error: {error}"
    return None


def capture(ui, out, name):
    xwd = subprocess.run(["xwd", "-id", ui.window, "-silent"], capture_output=True)
    if xwd.returncode == 0 and xwd.stdout:
        subprocess.run(["convert", "xwd:-", f"png:{out / name}"], input=xwd.stdout, capture_output=True)


def dump_elements(ui, out, name):
    try:
        rows = [(n.get_role_name(), n.get_name()) for n in ui.elements()]
    except Exception as error:
        rows = [("error", str(error))]
    (out / name).write_text("\n".join(f"{role}\t{value}" for role, value in rows))


def click_named(ui, name):
    """Click any control with this accessible name, whatever its role."""
    node = ui.wait(f"control {name}", lambda: ui.find(None, name))
    rect = node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
    ui.click(rect.x + rect.width / 2, rect.y + rect.height / 2)


def click_role(ui, role):
    """Click the first control with this accessible role (the composer has no name)."""
    node = ui.wait(f"{role} control", lambda: ui.find(role, ""))
    rect = node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
    ui.click(rect.x + rect.width / 2, rect.y + rect.height / 2)


def open_workspace(ui, label, out):
    try:
        ui.control("frame", "Vaults")
    except Exception:
        pass
    ui.key("ctrl+j")
    time.sleep(1.5)
    dump_elements(ui, out, "elements-after-quick-switch.txt")
    capture(ui, out, "quick-switch.png")
    click_named(ui, label)
    ui.wait(f"workspace frame {label}", lambda: ui.find("frame", label))


def private_session(binary, profile, scenario, out, ctx):
    built = SCENARIOS[scenario](ctx)
    ctx["gates"] = built.get("gates", {})
    ctx["workspace"] = built.get("workspace")
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, GLib

    subprocess.run(["busctl", "--user", "set-property", "org.a11y.Bus", "/org/a11y/bus",
                    "org.a11y.Status", "IsEnabled", "b", "true"], check=True)
    log = open(out / "app.log", "w")
    process = subprocess.Popen([str(binary)], stdout=log, stderr=subprocess.STDOUT)
    ctx["app_pid"] = process.pid
    evidence = {"scenario": scenario, "started": time.time()}
    try:
        ui = X11Window(process, Atspi, GLib)
        ui.xdo("windowmove", ui.window, "0", "0")
        ui.xdo("windowsize", ui.window, str(WINDOW[0]), str(WINDOW[1]))
        time.sleep(2.0)
        if ctx.get("workspace"):
            open_workspace(ui, ctx["workspace"], out)
            time.sleep(6.0)
            evidence["dialogs_before_chat"] = [d for d in [dismiss_dialogs(ui)] if d]
            time.sleep(4.0)
        if ctx.get("workspace"):
            # A remote-desktop workspace forwards pointer and key input to the remote
            # session, so the panel has to be driven through its accessible controls.
            click_named(ui, "AI Assistant")
            time.sleep(3.0)
            click_role(ui, "entry")
            time.sleep(1.0)
        else:
            for x, y, wait in AI_PANEL_STEPS:
                ui.click(x, y)
                time.sleep(wait)
        ui.type_text("run the catty tools")
        if ctx.get("workspace"):
            click_named(ui, "Send")
        else:
            ui.key("Return")
        deadline = time.monotonic() + 240
        handled = set()
        dialogs = []
        while time.monotonic() < deadline:
            entries = read_log(out / "mock.jsonl")
            if any(e.get("event") == "final" for e in entries):
                break
            for entry in entries:
                if entry.get("event") == "gate" and entry["gate"] not in handled:
                    name = entry["gate"]
                    handled.add(name)
                    probe = ctx["gates"].get(name)
                    result = probe(ctx, out) if probe else {"note": "no probe"}
                    evidence.setdefault("gates", {})[name] = result
                    (out / f"gate-{name}.json").write_text(json.dumps(result, indent=2, ensure_ascii=False))
                    (out / "gates" / name).write_text("ok")
            clicked = dismiss_dialogs(ui)
            if clicked:
                dialogs.append(clicked)
            time.sleep(0.3)
        else:
            evidence["timeout"] = True
        evidence["dialogs"] = dialogs
        time.sleep(2.0)
        if scenario == "desktop":
            # Interactive path: click inside the remote desktop view and read what the
            # remote X server received, so a change to the AI path cannot silently break it.
            events = Path(ctx["vnc"]["events"])
            before = events.read_text().splitlines()
            for x, y in ((700, 400), (800, 500)):
                ui.click(x, y)
                time.sleep(0.8)
            evidence["interactive_pointer"] = events.read_text().splitlines()[len(before):]
            evidence["interactive_clicks"] = [[700, 400], [800, 500]]
        capture(ui, out, "window.png")
        evidence["tool_results"] = [e for e in read_log(out / "mock.jsonl") if e.get("event") == "result"]
        evidence["vault_after"] = snapshot_vault(ctx, out)
    finally:
        process.terminate()
        try:
            process.wait(timeout=8)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()
    (out / "summary.json").write_text(json.dumps(evidence, indent=2, ensure_ascii=False))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", nargs="?")
    parser.add_argument("scenario", nargs="?", choices=sorted(SCENARIOS))
    parser.add_argument("--out")
    parser.add_argument("--private-session", nargs=2, metavar=("BINARY", "PROFILE"))
    args = parser.parse_args()

    if args.private_session:
        binary, profile = args.private_session
        out = Path(os.environ["QIS64_OUT"])
        ctx = json.loads(os.environ["QIS64_CTX"])
        ctx["out"] = out
        ctx["profile"] = Path(profile)
        private_session(binary, profile, os.environ["QIS64_SCENARIO"], out, ctx)
        return

    if not args.private_session and not args.out:
        parser.error("--out is required outside --private-session")
    if not args.binary or not args.scenario:
        parser.error("binary and scenario are required outside --private-session")
    binary = Path(args.binary).resolve(strict=True)
    out = Path(args.out).resolve()
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)
    (out / "gates").mkdir()
    ctx = {"out": out}
    needs = NEEDS[args.scenario]
    if args.scenario == "portforward":
        ctx["local_port"] = free_port()
    if "ssh" in needs:
        ctx["ssh"] = start_ssh_target(out)
    if "vnc" in needs:
        ctx["vnc"] = start_vnc_target(out)
    try:
        scenario = SCENARIOS[args.scenario](ctx)
        root = out / "iso"
        for leaf in ("home", "xdg-data", "xdg-config", "xdg-cache", "runtime"):
            (root / leaf).mkdir(parents=True, mode=0o700)
        profile = root / "xdg-data" / "netcatty-gpui"
        profile.mkdir(parents=True)
        mock_port = free_port()
        provider = {"id": "mock-prov", "providerType": "openai-compatible", "name": "Mock",
                    "apiKey": "sk-mock", "baseUrl": f"http://127.0.0.1:{mock_port}/v1",
                    "defaultModel": "mock-model", "models": ["mock-model"], "enabled": True}
        (profile / "settings.json").write_text(json.dumps({"settings": {"ai": {
            "providers": [provider], "activeProviderId": provider["id"],
            "activeModelId": provider["defaultModel"], "globalPermissionMode": "auto"}}}))
        (profile / "vault.json").write_text(json.dumps({
            "schemaVersion": 1, "payload": scenario["payload"], "connectionLogs": [], "shellHistory": [],
            "completionHistory": [], "completionSeededHosts": [], "completionHistoryCleared": False}))
        (out / "plan.json").write_text(json.dumps(scenario["plan"], indent=2, ensure_ascii=False))
        mock = subprocess.Popen([sys.executable, str(Path(__file__).with_name("catty-tool-mock-llm.py")),
                                 str(mock_port), str(out / "plan.json"), str(out / "mock.jsonl"),
                                 str(out / "gates")],
                                stdout=open(out / "mock.log", "w"), stderr=subprocess.STDOUT,
                                start_new_session=True)
        (out / "mock.pid").write_text(str(mock.pid))
        time.sleep(1.0)
        env = dict(os.environ)
        for key in ("AT_SPI_BUS_ADDRESS", "DBUS_SESSION_BUS_ADDRESS", "WAYLAND_DISPLAY"):
            env.pop(key, None)
        env.update({
            "HOME": str(root / "home"), "XDG_DATA_HOME": str(root / "xdg-data"),
            "XDG_CONFIG_HOME": str(root / "xdg-config"), "XDG_CACHE_HOME": str(root / "xdg-cache"),
            "XDG_RUNTIME_DIR": str(root / "runtime"),
            "QIS64_OUT": str(out),
            "QIS64_CTX": json.dumps({k: v for k, v in ctx.items() if k in ("ssh", "vnc", "local_port")}),
            "QIS64_SCENARIO": args.scenario,
        })
        print(f"preflight[gpui] HOME={env['HOME']} XDG_DATA_HOME={env['XDG_DATA_HOME']} profile={profile}")
        if str(profile).startswith(("/root/.local", "/root/.config", "/root/.cache")):
            raise SystemExit("profile root is not isolated; aborting")
        runner = ["xvfb-run", "-a", "-n", "93", "-s", "-screen 0 1440x1000x24 -nolisten tcp",
                  "dbus-run-session", "--", sys.executable, str(Path(__file__).resolve()),
                  "--private-session", str(binary), str(profile)]
        result = subprocess.run(runner, env=env)
        print(f"private session exit={result.returncode}")
        shutil.copy(profile / "vault.json", out / "vault-after.json")
    finally:
        for name in ("mock.pid", "xvnc.pid"):
            pid_file = out / name
            if pid_file.exists():
                try:
                    os.killpg(int(pid_file.read_text().strip()), 15)
                except (ValueError, ProcessLookupError, PermissionError):
                    pass
        if "vnc" in needs:
            stop_vnc_target(out)
        if "ssh" in needs:
            stop_ssh_target()
    print(f"outputs: {out}")


if __name__ == "__main__":
    main()
