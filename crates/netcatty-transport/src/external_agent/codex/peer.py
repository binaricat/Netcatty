#!/usr/bin/env python3
import json
import os
from pathlib import Path
import signal
import sys
import time

root = Path(__file__).resolve().parent
mode = (root / "mode").read_text()
thread = "thread-" + mode
turn = "turn-" + mode
(root / "pid").write_text(str(os.getpid()))
assert sys.argv[1:] == ["app-server", "--stdio"]


def receive():
    message = json.loads(sys.stdin.readline())
    with (root / "wire").open("a") as out:
        print(json.dumps(message), file=out)
    return message


def send(**message):
    print(json.dumps(message, ensure_ascii=False), flush=True)


def notify(method, **fields):
    send(method=method, params={"threadId": thread, "turnId": turn, **fields})


def complete(status, **fields):
    send(method="turn/completed", params={"threadId": thread,
        "turn": {"id": turn, "status": status, **fields}})


def interrupt():
    msg = receive()
    assert msg["method"] == "turn/interrupt"
    assert msg["params"] == {"threadId": thread, "turnId": turn}
    if mode == "denied":
        send(id=msg["id"], error={"message": "refused", "code": -32000})
    elif mode == "stubborn":
        signal.signal(signal.SIGTERM, signal.SIG_IGN)
        send(id=msg["id"], result={})
        time.sleep(12)
    else:
        send(id=msg["id"], result={})
        complete("interrupted")


def run():
    init = receive()
    assert init["method"] == "initialize"
    if mode == "initializing":
        (root / "ready").touch()
        sys.stdin.read()
        return
    if mode == "malformed":
        print("not json", flush=True)
        return
    send(id=init["id"], result={"userAgent": "synthetic"})
    assert receive() == {"method": "initialized", "params": {}}
    start = receive()
    if mode == "resume":
        assert start["method"] == "thread/resume"
        assert start["params"]["threadId"] == thread
        assert start["params"].get("excludeTurns") is True
    elif mode == "resume-legacy":
        assert start["method"] == "thread/resume"
        assert start["params"].get("excludeTurns") is True
        send(id=start["id"], error={"code": -32602, "message": "unknown field `excludeTurns`"})
        start = receive()
        assert start["method"] == "thread/resume"
        assert "excludeTurns" not in start["params"]
        assert start["params"]["threadId"] == thread
    else:
        assert start["method"] == "thread/start"
    if mode == "missing":
        send(id=start["id"], result={"thread": {}})
        return
    send(id=start["id"], result={"thread": {"id": thread}})
    begin = receive()
    assert begin["method"] == "turn/start" and begin["params"]["threadId"] == thread
    assert begin["params"]["input"] == [{"type": "text", "text": "question " + mode, "text_elements": []}]
    if mode == "rpc":
        send(id=begin["id"], error={"code": -32001, "message": "turn error"})
        return
    if mode == "pending":
        (root / "ready").touch()
        time.sleep(.12)
    if mode == "race":
        send(method="turn/started", params={"threadId": thread, "turn": {"id": turn}})
        notify("item/agentMessage/delta", itemId="early", delta="early:")
    send(id=begin["id"], result={"turn": {"id": turn, "status": "inProgress"}})
    if mode == "pending":
        interrupt()
        return
    if mode == "foreign":
        notify("item/agentMessage/delta", threadId="foreign", itemId="a", delta="wrong-thread")
        notify("item/agentMessage/delta", turnId="foreign", itemId="a", delta="wrong-turn")
        send(method="turn/completed", params={"threadId": thread, "turn": {"id": "foreign", "status": "completed"}})
    notify("item/reasoning/summaryTextDelta", itemId="r", delta="plan")
    notify("item/completed", item={"id": "r", "type": "reasoning", "summary": ["plan", "next"]})
    notify("item/agentMessage/delta", itemId="a", delta="猫")
    if mode in ("exit", "eof"):
        sys.exit(17 if mode == "exit" else 0)
    if mode in ("cancel", "denied", "stubborn"):
        (root / "ready").touch()
        interrupt()
        return
    if mode == "failed":
        complete("failed", error={"message": "fixture failure"})
        return
    if mode == "retry":
        notify("error", error={"message": "fixture issue"}, willRetry=True)
    if mode == "steer":
        last_id = begin["id"]
        for text in ("rejected correction", "accepted correction"):
            steer = receive()
            assert steer["method"] == "turn/steer"
            assert steer["id"] > last_id
            assert steer["params"] == {
                "threadId": thread, "expectedTurnId": turn,
                "input": [{"type": "text", "text": text, "text_elements": []}],
            }
            last_id = steer["id"]
            if text == "rejected correction":
                send(id=last_id, error={"code": -32602, "message": "unavailable"})
            else:
                send(id="approval-before-steer", method="item/commandExecution/requestApproval",
                     params={"threadId": thread, "turnId": turn})
                send(id=999, result={"turnId": turn})
                send(id=last_id, result={"turnId": turn})
                approval = receive()
                assert approval == {"id": "approval-before-steer", "result": {"decision": "decline"}}
    if mode == "requests":
        for index, method in enumerate(("item/commandExecution/requestApproval",
                "item/fileChange/requestApproval", "item/permissions/requestApproval",
                "item/tool/requestUserInput", "item/tool/call", "fs/readFile", "terminal/create")):
            send(id=str(index) if index else 3, method=method, params={
                "threadId": thread, "turnId": turn, "itemId": "demo",
                "permissions": {"network": {"enabled": True}}})
            receive()
    notify("item/completed", item={"id": "a", "type": "agentMessage", "text": "猫 " + mode})
    notify("item/completed", item={"id": "b", "type": "agentMessage", "text": "!"})
    notify("thread/tokenUsage/updated", tokenUsage={
        "total": {"inputTokens": 999}, "last": {"inputTokens": 10, "cachedInputTokens": 2,
        "outputTokens": 3, "reasoningOutputTokens": 1, "totalTokens": 13}})
    complete("completed")


run()
