"""Exercise the real Catty panel with offline Vault chat records in two workspaces."""
import json

from native_x11 import native_window, run_private


WORK = "work-chat"
OTHER = "other-work"
OLDER = "older"
NEWER = "newer"
LOST = "dangling"
MAP = "netcatty_ai_active_session_map_v1"
COMPOSER = "Message Catty Agent — @ to include context, / for commands"


def seed(profile):
    def chat(key, scope, time):
        return {"id": key, "title": key.title(), "scope": scope, "createdAt": time, "updatedAt": time,
                "agentId": "catty", "messages": [
                    {"id": key + "-first", "role": "user", "content": key + " first", "timestamp": time},
                    {"id": key + "-last", "role": "user", "content": key + " last", "timestamp": time + 1}]}
    workspace = {"type": "workspace", "targetId": WORK}
    histories = [chat(OLDER, workspace, 10), chat(NEWER, {"type": "terminal", "targetId": "last-pane"}, 20),
                 {**chat(LOST, {"type": "terminal", "targetId": "retired"}, 30), "scopeDangling": True}]
    vault = profile / "vault.json"
    vault.write_text(json.dumps({"schemaVersion": 1, "payload": {
        "hosts": [], "keys": [], "snippets": [], "syncedAt": 0, "aiSessions": histories}}))
    settings = profile / "settings.json"
    settings.write_text(json.dumps({"settings": {"terminalSettings": {"disconnectedNoticeMode": "dialog"}}}))
    tabs = [{"tabId": key, "title": key, "protocol": "local", "address": "localhost"} for key in (WORK, OTHER)]
    sid = "last-pane"
    ws = {"explicitWorkspace": True, "customName": WORK, "anchorChatId": OLDER, "viewMode": "focus",
          "focusedSessionId": sid, "focusSessionOrder": [sid],
          "root": {"type": "pane", "id": "last", "sessionId": sid},
          "panes": {sid: {**tabs[0], "tabId": sid, "title": "Local", "localShell": "/bin/sh"}}}
    empty = {"explicitWorkspace": True, "customName": OTHER, "anchorChatId": LOST, "viewMode": "split",
             "root": {"type": "split", "id": "empty", "direction": "horizontal", "children": [], "sizes": []}, "panes": {}}
    restore = profile / "session-restore.json"
    restore.write_text(json.dumps({"activeTabId": WORK, "tabs": tabs,
                                  "workspaces": {WORK: ws, OTHER: empty}, "savedAtMs": 0}))
    return restore, settings, vault


def exercise(binary, profile):
    restore, settings, vault = seed(profile)

    def workspaces():
        return json.loads(restore.read_text())["workspaces"]

    def anchor():
        return workspaces()[WORK].get("anchorChatId")

    def records():
        return {r["id"]: r for r in json.loads(vault.read_text())["payload"]["aiSessions"]}

    def open_panel(ui):
        ui.control("frame", WORK)
        if not ui.find("button", "Session history"):
            ui.click_control("button", "AI Assistant")
        ui.control("button", "Session history")

    def select(ui, label):
        ui.click_control("button", "Session history")
        ui.click_control("button", label)
        ui.wait("history drawer dismissed", lambda: not ui.find("button", label))

    def editor(ui):
        return ui.control("entry", COMPOSER)

    def undo(ui, expected_text):
        ui.click_control("button", "Undo last turn")
        ui.wait("undo restored the displayed chat's own last message", lambda:
                ui.atspi.Text.get_text(editor(ui), 0, -1) == expected_text)

    with native_window(binary) as ui:
        open_panel(ui)
        undo(ui, "older last")
        branch = ui.wait("an offline branch of the anchored chat became the saved workspace anchor", lambda:
                         anchor() if anchor() not in (None, OLDER) else None)
        assert [m["content"] for m in records()[branch]["messages"]] == ["older first"]
        select(ui, NEWER.title())
        ui.wait("selected history row pinned", lambda: anchor() == NEWER)
        ui.click_control("button", "New Chat")
        assert anchor() == NEWER and len(records()) == 4
        selected = json.loads(settings.read_text())["localUi"][MAP]
        assert selected["workspace:" + WORK] is None
        select(ui, NEWER.title())
        assert records()[NEWER]["scope"]["type"] == "terminal"
        # The last terminal is real. Closing it must not dispose its explicit workspace or Catty.
        ui.click(480, 390)
        ui.type_text("exit 17")
        ui.key("Return")
        ui.click_control("button", "Close session")
        ui.control(None, "No terminals in this workspace")
        ui.wait("empty workspace retained last real chat", lambda:
                anchor() == NEWER and not workspaces()[WORK]["panes"] and not ui.pty_masters())
        assert records()[NEWER]["scope"] == {"type": "workspace", "targetId": WORK}
        ui.request_close()
        ui.process.wait(timeout=10)
    # Isolate workspace restore from the independent local active selection map.
    disk = json.loads(settings.read_text())
    disk["localUi"].pop(MAP, None)
    settings.write_text(json.dumps(disk))
    with native_window(binary) as ui:
        open_panel(ui)
        undo(ui, "newer last")
        ui.wait("restored empty workspace permits a new branch", lambda: anchor() not in (NEWER, None))
        assert not ui.pty_masters()
        print("Anchored older chat outranked recent history; opening a row and an offline branch updated the anchor. "
              "New Chat kept the last anchor; closing the last live PTY and restarting recovered its chat.", flush=True)
        # Panel commands below are local. The dangling row was previously pinned in a hidden workspace.
        for cmd in ("/chats", "/rebind 1"):
            ui.click_control("entry", COMPOSER)
            ui.key("ctrl+a")
            ui.type_text(cmd)
            ui.key("Return")
        ui.wait("rebind pinned destination and cleared hidden workspace", lambda:
                anchor() == LOST and not workspaces()[OTHER].get("anchorChatId"))
        assert records()[LOST]["scope"]["targetId"] == WORK
        print("Local /rebind cleared the hidden workspace anchor and pinned its empty destination.", flush=True)

    # A member can have resumed a conversation belonging to an older, closed terminal.
    # Detaching preserves the live member selection and closing that separate tab clears it.
    seed(profile)
    chats = json.loads(vault.read_text())
    record = next(row for row in chats["payload"]["aiSessions"] if row["id"] == NEWER)
    record["scope"]["targetId"] = "former-owner"
    vault.write_text(json.dumps(chats))
    pref = json.loads(settings.read_text())
    pref["localUi"] = {MAP: {"workspace:" + WORK: NEWER, "terminal:last-pane": NEWER}}
    settings.write_text(json.dumps(pref))
    with native_window(binary) as ui:
        open_panel(ui)
        ui.control("button", "Undo last turn")
        ui.open_menu(153, 22, "Detach Local")
        ui.click_control("menu item", "Detach Local")
        ui.wait("detached last pane stayed alive under its own tab", lambda:
                not workspaces()[WORK]["panes"] and len(ui.pty_masters()) == 1
                and json.loads(restore.read_text())["activeTabId"] not in (WORK, OTHER))
        selected = json.loads(settings.read_text())["localUi"][MAP]
        assert selected["terminal:last-pane"] == NEWER and selected["workspace:" + WORK] is None, selected
        assert records()[NEWER]["scope"] == {"type": "terminal", "targetId": "former-owner"}
        assert anchor() == NEWER
        ui.key("ctrl+shift+w")
        ui.wait("whole detached tab closed", lambda:
                not ui.pty_masters() and len(json.loads(restore.read_text())["tabs"]) == 2)
        assert not json.loads(settings.read_text())["localUi"][MAP].get("terminal:last-pane")
        print("Detaching a resumed terminal preserved its chat and live PTY. Closing its separate tab "
              "removed the terminal pointer and kept both workspaces.", flush=True)


if __name__ == "__main__":
    run_private(exercise, "usage: workspace-chat-anchor-x11.py /path/to/netcatty-gpui")
