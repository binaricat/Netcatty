#!/usr/bin/env python3
import json
import os
from pathlib import Path
import signal
import sys
import time


def record(value):
    with Path("trace.jsonl").open("a") as log:
        print(json.dumps(value), file=log)


def receive():
    value = json.loads(sys.stdin.readline())
    record(value)
    return value


def send(**fields):
    print(json.dumps({"jsonrpc": "2.0", **fields}), flush=True)


def update(session, kind, **fields):
    send(method="session/update", params={
        "sessionId": session,
        "update": {"sessionUpdate": kind, **fields},
    })


def text(session, value, kind="agent_message_chunk"):
    update(session, kind, content={"type": "text", "text": value})


def run():
    Path("pid").write_text(str(os.getpid()))
    mode = Path("mode").read_text()
    sid = "fixture-" + mode
    init = receive()
    assert init["method"] == "initialize"
    if mode == "hung-init":
        time.sleep(20)
    if mode == "bad-json":
        print("not JSON", flush=True)
        return
    if mode == "oversize":
        sys.stdout.write("x" * (10 * 1024 * 1024 + 1))
        return
    if mode == "bad-version":
        send(id=init["id"], result={"protocolVersion": 9})
        return
    caps = {}
    if mode == "native":
        caps = {"sessionCapabilities": {"resume": {}}, "loadSession": True}
    if mode == "load-only":
        caps = {"loadSession": True}
    if mode == "unsupported":
        caps = {"loadSession": False}
    send(id=init["id"], result={"protocolVersion": 1, "agentCapabilities": caps})
    new = receive()
    if mode in ("expired", "grok-load", "broken"):
        assert new["method"] == "session/resume"
        if mode == "broken":
            send(id=999, result={})
            return
        send(id=new["id"], error={"code": -32601, "message": "unknown method"})
        new = receive()
        assert new["method"] == "session/load"
        if mode == "expired":
            send(id=new["id"], error={"code": -32001, "message": "not found"})
            new = receive()
    if mode in ("native", "load-only", "grok-load"):
        assert new["method"] == ("session/resume" if mode == "native" else "session/load")
        assert new["params"]["sessionId"] == "prior"
    else:
        assert new["method"] == "session/new"
    if mode == "missing-session":
        send(id=new["id"], result={})
        return
    text(sid, "old replay")
    if mode == "native":
        sid = "prior"
        send(id=new["id"], result={})
    elif mode == "grok-load":
        send(id=new["id"], result={"session_id": sid})
    else:
        send(id=new["id"], result={"sessionId": sid})
    prompt = receive()
    assert prompt["method"] == "session/prompt"
    assert prompt["params"]["sessionId"] == sid
    packet = prompt["params"]["prompt"]
    prefix = "protected history\n\n" if mode in ("unsupported", "expired", "agy-unknown") else ""
    assert packet == [{"type": "text", "text": prefix + "question " + mode}]
    text("another-session", "foreign")
    text(sid, "thinking", "agent_thought_chunk")
    text(sid, "one ")
    if mode.startswith("qa-"):
        from question_peer import exercise
        exercise(mode, sid, send, receive, text)
    if mode == "exit":
        sys.exit(17)
    if mode == "eof":
        return
    if mode == "error":
        send(id=prompt["id"], error={"code": -32001, "message": "fixture error"})
        return
    if mode == "wrong-id":
        send(id=99, result={"stopReason": "end_turn"})
        return
    if mode in ("denied", "foreign", "cancel"):
        send(id="permission", method="session/request_permission", params={
            "sessionId": "another-session" if mode == "foreign" else sid,
            "toolCall": {"toolCallId": "demo"},
            "options": [{"kind": "reject_once", "optionId": "no"}],
        })
        assert receive()["result"]["outcome"] == {"outcome": "selected", "optionId": "no"}
    if mode in ("cancelled", "denied", "foreign"):
        send(id=prompt["id"], result={"stopReason": "cancelled"})
        return
    if mode in ("cancel", "stubborn", "closed"):
        signal.signal(signal.SIGTERM, signal.SIG_IGN)
        if mode == "stubborn":
            child = os.fork()
            if child == 0:
                time.sleep(20)
                os._exit(0)
            Path("descendant").write_text(str(child))
        Path("ready").touch()
        assert receive() == {"jsonrpc": "2.0", "method": "session/cancel",
                             "params": {"sessionId": sid}}
        if mode == "stubborn":
            time.sleep(20)
        return
    if mode == "requests":
        for index, method in enumerate(("session/request_permission", "fs/read_text_file",
                                        "fs/write_text_file", "terminal/create", "tools/call")):
            params = {"sessionId": sid, "options": [{"kind": "allow_once", "optionId": "yes"}],
                      "toolCall": {"toolCallId": "demo"}}
            send(id=3 if index == 0 else str(index), method=method, params=params)
            receive()
    update(sid, "tool_call", toolCallId="demo", title="preview", rawInput={"demo": True})
    update(sid, "tool_call_update", toolCallId="demo", status="completed", rawOutput="simulated")
    text(sid, "two " + mode)
    send(id=prompt["id"], result={"stopReason": "end_turn", "usage": {"inputTokens": 7, "outputTokens": 3, "cachedReadTokens": 2, "thought_tokens": 1, "totalTokens": 10}})


run()
