"""Check typed terminal path suggestions and the argument received by an actual SSH shell."""
import json
import os
import runpy
from shlex import quote
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from native_x11 import native_window, run_private

LAB = Path(__file__).resolve().parent
fixture = runpy.run_path(str(LAB / "remote-copy-x11.py"))
docker = fixture["docker"]
HOME_DIR = "/home/nctclone"
NAME = "nctpath-report one.txt"
PROOF = "real-openSSH-path-proof"
SYSTEM = os.environ.get("NETCATTY_COMPLETION_SYSTEM")
SYSTEM_QUERY = "nctdrv"
SYSTEM_CANDIDATE = "nctdriver selected"
SYSTEM_SETUP = (
    "nctdrv(){ echo typed >/tmp/nct-system; }; "
    "nctdriver(){ printf '%s\\n' \"$1\" >/tmp/nct-system; }; "
    "echo ready >/tmp/nct-system-ready"
)
QUERY = "cat " + HOME_DIR + "/nctpath-rep"
if os.environ.get("NETCATTY_COMPLETION_CLOSED_QUOTE") == "1":
    QUERY = f'cat "{HOME_DIR}/nctpath-rep"'
LINK = "nctlink-report one.txt"
BROKEN_LINK = "nctbroken-link one.txt"
if os.environ.get("NETCATTY_COMPLETION_LINK") == "1":
    QUERY = "cat ~/nctlink-rep"
    NAME = LINK
if os.environ.get("NETCATTY_COMPLETION_BROKEN_LINK") == "1":
    QUERY = "cat " + HOME_DIR + "/nctbroken-li"
    NAME = BROKEN_LINK
    PROOF = "target-is-missing"
SETUP = """export PS1='nct@lab:~$ '
cat() {
    printf '%s\\n' "$@" >/tmp/nct-argument
    if [ -L "$1" ] && [ ! -e "$1" ]; then
        echo target-is-missing | tee /tmp/nct-output
    else
        /bin/cat "$@" | tee /tmp/nct-output
    fi
}
echo ready >/tmp/nct-ready"""


def seed(server):
    docker("exec", "-i", "-u", "nctclone", server, "sh", "-eu", input="""
cd "$HOME"
mkdir nctfolder-lab
echo nested-proof > nctfolder-lab/child.txt
for pane in left right; do
    mkdir "$pane"
    echo "pane-$pane" > "$pane/nctpath-report $pane.txt"
done
""")
    docker("exec", server, "usermod", "-s", "/bin/bash", "nctclone")
    docker("exec", "-i", "-u", "nctclone", server, "sh", "-c", 'cat > "$HOME/.bashrc"; echo ". ~/.bashrc" > "$HOME/.bash_profile"', input='case $- in *i*) ;; *) return ;; esac\n' + SETUP + "\n" + '''
pathpane() {
    cd "$HOME/$1" || return
    PS1="nct@lab:$PWD$ "
    printf '\033]7;file://localhost%s\007' "$PWD"
    tty > "/tmp/nct-$1-tty"
}
''' + (SYSTEM_SETUP + "\n" if SYSTEM else ""))
    docker("exec", "-u", "nctclone", server, "sh", "-c",
           'printf "%s\n" "$2" > "$1"; ln -s "$1" "$3"; ln -s "$4" "$5"',
           "sh", HOME_DIR + "/nctpath-report one.txt", "real-openSSH-path-proof",
           HOME_DIR + "/" + LINK, HOME_DIR + "/missing-target", HOME_DIR + "/" + BROKEN_LINK)


def remote(server, filename):
    return docker("exec", server, "sh", "-c", 'test ! -f "$1" || /bin/cat "$1"', "sh", "/tmp/nct-" + filename).strip()


def host(port, password):
    saved = dict(id="path-source", label="Completion SSH", protocol="ssh", hostname="127.0.0.1",
                 username="nctclone", port=port, authMethod="password", password=password,
                 sftpFileProtocol="scp", autoOpenSftpPanel=False, tags=[], os="linux")
    if SYSTEM in ("known", "unknown"):
        saved.update(deviceType="network", osOverride="linux" if SYSTEM == "known" else "unknown")
    return saved


def system_history():
    now = int(time.time() * 1000)
    return [dict(command=SYSTEM_CANDIDATE, hostId="path-source", os="linux", frequency=20,
                 createdAt=now, lastUsedAt=now)] if SYSTEM else []


def native(binary, profile):
    with fixture["openssh"](sftp_subsystem=os.environ.get("NETCATTY_COMPLETION_CONTROL") == "1") as (server, port, _, password):
        seed(server)
        target = host(port, password)
        def put(filename, contents):
            (profile / filename).write_text(json.dumps(contents))
        put("vault.json", {"schemaVersion":1, "payload":{"hosts":[target], "keys":[], "snippets":[], "syncedAt":0},
                           "completionHistory":system_history()})
        put("settings.json", {"settings":{"terminalSettings":{"verifyHostKeys":False, "autocompleteEnabled":True,
                "autocompleteShowPopupMenu":True}, "systemPrefs":{"restorePreviousSession":True}}})
        with native_window(binary) as ui:
            ui.control("frame", "Vaults")
            ui.key("ctrl+j")
            search = ui.control("entry", "Search hosts, open tabs, ssh user@host:port, or commands...")
            ui.type_text(target["label"])
            ui.wait("saved SSH host filter", lambda: ui.atspi.Text.get_text(search, 0, -1) == target["label"])
            time.sleep(.2)
            ui.key("Return")
            ui.control("toggle button", "Compose Bar")
            ui.wait("authenticated SSH PTY", lambda: "Starting session: shell" in docker("exec", server, "cat", "/tmp/remote-copy-sshd.log"))
            ui.wait("recording bash prompt", lambda: remote(server,"ready") == "ready")
            ui.click(430, 320)
            ui.type_text("echo focused >/tmp/nct-focus")
            ui.key("Return")
            ui.wait("keys reached this PTY", lambda: remote(server,"focus") == "focused")
            if SYSTEM:
                if SYSTEM == "detected":
                    ui.wait("Linux distro detected from live SSH", lambda: next(
                        (h.get("distro") for h in json.loads((profile / "vault.json").read_text())["payload"]["hosts"]
                         if h["id"] == target["id"]), None))
                ui.wait("OpenSSH installed the two test commands", lambda: remote(server, "system-ready") == "ready")
                ui.xdo("type", "--clearmodifiers", "--delay", "58", "--", SYSTEM_QUERY)
                time.sleep(2)
                ui.key("Down")
                time.sleep(.4)
                ui.key("Return")
                received = ui.wait("OpenSSH received the command after acceptance", lambda: remote(server, "system"))
                assert received == ("typed" if SYSTEM == "unknown" else "selected"), (SYSTEM, received)
                print(SYSTEM, "OS accepted the command", received, flush=True)
                return
            if os.environ.get("NETCATTY_COMPLETION_PICKER") == "1":
                picker(ui,server,os.environ.get("NETCATTY_COMPLETION_CONTROL") == "1")
                return
            if os.environ.get("NETCATTY_COMPLETION_SPLIT") == "1":
                split(ui, server)
                return
            folder = os.environ.get("NETCATTY_COMPLETION_FOLDER") == "1"
            query = "cat " + HOME_DIR + "/nctfold" if folder else QUERY
            ui.xdo("type","--clearmodifiers","--delay","58","--",query)
            # Down selects the first application suggestion. Tab would permit shell-side completion.
            time.sleep(4)
            ui.key("Down")
            if folder:
                time.sleep(1)
                ui.key("Right")
                time.sleep(.4)
                ui.key("Return")
            ui.key("Return")
            value = ui.wait("shell received the first command", lambda: remote(server,"argument"))
            output = ui.wait("shell read the selected file", lambda: remote(server, "output"))
            print("Terminal accepted argument", repr(value), "and produced", repr(output), flush=True)
            expected = (HOME_DIR + "/nctfolder-lab/child.txt", "nested-proof") if folder else (HOME_DIR + "/" + NAME, PROOF)
            assert (value, output) == expected, (value, output)


def local(binary, profile):
    tab = {"tabId": "local", "title": "Local completion", "protocol": "local",
           "address": "localhost", "localShell": "/bin/bash"}
    (profile / "session-restore.json").write_text(json.dumps(
        {"tabs": [tab], "activeTabId": "local", "workspaces": {}, "savedAtMs": 0}))
    (profile / "settings.json").write_text(json.dumps(
        {"settings": {"terminalSettings": {"autocompleteEnabled": True, "autocompleteShowPopupMenu": True},
                      "systemPrefs": {"restorePreviousSession": True}}}))
    work = profile / "current directory"
    work.mkdir()
    (work / "local-report one.txt").write_text("real-local-pty-proof\n")
    ready, args, output = (profile / name for name in ("ready", "argv", "output"))
    with native_window(binary) as ui:
        ui.wait("local Bash PTY", lambda: len(ui.pty_masters()) == 1)
        ui.click(430, 320)
        ui.type_text("export PS1='nct@local:~$ '; cd " + quote(str(work))
                     + "; cat() { printf '%s\\n' \"$@\" >" + quote(str(args))
                     + "; /bin/cat \"$@\" >" + quote(str(output))
                     + "; }; echo ready >" + quote(str(ready)))
        ui.key("Return")
        ui.wait("shell changed its working directory", ready.exists)
        ui.xdo("type", "--clearmodifiers", "--delay", "58", "--", "cat ./local-rep")
        time.sleep(3)
        ui.key("Down")
        ui.key("Return")
        read = lambda path: path.read_text().strip() if path.exists() else ""
        argument = ui.wait("local shell received the completed path", lambda: read(args))
        assert argument == "./local-report one.txt", argument
        contents = ui.wait("local shell read the file", lambda: read(output))
        assert contents == "real-local-pty-proof", contents
        print("Local Bash accepted", repr(argument), "and read", repr(contents), flush=True)


def split(ui, server):
    ui.key("ctrl+shift+d")
    ui.wait("two SSH PTYs", lambda: docker("exec",server,"cat","/tmp/remote-copy-sshd.log").count("Starting session: shell") == 2)
    for pane,x in [("left", 260), ("right", 950)]:
        ui.click(x,300)
        ui.type_text("pathpane " + pane)
        ui.key("Return")
        ui.wait("pane " + pane + " ready", lambda: remote(server,pane+"-tty"))
    assert remote(server,"left-tty") != remote(server,"right-tty")
    for pane,x in [("right", 950), ("left", 260), ("right",950)]:
        docker("exec",server,"rm","-f","/tmp/nct-argument","/tmp/nct-output")
        ui.click(x,300)
        ui.xdo("type","--clearmodifiers","--delay","58","--","cat ./nctpath-rep")
        time.sleep(4)
        ui.key("Down")
        ui.key("Return")
        argument = ui.wait("command received in "+pane, lambda: remote(server,"argument"))
        output = ui.wait("shell read file in " + pane, lambda: remote(server, "output"))
        print(pane,remote(server,pane+"-tty"),repr(argument),repr(output),flush=True)
        assert (argument,output) == ("./nctpath-report "+pane+".txt","pane-"+pane), (argument,output)


def picker(ui,server,available):
    first = lambda: next((n for n in ui.elements() if n.get_role_name() == "button" and (n.get_name() or "").startswith("Current directory:")),None)
    if not first():
        ui.click_control("toggle button","Compose Bar")
    ui.wait("working directory chip",first)
    ui.click_control("button",first().get_name())
    ui.control(None,"Directories")
    def log():
        return docker("exec",server,"cat","/tmp/remote-copy-sshd.log")
    if available:
        ui.control(None,"/home/nctclone/nctfolder-lab")
        print("Compose SFTP list returned nctfolder-lab",flush=True)
    else:
        ui.wait("sshd refused Compose SFTP", lambda:"subsystem not found" in log())
        before = log().count("subsystem not found")
        ui.click_control("button", "Refresh")
        ui.wait("Refresh sent another SFTP request", lambda: log().count("subsystem not found") > before)
        ui.control("status bar", "")
        print("Compose SFTP unavailable; Refresh retried the subsystem and no child is selectable.",flush=True)
        assert not ui.find(None,"/home/nctclone/nctfolder-lab")


def formal(checkout, assets):
    available = os.environ.get("NETCATTY_COMPLETION_CONTROL") == "1"
    with fixture["openssh"](sftp_subsystem=available) as (server, port, _, password), tempfile.TemporaryDirectory() as tmp:
        seed(server)
        spec = Path(tmp) / "completion.json"
        spec.write_text(json.dumps(dict(host=host(port,password),server=server,query=QUERY,split=os.environ.get("NETCATTY_COMPLETION_SPLIT") == "1",
                                        system=SYSTEM, systemQuery=SYSTEM_QUERY, systemCandidate=SYSTEM_CANDIDATE,
                                        systemHistory=system_history(),
                                        picker=os.environ.get("NETCATTY_COMPLETION_PICKER") == "1",available=available,folder=os.environ.get("NETCATTY_COMPLETION_FOLDER") == "1",name=NAME,expected=HOME_DIR + "/" + NAME,proof=PROOF)))
        env = dict(os.environ, NETCATTY_COMPLETION_SPEC=str(spec))
        subprocess.run(["xvfb-run","-a","-s","-screen 0 1440x1000x24 -nolisten tcp","dbus-run-session","--","node",
                        str(LAB / "session-window-reference.cjs"),checkout,assets,"--ssh-path-completion"],env=env,check=True)


if __name__ == "__main__":
    if len(sys.argv)==4 and sys.argv[1]=="--reference":
        formal(*sys.argv[2:])
    else:
        exercise = local if os.environ.get("NETCATTY_COMPLETION_LOCAL") == "1" else native
        run_private(exercise, "Pass a native binary or --reference ELECTRON_CHECKOUT RENDERER_DIST")
