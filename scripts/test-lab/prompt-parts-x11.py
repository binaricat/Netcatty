"""Compare a split Bash prompt, with and without a newline, in a local and an OpenSSH PTY."""
import json
import os
import runpy
import shutil
import subprocess
import tempfile
from pathlib import Path

from native_x11 import native_window, run_private

lib = runpy.run_path(str(Path(__file__).with_name("force-prompt-line-x11.py")))
ssh = lib["SSH"]
script = Path(__file__).with_name("fixtures") / "prompt-parts.bash"


def remote_fixture(container):
    ssh["docker"]("exec", "-i", container, "sh", "-eu", input="""
mkdir /tmp/prompt-parts
chown cwdtest /tmp/prompt-parts
printf '%s\\n' 'printf ready > /tmp/parts-login' > /tmp/parts.bashrc
printf '%s\\n' 'exec /bin/bash --noprofile --rcfile /tmp/parts.bashrc -i' >> /home/cwdtest/.profile
""")
    ssh["docker"]("cp", str(script), container + ":/tmp/prompt-parts/prompt-parts.bash")
    ssh["docker"]("exec", container, "chmod", "a+r", "/tmp/prompt-parts/prompt-parts.bash")


def sample(ui, dirname, gate, interval, transport):
    prompt = "user@split:/fixture$"
    def watch(label, predicate):
        return lib["observe"](ui, label, lambda rows: rows and predicate(rows))
    def send(command, enter=True):
        if command:
            ui.type_text(command)
        if enter:
            ui.key("Return")
    # The shell's login marker is written before readline displays the first prompt.
    watch("interactive shell before loading the fixture", lambda rows: rows[-1].endswith(("$", "#")))
    ui.click(500, 350)
    send(f"source '{dirname}/prompt-parts.bash'")
    watch("initial prompt", lambda rows: rows[-1] == prompt)
    for mode, newline in (("gate", False), ("gate", True), ("early", False), ("fast", False), ("fast", True), ("brief", False), ("slow", False)):
        tag = mode + ("-nl" if newline else "-tail")
        ack = "ACK-" + tag
        gate(False)
        suffix = r"\n" if newline else ""
        send(f"prompt_fixture_mode={mode}; printf '{tag}{suffix}'")
        midway = None
        if mode in ("gate", "early"):
            midway = watch(tag + " first fragment", lambda rows: rows[-1].endswith("user@sp"))[-2:]
            assert midway[-1] == ("user@sp" if newline else tag + "user@sp"), midway
            if mode == "early":
                send("echo " + ack, False)
            gate(True)
        rows = watch(tag + " remaining prompt", lambda rows: "lit:/fixture$" in rows[-1]
                     and any(tag in line for line in rows[-3:]) and (mode == "early" or rows[-1].endswith(prompt)))[-3:]
        elapsed_us = interval() if mode in ("brief", "slow") else None
        if mode == "brief":
            assert 4000 <= elapsed_us < 16000, ("server write outside the 16ms burst", elapsed_us)
        if mode == "slow":
            assert elapsed_us >= 120000, ("server write interval", elapsed_us)
        if newline or mode in ("fast", "brief"):
            assert rows[-2:] == [tag, prompt], rows
        if mode in ("gate", "slow") and not newline:
            assert rows[-1] == tag + prompt, rows
        send("" if mode == "early" else "echo " + ack)
        watch(tag + " accepts the next command", lambda rows: rows[-2:] == [ack, prompt])
        print(json.dumps(dict(transport=transport,tag=tag,midway=midway,rows=rows,input=ack,write_interval_us=elapsed_us)),flush=True)


def exercise(binary, profile):
    (profile/"settings.json").write_text(json.dumps({"settings":{"terminalSettings":{
        "forcePromptNewLine":True,"rightClickBehavior":"select-word","copyOnSelect":True,"verifyHostKeys":False}}}))
    (profile/"session-restore.json").write_text(json.dumps({"activeTabId":"parts", "savedAtMs":0,"tabs":[{
        "tabId":"parts", "title":"Split writes", "protocol":"local","address":"localhost",
        "localShell":"/bin/bash","localShellArgs":["--noprofile","--norc"], "localStartDir":str(profile)}]}))
    shutil.copyfile(script,profile/script.name)
    with native_window(binary) as ui:
        ui.control("frame","Split writes")
        ui.wait("local PTY",lambda: len(ui.pty_masters()) == 1)
        guard = profile/"release"
        sample(ui,profile,lambda open_:guard.touch() if open_ else guard.unlink(missing_ok=True),
               lambda: int((profile/"write-interval").read_text()), "local")
    (profile/"session-restore.json").unlink(missing_ok=True)
    with ssh["openssh"]() as (container,port,password):
        remote_fixture(container)
        host = {"id":"parts-ssh","label":"Split SSH","protocol":"ssh","hostname":"127.0.0.1","username":"cwdtest",
                "os":"linux","tags":[],"port":port,"password":password,"authMethod":"password"}
        (profile/"vault.json").write_text(json.dumps({"schemaVersion":1,"payload":{"hosts":[host],"keys":[],"snippets":[],"syncedAt":0}}))
        with native_window(binary) as ui:
            ui.control("frame","Vaults")
            ssh["open_host"](ui,"Split SSH")
            ui.wait("remote Bash ready", lambda: ssh["docker"]("exec",container,"sh","-c","cat /tmp/parts-login 2>/dev/null || true")=="ready")
            def release(open_):
                ssh["docker"]("exec",container,"sh","-c",("touch" if open_ else "rm -f")+" /tmp/prompt-parts/release")
            sample(ui,"/tmp/prompt-parts",release,lambda: int(ssh["docker"]("exec",container,
                   "cat","/tmp/prompt-parts/write-interval")), "ssh")


def official(source):
    runner=Path(__file__).with_name("local-reconnect-reference.cjs")
    subprocess.run(["xvfb-run","-a","dbus-run-session","--","node",runner,source,"--parts-local"],check=True)
    with ssh["openssh"]() as (container,port,password), tempfile.TemporaryDirectory() as tmp:
        remote_fixture(container)
        fixture=Path(tmp)/"ssh.json"
        fixture.write_text(json.dumps(dict(container=container,port=port,password=password)))
        subprocess.run(["xvfb-run","-a","dbus-run-session","--","node",runner,source,"--parts-ssh"],
                       check=True,env={**os.environ,"NETCATTY_PROMPT_SSH":str(fixture)})


if __name__ == "__main__":
    import sys
    if len(sys.argv)==3 and sys.argv[1]=="--electron":
        official(sys.argv[2])
    else:
        run_private(exercise,__doc__)
