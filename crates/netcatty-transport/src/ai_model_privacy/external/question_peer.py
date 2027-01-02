#!/usr/bin/env python3
# Local fixture. Keep only protocol frames in the temporary test directory.
import json
from pathlib import Path
import sys

acp = sys.argv[1:2] == ["acp"]


def receive():
    line = sys.stdin.readline()
    if not line:
        sys.exit(0)
    with Path("wire").open("a") as log:
        log.write(line)
    return json.loads(line)


def send(**message):
    if acp:
        message["jsonrpc"] = "2.0"
    print(json.dumps(message), flush=True)


init = receive()
if acp:
    send(id=init["id"], result={"protocolVersion": 1})
    new = receive()
    send(id=new["id"], result={"sessionId": "session"})
    prompt = receive()
    label = prompt["params"]["prompt"][0]["text"]
    send(id="ask", method="elicitation/create", params={
        "sessionId": "session", "mode": "form", "message": label,
        "requestedSchema": {"type": "object", "required": ["x-token"], "properties": {
            "x-token": {"type": "string", "title": label},
            "q_2": {"type": "string", "title": "Enter password:"},
            "choice": {"type": "string", "oneOf": [{"title": label, "const": label}]}}}})
    answer = receive()
    assert answer["result"]["action"] == "accept"
    send(id=prompt["id"], result={"stopReason": "end_turn"})
else:
    send(id=init["id"], result={"userAgent": "synthetic"})
    receive()
    start = receive()
    send(id=start["id"], result={"thread": {"id": "thread"}})
    turn = receive()
    send(id=turn["id"], result={"turn": {"id": "turn", "status": "inProgress"}})
    label = turn["params"]["input"][0]["text"]
    send(id="foreign", method="item/tool/requestUserInput", params={
        "threadId": "unrelated", "turnId": "turn", "questions": [{"id":"wrong","question":"foreign"}]})
    assert receive()["result"]["answers"] == {}
    send(id="ask", method="item/tool/requestUserInput", params={
        "threadId": "thread", "turnId": "turn", "questions": [
            {"id": "field", "isSecret": True, "header": label, "question": label,
             "options": [{"label": label, "description": label}]}]})
    answer = receive()
    assert "field" in answer["result"]["answers"]
    send(method="item/agentMessage/delta", params={"threadId": "thread", "turnId": "turn", "itemId": "m1", "delta": "ok"})
    send(method="turn/completed", params={"threadId": "thread", "turn": {"id": "turn", "status": "completed"}})
