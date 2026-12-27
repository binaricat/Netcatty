"""Check ordinary and password-prompt paste against a real OpenSSH login and a Bash peer."""
import importlib.util
import json
import os
from pathlib import Path
import shlex
import subprocess
import sys

lab=Path(os.environ.get("NETCATTY_NATIVE_LAB",Path(__file__).parent))
sys.path.insert(0,str(lab))
from native_x11 import native_window,run_private


def exercise(binary,profile):
    spec=importlib.util.spec_from_file_location("broadcast_ssh",lab/"remote-copy-x11.py")
    ssh=importlib.util.module_from_spec(spec)
    spec.loader.exec_module(ssh)
    with ssh.openssh() as (container,port,_,password):
        for bypass in [False,True]:
            root=profile/str(bypass)
            root.mkdir()
            os.environ["NETCATTY_UI_TEST_PROFILE"]=str(root)
            suffix=str(int(bypass))
            phase="/tmp/broadcast-phase-"+suffix
            received="/tmp/broadcast-result-"+suffix
            local=root/"peer.bytes"
            rc=root/"peer.rc"
            rc.write_text("stty -icanon min 1; cat > "+shlex.quote(str(local))+"\n")
            host={"id":"ssh","label":"SSH source","protocol":"ssh","hostname":"127.0.0.1","port":port,
                  "startupCommand":"sh /tmp/broadcast-probe.sh","username":"nctclone","authMethod":"password","password":password,"os":"linux","tags":[]}
            bash={"id":"local","label":"Bash peer","protocol":"local","hostname":"localhost","username":"","tags":[],
                  "localShell":"/bin/bash","localShellArgs":["--noprofile","--rcfile",str(rc),"-i"]}
            (root/"vault.json").write_text(json.dumps({"schemaVersion":1,"payload":{"hosts":[host,bash],"keys":[],"snippets":[],"syncedAt":0}}))
            (root/"settings.json").write_text(json.dumps({"settings":{"hotkeyScheme":"pc","netcatty_terminal_broadcast_password_bypass_v1":bypass,
                  "terminalSettings":{"verifyHostKeys":False,"confirmBeforeMultilinePaste":True,"multilinePasteConfirmMinLines":2}}}))
            (root/"session-restore.json").write_text(json.dumps({"activeTabId":"ssh-source","workspaces":{},"savedAtMs":0,"tabs":[
                {"tabId":"ssh-source","title":"SSH source","hostId":"ssh","protocol":"ssh","address":"127.0.0.1","selectedPort":port},
                {"tabId":"bash-peer","title":"Bash peer","hostId":"local","protocol":"local","address":"localhost","localShell":bash["localShell"],"localShellArgs":bash["localShellArgs"]}]}))
            def remote(path):
                return ssh.docker("exec",container,"sh","-c",'test ! -f "$1" || cat "$1"',"sh",path)
            ssh.docker("exec","-i",container,"sh","-eu",input=f'''cat > /tmp/broadcast-probe.sh <<'EOF'
stty -echo
printf '\\r\\nPassword: '
echo sensitive > {phase}
IFS= read -r response
printf '%s\\n' "$response" > {received}
stty echo
printf '\\r\\nfixture$ '
echo ordinary > {phase}
IFS= read -r response
printf '%s\\n' "$response" >> {received}
EOF
''')
            with native_window(binary) as ui:
                ui.wait("authenticated OpenSSH PTY",lambda:"Accepted password" in ssh.docker("exec",container,"cat","/tmp/remote-copy-sshd.log"))
                ui.wait("independent local Bash input",local.exists)
                ui.wait("SSH shell set echo off and printed its prompt",lambda:remote(phase).strip()=="sensitive")
                def action(label):
                    ui.open_menu(395,330,label)
                    ui.click_control("menu item",label)
                    ui.wait("menu closed",lambda:not ui.find("menu item",label))
                def paste(text):
                    subprocess.run(["xclip","-selection","clipboard"],input=text,text=True,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,check=True)
                    action("Paste")
                action("Broadcast Input")
                ui.click_control("page tab","Bash peer")
                from_local="local-normal-"+suffix
                paste(from_local)
                ui.wait("ordinary local source got its paste",lambda:from_local.encode() in local.read_bytes())
                ui.click_control("page tab","SSH source")
                from_ssh="synthetic-response-"+suffix
                paste(from_ssh)
                ui.key("Return")
                ui.wait("SSH login shell consumed one response and restored echo",lambda:remote(phase).strip()=="ordinary")
                expected=(from_local if bypass else "")+from_ssh
                assert remote(received).splitlines()==[expected],(bypass,remote(received),expected)
                assert (from_ssh.encode() in local.read_bytes())==bypass,(bypass,local.read_bytes())
                ui.click_control("page tab","Bash peer")
                paste("normal-after")
                ui.key("Return")
                ui.wait("SSH peer receives normal broadcast and Enter",lambda:remote(received).splitlines()==[expected,"normal-after"])
                print("OpenSSH password bypass",bypass,"observed",remote(received).splitlines(),"local",local.read_bytes(),flush=True)
                if os.environ.get("NETCATTY_PACED_BROADCAST")=="1":
                    paced_ssh(ui,ssh,container,local,bypass,remote,action,paste)


def paced_ssh(ui, ssh, container, source, bypass, remote, action, paste):
    base="/tmp/pace-ssh-"+str(int(bypass))
    ssh.docker("exec","-i",container,"sh","-eu",input=f"""cat > {base}.sh <<'EOF'
stty -icanon min 1
: > {base}.bytes
printf '\\r\\nfixture$ '
(while test ! -f {base}.private; do sleep .04; done
 stty -echo </dev/tty
 printf '\\r\\nPassword: ' >/dev/tty
 touch {base}.noecho
 while test ! -f {base}.ordinary; do sleep .04; done
 stty echo </dev/tty
 printf '\\r\\nfixture$ ' >/dev/tty
 touch {base}.echo) &
cat >> {base}.bytes
EOF""")
    ui.click_control("page tab","SSH source")
    action("Broadcast: All Tabs")
    ui.click(390,330)
    ui.type_text("sh "+base+".sh")
    ui.key("Return")
    def flag(name):
        return ssh.docker("exec",container,"sh","-c",'test ! -e "$1" || echo yes',"sh",base+name).strip()=="yes"
    ui.wait("SSH foreground reader is running",lambda:flag(".bytes"))
    ui.click_control("page tab","Bash peer")
    action("Broadcast Input")
    lines=[f"guardrow{i:02d}" for i in range(28)]
    paste("\n".join(lines))
    ui.click_control("button","Send line by line")
    ui.wait("server consumed the first few acknowledged lines",lambda:lines[1] in remote(base+".bytes"))
    ssh.docker("exec",container,"touch",base+".private")
    ui.wait("SSH remote disabled echo and printed Password",lambda:flag(".noecho"))
    count=sum(line.encode() in source.read_bytes() for line in lines)
    ui.wait("source acknowledged four more rows during the prompt",lambda:lines[count+3].encode() in source.read_bytes())
    ssh.docker("exec",container,"touch",base+".ordinary")
    ui.wait("SSH remote returned to an ordinary prompt",lambda:flag(".echo"))
    ui.wait("source completed all guarded lines",lambda:lines[-1].encode() in source.read_bytes())
    if bypass:
        ui.wait("opted-in peer accepted the last row",lambda:lines[-1] in remote(base+".bytes"))
    actual=remote(base+".bytes")
    got=[line for line in lines if line in actual]
    if bypass:
        assert got==lines and all(actual.count(line)==1 for line in lines),got
    else:
        assert got==lines[:len(got)] and 1<len(got)<len(lines)-3,got
    print("Paced real SSH sensitive peer, bypass",bypass,"received",len(got),"of",len(lines),"first",got[0],"last",got[-1],flush=True)


if __name__=="__main__":
    run_private(exercise,__doc__)
