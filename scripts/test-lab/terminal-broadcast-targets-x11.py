"""Audit actual PTY broadcast recipients by checking each independent shell's bytes."""
import json,os,shlex,subprocess,sys,time
from pathlib import Path
sys.path.insert(0,os.environ.get("NETCATTY_NATIVE_LAB",str(Path(__file__).parent)))
from native_x11 import native_window, run_private

def exercise(binary,profile):
    state={}
    tabs=[]
    hosts=[]
    ids=["origin","orphan","single","first","second","third","fourth"]
    def detail(sid):
        rc=profile/(sid+".rc")
        base=profile/(sid+".bytes")
        display=shlex.quote(str(profile/(sid+".display")))
        rc.write_text("stty -icanon min 1; echo $$ > "+shlex.quote(str(profile/(sid+".pid")))+
                      "; (while test ! -e "+display+"; do sleep .05; done; printf '\\033[2J\\033[3J\\033[HSTARTROW\\r\\nSELECT"+sid.upper()+"MARK\\r\\nENDROW\\033[6n' > /dev/tty) & cat > "+
                      shlex.quote(str(base))+"\n")
        host={"id":sid,"label":sid,"hostname":"localhost","protocol":"local","localShell":"/bin/bash",
              "localShellArgs":["--noprofile","--rcfile",str(rc),"-i"],"os":"linux","username":"","tags":[]}
        hosts.append(host)
        return {"tabId":sid,"title":sid,"protocol":"local","address":"localhost","hostId":sid,
                "localShell":host["localShell"],"localShellArgs":host["localShellArgs"]}
    views={sid:detail(sid) for sid in ids}
    for name,members in [("origin",["origin"]),("orphan",["orphan"]),("single",["single"]),("workspace",["first","second"]),("other",["third","fourth"])]:
        leaves=[{"type":"pane","id":"pane-"+s,"sessionId":s} for s in members]
        root=leaves[0] if len(leaves)==1 else {"type":"split","direction":"horizontal","id":"root","children":leaves,"sizes":[.5,.5]}
        tab="tab-"+name
        tabs.append({**views[members[0]],"tabId":tab,"title":name})
        state[tab]={"explicitWorkspace":name in ("single","workspace","other"),"viewMode":"split","root":root,"panes":{s:views[s] for s in members},"focusedSessionId":members[0]}
        if name in ("single","workspace","other"): state[tab]["customName"]=name
    (profile/"vault.json").write_text(json.dumps({"schemaVersion":1,"payload":{"hosts":hosts,"keys":[],"snippets":[],"syncedAt":0}}))
    (profile/"session-restore.json").write_text(json.dumps({"tabs":tabs,"activeTabId":"tab-origin","workspaces":state,"savedAtMs":0}))
    (profile/"settings.json").write_text(json.dumps({"settings":{"hotkeyScheme":"pc","terminalSettings":{"confirmBeforeMultilinePaste":True,"multilinePasteConfirmMinLines":2}}}))
    def clip(text):
        subprocess.run(["xclip","-selection","clipboard","-in"],input=text,text=True,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,check=True)
    def recipients(token):
        return [sid for sid in ids if token.encode() in (profile/(sid+".bytes")).read_bytes()]
    with native_window(binary) as ui:
        ui.wait("all seven Bash targets",lambda:all((profile/(sid+".bytes")).exists() for sid in ids))
        def act(label):
            ui.open_menu(420,320,label)
            if label.startswith("Broadcast"):
                row = ui.control("menu item", label)
                bounds = row.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                assert bounds.height == 32, bounds
            ui.click_control("menu item",label)
            ui.wait("menu dismissed",lambda:not ui.find("menu item",label))
        expected = {}
        def expect(token, *targets):
            expected[token] = set(targets)
            ui.wait("input reached "+str(targets), lambda: expected[token].issubset(recipients(token)))
            assert set(recipients(token))==expected[token],(token,recipients(token),expected[token])
            print(token,recipients(token),flush=True)
        def tab(name):
            return ui.wait("tab "+name,lambda:next((n for n in ui.elements() if n.get_name()==name and n.get_role_name() in ("page tab","tab")),None))
        def tab_point(name):
            r=tab(name).get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            return r.x+r.width//2, r.y+r.height//2
        def select(name):
            ui.click(*tab_point(name))
            ui.wait("selected tab "+name,lambda: json.loads((profile/"session-restore.json").read_text()).get("activeTabId")=="tab-"+name)
        def tab_action(name, label):
            ui.open_menu(*tab_point(name),label)
            ui.click_control("menu item",label)
            ui.wait("tab action closed menu",lambda:not ui.find("menu item",label))
        if os.environ.get("NETCATTY_BROADCAST_MOVE_THREE") == "1":
            check_moved_peer(ui, profile, clip, act, expect, select, tab_action, tab_point, expected, recipients)
            return
        if os.environ.get("NETCATTY_PACED_BROADCAST") == "1":
            check_paced(ui,profile,ids,clip,act,select,tab_action,tab_point)
            return
        clip("unicast0")
        act("Paste")
        expect("unicast0","origin")
        act("Broadcast Input")
        clip("menupaste1")
        act("Paste")
        expect("menupaste1","origin","orphan")
        clip("keypaste2")
        ui.key("ctrl+shift+v")
        expect("keypaste2","origin","orphan")
        ui.type_text("physicalkey3")
        ui.key("Return")
        expect("physicalkey3","origin","orphan")
        clip("review4a\nreview4b")
        act("Paste")
        ui.control("button","Send line by line")
        assert not recipients("review4a")
        ui.click_control("button","Cancel")
        assert not recipients("review4a")
        act("Paste")
        ui.click_control("button","Send line by line")
        expect("review4b","origin","orphan")
        (profile/"origin.display").touch()
        ui.wait("source selection text painted by the foreground PTY",lambda:b"\x1b[" in (profile/"origin.bytes").read_bytes())
        act("Select All")
        act("Paste Selection")
        # The primary Send control is not in the AccessKit tree. Its live
        # footer places it 8 px after the line-by-line button with 12 px padding.
        line=ui.control("button","Send line by line").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        ui.click(line.x+line.width+20,line.y+line.height//2)
        ui.wait("ordinary Send dismissed the review",lambda:not ui.find("button","Send line by line"))
        expect("SELECTORIGINMARK","origin","orphan")
        select("workspace")
        ui.click(220,330)
        clip("workspaceoff5")
        act("Paste")
        expect("workspaceoff5","first")
        act("Broadcast Input")
        clip("workspaceon6")
        act("Paste")
        expect("workspaceon6","first","second")
        select("other")
        clip("siblingoff7")
        act("Paste")
        expect("siblingoff7","third")
        act("Broadcast Input")
        clip("otherworkspaceon")
        act("Paste")
        expect("otherworkspaceon", "third", "fourth")
        select("workspace")
        act("Broadcast: Workspace")
        clip("firstworkspaceoff")
        act("Paste")
        expect("firstworkspaceoff", "first")
        select("other")
        clip("otherworkspacestillactive")
        act("Paste")
        expect("otherworkspacestillactive", "third", "fourth")
        select("single")
        act("Broadcast Input")
        clip("single8")
        act("Paste")
        expect("single8","single")
        select("orphan")
        tab_action("orphan","Convert to Workspace")
        select("origin")
        clip("promoted9")
        act("Paste")
        expect("promoted9","origin")
        select("workspace")
        tab_action("workspace","Detach second")
        select("origin")
        clip("detached10")
        act("Paste")
        expect("detached10","origin")
        act("Broadcast Input")
        clip("rearmed11")
        act("Paste")
        expect("rearmed11","origin","second")
        # After subsequent input and receipt acknowledgements, the queue had time
        # to drain. Recheck every excluded recipient as well as each intended peer.
        for token, targets in expected.items():
            assert set(recipients(token))==targets,(token,recipients(token),targets)
        print("Actual PTY recipients",sorted((k,sorted(v)) for k,v in expected.items()),flush=True)
        if os.environ.get("NETCATTY_BROADCAST_DISARM") == "1":
            check_disarm(ui, profile, clip, act, select, tab_action, tab_point, expect)

def check_moved_peer(ui, profile, clip, act, expect, select, tab_action, tab_point, expected, recipients):
    main=ui.window
    def focus(window):
        ui.window=window
        ui.xdo("windowraise",window,"windowfocus","--sync",window)
    tab_action("workspace","Detach second")
    select("origin")
    act("Broadcast Input")
    clip("threeoriginals")
    act("Paste")
    expect("threeoriginals","origin","orphan","second")
    ui.open_menu(*tab_point("orphan"),"Move Tab to New Window")
    ui.click_control("menu item","Move Tab to New Window")
    ids_x=lambda:ui.xdo("search","--all","--onlyvisible","--pid",ui.process.pid,"--name",".*").splitlines()
    popup=ui.wait("second visible window",lambda:next((w for w in ids_x() if w!=main),None))
    focus(main)
    ui.wait("moved peer hidden",lambda:not ui.find("page tab","orphan"))
    ui.open_menu(420,320,"Broadcast: All Tabs")
    ui.key("Escape")
    clip("twoofthree")
    act("Paste")
    expect("twoofthree","origin","second")
    focus(popup)
    ui.click(400,300)
    ui.type_text("isolatedthird")
    expect("isolatedthird","orphan")
    ui.request_close()
    ui.wait("main only",lambda:ui.find_window()==main)
    focus(main)
    ui.control("page tab","orphan")
    clip("backtoallthree")
    act("Paste")
    expect("backtoallthree","origin","orphan","second")
    for token,targets in expected.items():
        assert set(recipients(token))==targets,(token,recipients(token),targets)
        assert all((profile/(sid+".bytes")).read_bytes().count(token.encode())==1 for sid in targets)
    print("Three visible ordinary PTYs kept broadcasting to their two remaining original members; popup was isolated; all three rejoined once",flush=True)


def check_disarm(ui, profile, clip, act, select, tab_action, tab_point, expect):
    """The baseline leaves origin + detached second armed. Test additional group-loss routes."""
    def send(text, *targets):
        clip(text)
        act("Paste")
        expect(text, *targets)

    def compose(text, label, *targets, arm=False):
        ui.click_control("toggle button","Compose Bar")
        field=ui.wait("visible Compose editor",lambda:next((node for node in ui.elements()
            if node.get_state_set().contains(ui.atspi.StateType.EDITABLE)
            and node.get_role_name() in ("text","entry")),None))
        if label:
            ui.control(None,label)
        else:
            assert not any(ui.find(None,name) for name in ("Send to the active session only","Send to all sessions"))
        if arm:
            ui.click_control(None, label)
            ui.control(None, "Send to all sessions")
        bounds=field.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        ui.click(bounds.x+bounds.width/2,bounds.y+bounds.height/2)
        ui.type_text(text)
        ui.key("Return")
        expect(text,*targets)
        ui.click_control("toggle button","Compose Bar")

    def no_global():
        ui.open_menu(420,320,"Paste")
        assert not any(ui.find("menu item",label) for label in ("Broadcast Input","Broadcast: All Tabs"))
        ui.key("Escape")
        ui.wait("menu dismissed",lambda:not ui.find("menu item","Paste"))

    compose("composedpair","Send to all sessions","origin","second")
    ui.click(*tab_point("second"))
    act("Split Right")
    select("origin")
    no_global()
    compose("composedsingle",None,"origin")
    tab_action("other","Detach third")
    select("origin")
    send("aftersplit","origin")
    compose("composeaftersplit","Send to the active session only","origin")
    act("Broadcast Input")
    send("rearmsplit","origin","third")

    ui.click(*tab_point("third"))
    ui.click_control("button","Disconnect")
    ui.click_control("button","Close session")
    ui.wait("third removed",lambda:not ui.find("page tab","third"))
    select("origin")
    no_global()
    compose("aftercloseone",None,"origin")
    tab_action("other","Detach fourth")
    select("origin")
    send("afterclose","origin")
    compose("composeafterclose","Send to the active session only","origin")
    compose("composeonlyrearm", "Send to the active session only", "origin", "fourth", arm=True)
    send("pasteaftercomposeonly", "origin")
    act("Broadcast Input")
    send("rearmclose","origin","fourth")
    print("Lose the visible ordinary pair by promotion, split, or close; Paste and Compose stay active-only after detach until deliberately rearmed",flush=True)


def check_paced(ui, profile, ids, clip, act, select, tab_action, tab_point):
    """Real writes acknowledge each line before we alter a recipient or interrupt the source."""
    def data(sid):
        return (profile/(sid+".bytes")).read_bytes()
    def start(tag):
        lines=[f"{tag}{i:02d}" for i in range(24)]
        clip("\n".join(lines))
        act("Paste")
        if tag == "topology":
            button = ui.control("button", "Send line by line")
            bounds = button.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            print("Send line by line button", (bounds.width, bounds.height), flush=True)
        ui.click_control("button","Send line by line")
        ui.wait("the first line was written before changing recipients",lambda:lines[0].encode() in data("orphan"))
        return lines
    def seen(sid, lines):
        return [line for line in lines if line.encode() in data(sid)]
    def complete(lines):
        ui.wait("source completed "+lines[0],lambda:lines[-1].encode() in data("origin"))
        assert seen("origin",lines)==lines
        assert all(data("origin").count(line.encode())==1 for line in lines)

    act("Broadcast Input")
    lines=start("topology")
    (profile/"origin.display").touch()
    ui.wait("terminal's own cursor report was written while paste was running",lambda:b"\x1b[" in data("origin"))
    tab_action("workspace","Detach second")
    complete(lines)
    ui.wait("initial peer completed the same lines",lambda:lines[-1].encode() in data("orphan"))
    assert seen("orphan",lines)==lines
    for excluded in set(ids)-{"origin","orphan"}:
        assert not seen(excluded,lines),(excluded,seen(excluded,lines))
    print("Late joiner got none of",len(lines),"rows; both initial shells received each row despite a terminal cursor report",flush=True)

    select("origin")
    lines=start("replace")
    ui.click(420,320)
    ui.type_text("replacement-key")
    # A second complete paste supplies a barrier beyond the first paste's last scheduled line.
    barrier=start("barrier")
    complete(barrier)
    assert b"replacement-key" in data("origin")
    for sid in ("origin","orphan","second"):
        assert 0<len(seen(sid,lines))<len(lines),(sid,seen(sid,lines))
        assert seen(sid,barrier)==barrier
    print("Physical input and the replacement paste superseded the old source",flush=True)

    lines=start("peerinput")
    select("orphan")
    act("Broadcast: All Tabs")
    ui.click(420,320)
    ui.type_text("peer-intervention")
    ui.wait("manual input reached only the intended recipient",lambda:b"peer-intervention" in data("orphan"))
    act("Broadcast Input")
    select("origin")
    complete(lines)
    assert b"peer-intervention" not in data("origin")
    assert 0<len(seen("orphan",lines))<len(lines) and lines[-1] not in seen("orphan",lines)
    ui.wait("uninterrupted recipient resumed current deliveries",lambda:lines[-1].encode() in data("second"))
    print("Manual peer input excluded it from the rest of the paste; other initial peer received the last line",flush=True)

    lines = start("broadcastpeer")
    select("orphan")
    ui.click(420, 320)
    ui.type_text("peer-broadcast-input")
    ui.wait("typed peer input reached the source", lambda: b"peer-broadcast-input" in data("origin"))
    select("origin")
    barrier = start("afterpeer")
    complete(barrier)
    for sid in ("origin", "orphan", "second"):
        assert 0 < len(seen(sid, lines)) < len(lines), (sid, seen(sid, lines))
        assert seen(sid, barrier) == barrier
    print("Broadcast input from the peer interrupted all recipients of the old paste", flush=True)

    lines=start("reconnect")
    select("orphan")
    pid=(profile/"orphan.pid").read_text()
    ui.click_control("button","Disconnect")
    ui.wait("original recipient process exited",lambda:not Path("/proc",pid.strip()).exists())
    ui.click_control("button","Reconnect")
    ui.wait("reconnected recipient has a new shell process",lambda:(profile/"orphan.pid").read_text().strip() not in ("",pid.strip()))
    complete(lines)
    assert not seen("orphan",lines),seen("orphan",lines)
    ui.wait("surviving recipient got the last row",lambda:lines[-1].encode() in data("second"))
    print("Replacement PTY took zero old rows; both original live destinations finished",flush=True)

    select("origin")
    lines=start("eligibility")
    point=tab_point("orphan")
    tab_action("orphan","Convert to Workspace")
    before=len(seen("orphan",lines))
    ui.wait("three further receipts while original peer belongs to another workspace",
            lambda:len(seen("origin",lines)) >= before+3)
    assert len(seen("orphan",lines)) < len(seen("origin",lines))
    ui.open_menu(*point,"Detach orphan")
    ui.click_control("menu item","Detach orphan")
    complete(lines)
    ui.wait("same initial peer accepted the last row on returning",lambda:lines[-1].encode() in data("orphan"))
    subset=seen("orphan",lines)
    assert subset[0]==lines[0] and subset[-1]==lines[-1] and len(subset)<len(lines),subset
    print("Same original peer returned without typing; it skipped the out-of-group rows and resumed",len(subset),flush=True)

    select("origin")
    lines=start("sourceboot")
    previous=(profile/"origin.pid").read_text().strip()
    ui.click_control("button","Disconnect")
    ui.wait("source process released",lambda:not Path("/proc",previous).exists())
    ui.click_control("button","Reconnect")
    ui.wait("source replacement PTY started",lambda:(profile/"origin.pid").read_text().strip() not in ("",previous))
    barrier=start("newboot")
    complete(barrier)
    assert not seen("origin",lines),seen("origin",lines)
    for sid in ("orphan","second"):
        assert 0<len(seen(sid,lines))<len(lines) and lines[-1] not in seen(sid,lines)
    print("Disconnected source stopped all old deliveries; new source started a fresh reviewed paste",flush=True)


if __name__=="__main__":
    run_private(exercise,__doc__)
