"""Exercise real standalone SSH copies in GPUI with a disposable OpenSSH service."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import secrets
import subprocess
import time

from native_x11 import native_window, run_private


def docker(*args, **kwargs):
    return subprocess.check_output(["docker", *args], text=True, **kwargs).strip()


@contextmanager
def openssh(*, log_sftp=False, sftp_subsystem=True):
    image = os.environ.get("NETCATTY_TEST_SSH_IMAGE", "netcatty-gpui-test-host:local")
    container = docker("run", "-d", "--entrypoint", "sleep", "-p", "127.0.0.1::22", "-p", "127.0.0.1::2222", image, "infinity")
    try:
        password = secrets.token_urlsafe(24)
        if not sftp_subsystem:
            docker("exec", container, "sed", "-i", "-E",
                   "/^Subsystem[[:space:]]+sftp[[:space:]]/d", "/etc/ssh/sshd_config")
        elif log_sftp:
            docker("exec", "-i", container, "sh", "-eu", input="""sftp_bin=$(awk '$1 == "Subsystem" && $2 == "sftp" {print $3; exit}' /etc/ssh/sshd_config)
test -x "$sftp_bin"
printf '#!/bin/sh\\nexec %s -l VERBOSE -e 2>>/tmp/netcatty-sftp-requests.log\\n' "$sftp_bin" > /usr/local/bin/log-sftp
chmod 755 /usr/local/bin/log-sftp
sed -i -E 's@^(Subsystem[[:space:]]+sftp[[:space:]]+).*@Subsystem sftp /usr/local/bin/log-sftp@' /etc/ssh/sshd_config
""")
        docker("exec", "-i", container, "sh", "-eu", input=f"""
mkdir -p /run/sshd '/srv/source work' '/srv/other work'
ssh-keygen -A >/dev/null
for user in nctclone nctpeer; do
    if command -v useradd >/dev/null; then useradd -m -s /bin/sh "$user"; else adduser -D -s /bin/sh "$user"; fi
    echo "$user:{password}" | chpasswd
done
cat > /usr/local/bin/readlink <<'SH'
#!/bin/sh
case "$1" in /proc/*/cwd)
  if [ -f /tmp/netcatty-park-probe ]; then echo entered >> /tmp/netcatty-probe-log; while [ -f /tmp/netcatty-park-probe ]; do sleep .03; done; fi
  if [ -f /tmp/netcatty-slow-probe ]; then echo entered >> /tmp/netcatty-probe-log; sleep 4; fi
esac
exec /usr/bin/readlink "$@"
SH
chmod +x /usr/local/bin/readlink
/usr/sbin/sshd -E /tmp/remote-copy-sshd.log -p 22 -p 2222 -o PasswordAuthentication=yes -o LogLevel=VERBOSE
""")
        port = int(docker("port", container, "22").rsplit(":", 1)[1])
        second_port = int(docker("port", container, "2222").rsplit(":", 1)[1])
        yield container, port, second_port, password
    finally:
        docker("rm", "-f", container)


def exercise(binary, profile):
    cases = [("Copy Tab", "duplicate", True), ("Duplicate Session", "copy", False),
             ("Double click", "copy", True), ("Double click", "duplicate", False),
             ("Copy Tab to New Window", "duplicate", True), ("Double click", "disabled", None)]
    cases.extend([("Copy Tab", "edited", False), ("Duplicate Session", "edited", False), ("Copy Tab", "deleted", False),
                  ("Copy Tab", "probe", True), ("Copy Tab", "timeout", True),
                  ("Copy Tab", "cancel", True), ("Split and Copy", "probe", True)])
    cases.extend([("Open SFTP","saved",True), ("Copy Tab","temporary",True),
                  ("Copy Tab to New Window","temporary",False)])
    with openssh() as (container, port, second_port, password):
        for i, (action, behavior, share) in enumerate(cases):
            temporary = behavior=="temporary"
            root = profile / f"case-{i}"
            root.mkdir()
            os.environ["NETCATTY_UI_TEST_PROFILE"] = str(root)
            name = "Clone source"
            startup_path = "/tmp/start-" + str(i)
            docker("exec",container,"sh","-c",'touch "$1"; chmod 666 "$1"',"sh",startup_path)
            host = {"id":"saved-ssh", "label":name, "protocol":"ssh", "hostname":"127.0.0.1", "port":port,"singleChannelSsh":True,
                    "username":"nctclone", "authMethod":"password", "password":password, "os":"linux", "tags":[],
                    "startupCommand":"echo ORIGINAL >> " + startup_path}
            vault = root / "vault.json"
            vault.write_text(json.dumps({"schemaVersion":1, "payload":{"hosts":[] if temporary else [host],"keys":[],"snippets":[],"syncedAt":0}}))
            (root / "settings.json").write_text(json.dumps({"settings":{"terminalSettings":{
                "tabDoubleClickBehavior":behavior if behavior in ("copy","duplicate","disabled") else "copy", "verifyHostKeys":False, "startupCommandDelayMs":0}}}))
            restore = root / "session-restore.json"
            def tabs():
                return json.loads(restore.read_text())["tabs"]
            def remote_read(path):
                return docker("exec",container,"sh","-c",'if [ -f "$1" ]; then cat "$1"; fi',"sh",path)
            with native_window(binary) as ui:
                ui.control("frame","Vaults")
                ui.key("ctrl+j")
                search=ui.control("entry","Search hosts, open tabs, ssh user@host:port, or commands...")
                query = f"ssh -p {port} nctclone@127.0.0.1" if temporary else name
                ui.type_text(query)
                ui.wait("filtered host or direct connection",lambda:ui.atspi.Text.get_text(search,0,-1)==query)
                time.sleep(.18)
                ui.key("Return")
                if temporary:
                    port_cell = ui.wait("SSH protocol port",lambda:next((n for n in ui.elements()
                        if n.get_role_name()=="entry" and n.get_text_iface() and ui.atspi.Text.get_text(n,0,-1)==str(port)),None))
                    bounds=port_cell.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                    ui.click(bounds.x+4,bounds.y+bounds.height//2)
                    ui.key("Return")
                    ui.click_control("entry","root")
                    ui.key("Return")
                    ui.click_control(None,"Password (optional)")
                    ui.type_text(password)
                    ui.key("Return")
                ui.control("toggle button","Compose Bar")
                if not temporary:
                    ui.wait("initial command on remote",lambda:remote_read(startup_path)=="ORIGINAL")
                xy = (310,365)
                def send(cmd):
                    ui.click(*xy)
                    ui.key("ctrl+c")
                    subprocess.run(["xclip","-selection","clipboard","-in"],input=cmd,text=True,
                                   stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,check=True)
                    ui.key("ctrl+shift+v")
                    ui.key("Return")
                def report(label, preparatory=""):
                    marker = f"/tmp/remote-{i}-{label}"
                    next_send=0
                    def result():
                        nonlocal next_send
                        lines=remote_read(marker).splitlines()
                        if len(lines)==4:
                            return lines
                        if time.monotonic()>=next_send:
                            send(preparatory + "{ echo \"$SSH_CONNECTION\"; tty; pwd -P; id -un; } > " + marker)
                            next_send=time.monotonic()+1
                    try:
                        return ui.wait("shell identity "+label,result)
                    except AssertionError:
                        print("Incomplete remote reply",remote_read(marker),"controls",[(n.get_role_name(),n.get_name()) for n in ui.elements() if n.get_name()][:20],flush=True)
                        raise
                time.sleep(.45)
                needs_probe = behavior in ("probe","timeout","cancel")
                prepare_dir = "cd '/srv/source work' && "
                if not needs_probe:
                    prepare_dir += "printf '\\033]7;file://localhost/srv/source%%20work\\007' && "
                source = report("source",prepare_dir)
                def tracked_cwd():
                    saved=json.loads(restore.read_text())
                    return [pane.get("lastCwd") for ws in saved.get("workspaces",{}).values()
                            for pane in ws["panes"].values()]
                if needs_probe:
                    assert source[2] not in tracked_cwd()
                elif not temporary:
                    ui.wait("tracked SSH working directory",lambda:source[2] in tracked_cwd())
                assert source[0].endswith(" 22")
                assert source[2:] == ["/srv/source work","nctclone"]
                if action=="Open SFTP":
                    ui.click(16,22)
                    ui.control("frame","Vaults")
                    ui.open_menu(440,220,"Open SFTP")
                    ui.click_control("menu item","Open SFTP")
                    client_port=source[0].split()[1]
                    def same_sftp():
                        return next((line for line in remote_read("/tmp/remote-copy-sshd.log").splitlines()
                            if "subsystem 'sftp'" in line and "port "+client_port+" " in line),None)
                    ui.wait("SFTP subsystem on this terminal's transport",same_sftp)
                    ui.click(180,22)
                    ui.control("toggle button","Compose Bar")
                    assert report("after-sftp")==source
                    print("Vault Open SFTP used a new subsystem on the terminal's existing SSH transport.",flush=True)
                    continue
                if not temporary:
                    # Save a new command through the source tab's real edit form.
                    ui.open_menu(153,22,"Edit host")
                    ui.click_control("menu item","Edit host")
                    def rect(label):
                        return ui.control("button",label).get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                    test=rect("Test Connection")
                    if behavior=="edited":
                        for name, value in (("22",str(second_port)),("Username","nctpeer")):
                            def visible_field():
                                field=ui.control("entry",name)
                                bounds=field.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                                if 105 < bounds.y < 685:
                                    return bounds
                                ui.xdo("mousemove","--window",ui.window,test.x,560,"click",5 if bounds.y>=685 else 4)
                            field=ui.wait("visible "+name,visible_field)
                            ui.click(field.x+8,field.y+field.height//2)
                            ui.key("ctrl+a")
                            ui.type_text(value)
                            ui.wait("updated "+name,lambda:ui.atspi.Text.get_text(ui.control("entry",name),0,-1)==value)
                    ui.xdo("mousemove","--window",ui.window,test.x,630,"click","--repeat",55,"--delay",14,5)
                    time.sleep(.4)
                    hint=rect("This command will be executed automatically after SSH connection is established.")
                    mode=rect("Choose how multi-line startup commands are sent after connection.")
                    ui.click(hint.x-12,(hint.y+mode.y)//2)
                    ui.key("ctrl+a")
                    subprocess.run(["xclip","-selection","clipboard","-in"],input="echo UPDATED >> "+startup_path,text=True,
                                   stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,check=True)
                    ui.key("ctrl+v")
                    ui.click(test.x+test.width+18,test.y+test.height//2)
                    ui.wait("saved startup change",lambda:json.loads(vault.read_text())["payload"]["hosts"][0]["startupCommand"].startswith("echo UPDATED"))
                tab_x = 153
                if behavior=="deleted":
                    ui.click(16,22)
                    ui.control("frame","Vaults")
                    ui.open_menu(440,220,"Delete")
                    ui.click_control("menu item","Delete")
                    dialog = ui.wait("delete confirmation",lambda:next((n for n in ui.elements()
                        if n.get_role_name()=="dialog" and "Delete Host" in n.get_name()), None))
                    bounds=dialog.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                    ui.click(bounds.x+bounds.width-42,bounds.y+bounds.height-35)
                    ui.wait("Vault removed host",lambda:not json.loads(vault.read_text())["payload"]["hosts"])
                    tab_x=180
                    ui.click(tab_x,22)
                    ui.control("toggle button","Compose Bar")
                old = None if temporary else tabs()[0]["tabId"]
                if behavior in ("timeout","cancel"):
                    docker("exec",container,"sh","-c","rm -f /tmp/netcatty-probe-log; touch /tmp/netcatty-slow-probe")
                began = time.monotonic()
                if action == "Split and Copy":
                    main = ui.window
                    ui.open_menu(tab_x, 22, "Copy Tab to New Window")
                    ui.click_control("menu item", "Copy Tab to New Window")
                    def find_peer():
                        ids = ui.xdo("search", "--all", "--onlyvisible", "--pid", ui.process.pid, "--name", ".*").split()
                        return next((w for w in ids if w != main), None)
                    popup = ui.wait("detached shell", find_peer)
                    ui.window = popup
                    ui.xdo("windowfocus", "--sync", popup)
                    detached = report("detached-window")
                    assert detached[0] == source[0] and detached[1] != source[1]
                    ui.window = main
                    ui.xdo("windowraise", main)
                    ui.xdo("windowfocus", "--sync", main)
                    ui.click(*xy)
                    ui.key("ctrl+shift+d")
                    def pane_controls():
                        saved = json.loads(restore.read_text())
                        ws = saved["workspaces"].get(saved.get("activeTabId"))
                        if ws and len(ws["panes"]) == 2:
                            assert ws["root"]["direction"] == "horizontal", ws["root"]
                            return (310, 365), (930, 365)
                    first,second=ui.wait("two split SSH shells",pane_controls)
                    xy=second
                    split=report("split")
                    assert split[0]==source[0] and split[1]!=source[1] and split[2]==source[2],(source,split)
                    other=report("split-moved","cd '/srv/other work' && ")
                    assert other[2]=="/srv/other work"
                    ui.open_menu(first[0], first[1], "Split Down")
                    ui.click_control("menu item", "Split Down")

                    def left_was_split():
                        saved = json.loads(restore.read_text())
                        ws = saved["workspaces"].get(saved.get("activeTabId"))
                        if ws and len(ws["panes"]) == 3:
                            children = ws["root"]["children"]
                            assert children[0]["direction"] == "vertical", ws["root"]
                            assert len(children[0]["children"]) == 2
                            assert not children[1].get("children"), ws["root"]
                            return True

                    ui.wait("left SSH pane split despite focus on right", left_was_split)
                    xy = (first[0], 650)
                    menu_split = report("menu-split")
                    assert menu_split[0] == source[0], (source, menu_split)
                    assert menu_split[1] not in {source[1], other[1]}, menu_split
                    assert menu_split[2] == source[2], (source, other, menu_split)
                    ui.open_menu(*xy, "Close terminal")
                    ui.click_control("menu item", "Close terminal")
                    ui.wait("right and original left SSH panes remain", pane_controls)
                    xy = first
                    assert report("menu-parent-still-live") == source
                    xy = second
                    assert report("menu-peer-still-live") == other
                    print("The real SSH canvas split used the clicked pane's directory and created a distinct TTY; "
                          "Close terminal released its saved pane while both original shells kept receiving input.", flush=True)
                    docker("exec", container, "sh", "-c", "rm -f /tmp/netcatty-probe-log; touch /tmp/netcatty-park-probe")
                    ui.open_menu(tab_x,22,"Copy Tab")
                    ui.click_control("menu item","Copy Tab")
                    ui.wait("workspace cwd probe running", lambda: bool(remote_read("/tmp/netcatty-probe-log")))
                    assert len(tabs()) == 1
                    ui.click(16, 22)
                    ui.xdo("windowraise", popup)
                    ui.xdo("windowfocus", "--sync", popup)
                    docker("exec", container, "rm", "-f", "/tmp/netcatty-park-probe")
                    ui.wait("copied remote workspace",lambda:len(tabs())==2)
                    assert ui.xdo("getwindowfocus") == popup
                    ui.window = popup
                    xy = (310, 365)
                    assert report("detached-after-probe") == detached
                    ui.window = main
                    ui.xdo("windowraise", main)
                    ui.xdo("windowfocus", "--sync", main)
                    left,right=ui.wait("two copied SSH panes",pane_controls)
                    xy=left
                    copied_left=report("workspace-left")
                    xy=right
                    copied_right=report("workspace-right")
                    assert len({r[1] for r in (source,split,copied_left,copied_right)})==4
                    assert copied_left[0]==copied_right[0]==source[0]
                    assert (copied_left[2],copied_right[2])==(source[2],other[2])
                    ui.click(tab_x,22)
                    xy=second
                    assert report("split-still-live")==other
                    print("Split and whole-workspace copy kept both shell directories on one SSH transport and four "
                          "distinct TTYs after switching to Vault and a detached window during directory capture. "
                          "The detached window kept input focus and its own TTY.", flush=True)
                    continue
                if action == "Double click":
                    ui.xdo("mousemove","--window",ui.window,tab_x,22,"click","--repeat",2,1)
                else:
                    ui.open_menu(tab_x,22,action)
                    ui.click_control("menu item",action)
                if behavior == "cancel":
                    ui.wait("lookup in flight", lambda:bool(remote_read("/tmp/netcatty-probe-log")))
                    ui.click(tab_x,22,2)
                    ui.wait("source closed",lambda:all(t["tabId"]!=old for t in tabs()))
                    time.sleep(1.65)
                    assert not tabs()
                    assert remote_read(startup_path).splitlines()==["ORIGINAL"]
                    docker("exec",container,"rm","-f","/tmp/netcatty-slow-probe")
                    print("Closing a source during a slow SSH cwd lookup produced no extra session.",flush=True)
                    continue
                if share is None:
                    time.sleep(.45)
                    assert [t["tabId"] for t in tabs()] == [old]
                    assert report("disabled")==source
                    print("Disabled double click left the source and its socket unchanged.",flush=True)
                    continue
                popup = action == "Copy Tab to New Window"
                main = ui.window
                if popup:
                    def second():
                        ids=ui.xdo("search","--all","--onlyvisible","--pid",ui.process.pid,"--name",".*").split()
                        return next((id for id in ids if id!=main),None)
                    ui.window=ui.wait("independent window",second)
                    ui.xdo("windowfocus","--sync",ui.window)
                if behavior=="deleted" or temporary and popup:
                    field=ui.control(None,"Enter password")
                    b=field.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                    ui.click(b.x+b.width//2,b.y+b.height//2)
                    ui.type_text(password)
                    ui.key("Return")
                    ui.wait("credential dialog dismissed",lambda:ui.find(None,"Enter password") is None)
                elif not temporary:
                    ui.wait("copy command ran once",lambda:remote_read(startup_path).splitlines()==["ORIGINAL","UPDATED"])
                if behavior=="timeout":
                    elapsed=time.monotonic()-began
                    assert 1.25<elapsed<3.95,elapsed
                    assert remote_read("/tmp/netcatty-probe-log")
                    docker("exec",container,"rm","-f","/tmp/netcatty-slow-probe")
                if temporary:
                    expected = "/home/nctclone" if popup else source[2]
                    def clone_ready():
                        tty=source[1].removeprefix("/dev/")
                        paths=docker("exec","-u","nctclone",container,"sh","-c",
                            """ps -u nctclone -o pid=,tty=,comm= | while read pid tty name; do
                             if [ "$tty" != "$1" ] && [ "$tty" != '?' ] && [ "$name" = sh ]; then
                               readlink "/proc/$pid/cwd"; fi; done""","sh",tty)
                        return expected in paths.splitlines()
                    ui.wait("temporary clone ready at "+expected,clone_ready)
                clone = report("clone")
                assert (clone[0] == source[0]) == share, (action, behavior, source, clone)
                if temporary:
                    assert not json.loads(vault.read_text())["payload"]["hosts"]
                if behavior=="deleted":
                    assert remote_read(startup_path).splitlines()==["ORIGINAL"]
                user = "nctpeer" if behavior=="edited" else "nctclone"
                inherits_cwd = behavior!="timeout" and (action=="Copy Tab" or (action=="Double click" and behavior=="copy"))
                assert clone[1] != source[1] and clone[3] == user, (source,clone)
                assert clone[0].endswith(" 22"), (source,clone)
                assert clone[2] == (source[2] if inherits_cwd else "/home/"+user), (source, clone)
                if popup:
                    if not temporary:
                        assert [t["tabId"] for t in tabs()] == [old]
                    ui.request_close()
                    ui.window = main
                    ui.xdo("windowfocus","--sync",main)
                else:
                    if not temporary:
                        assert len(tabs())==2 and tabs()[0]["tabId"]==old
                    ui.click(tab_x,22)
                assert report("still-live")==source
                print(action,behavior,"shared transport" if share else "fresh login","distinct TTYs",
                      source[1],clone[1],"clone cwd",clone[2],"source still accepts input.",flush=True)


if __name__ == "__main__":
    run_private(exercise,__doc__)
