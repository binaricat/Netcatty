"""Split a background Telnet pane by its own menu, and verify the actual destination sockets."""
import importlib.util
import json
from pathlib import Path
import re
from native_x11 import native_window, run_private


def exercise(binary, profile):
    spec = importlib.util.spec_from_file_location("menu_telnet", Path(__file__).with_name("remote-copy-telnet-x11.py"))
    telnet = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(telnet)
    streams = []
    with telnet.service(streams, query_cursor=True) as (port_a, left), telnet.service(streams, query_cursor=True) as (port_b, right):
        hosts = []
        panes = {}
        children = []
        for name, port in [("left", port_a), ("right", port_b)]:
            sid = name + "-session"
            hosts.append({"id":name,"label":name,"protocol":"telnet","hostname":"127.0.0.1",
                          "port":port,"telnetPort":port,"username":"","os":"linux","tags":[]})
            panes[sid] = {"tabId":sid,"title":name,"hostId":name,"address":"127.0.0.1","protocol":"telnet","port":port}
            children.append({"type":"pane","id":name+"-pane","sessionId":sid})
        (profile/"vault.json").write_text(json.dumps({"schemaVersion":1,"payload":{
            "hosts":hosts,"keys":[],"snippets":[],"syncedAt":0}}))
        workspace = {"explicitWorkspace":True,"customName":"Two endpoints","viewMode":"split",
                     "root":{"type":"split","id":"root","direction":"horizontal","children":children,"sizes":[.5,.5]},
                     "panes":panes,"focusedSessionId":"right-session"}
        (profile/"session-restore.json").write_text(json.dumps({"tabs":[{
            "tabId":"two","title":"Two endpoints","protocol":"telnet","address":"127.0.0.1","hostId":"right"}],
            "workspaces":{"two":workspace},"activeTabId":"two","savedAtMs":0}))
        with native_window(binary) as ui:
            def acknowledged(endpoints, count):
                return len(endpoints)==count and all(re.search(rb"\x1b\[\d+;\d+R", stream) for stream in endpoints)

            def send(x, y, token, socket):
                ui.click(x,y)
                ui.type_text(token)
                ui.key("Return")
                ui.wait("distinct Telnet stream received "+token,lambda:token.encode() in socket)
                assert all(token.encode() not in other for other in streams if other is not socket)

            ui.wait("both terminals answered their server cursor queries",lambda:acknowledged(left,1) and acknowledged(right,1))
            send(950,300,"right-before",right[0])
            ui.open_menu(280,300,"Split Down")
            ui.click_control("menu item","Split Down")
            ui.wait("a second terminal on the left endpoint",lambda:acknowledged(left,2))
            assert len(right)==1
            send(240,680,"left-clone",left[1])
            send(240,280,"left-source",left[0])
            send(980,300,"right-survivor",right[0])
            ui.open_menu(240,680,"Close terminal")
            ui.key("End")
            ui.key("Return")
            send(240,680,"left-still-open",left[0])
            send(980,680,"right-still-open",right[0])
            print("Terminals used two independent ports.",len(left),"connections on the clicked endpoint and",len(right),"on its peer; both source sockets survived.",flush=True)


if __name__=="__main__":
    run_private(exercise,__doc__)
