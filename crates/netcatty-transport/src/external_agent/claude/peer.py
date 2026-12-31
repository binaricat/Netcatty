#!/usr/bin/python3
import json
import os
import signal
import sys
import time
from pathlib import Path


def frames(mode):
    session = "session-" + mode
    init = dict(type="system", subtype="init", session_id=session)
    done = dict(type="result", subtype="success", is_error=False, session_id=session, result="snapshot")

    def delta(value, field="text"):
        return dict(type="stream_event", session_id=session, parent_tool_use_id=None, event=dict(
            type="content_block_delta", delta={"type": field + "_delta", field: value}))

    if mode != "missing":
        yield init
    if mode == "requests":
        yield dict(type="control_request", request_id="p", request=dict(
            subtype="can_use_tool", tool_name="Synthetic", tool_use_id="tid", input={}))
        yield dict(type="control_request", request_id="u", request=dict(subtype="unsupported"))
    if mode == "foreign":
        yield dict(delta("wrong-session"), session_id="wrong")
        yield dict(done, session_id="wrong")
    if mode == "tool":
        yield dict(type="assistant", session_id=session, message=dict(content=[
            dict(type="tool_use", name="Synthetic", id="tid", input={})]))
    if mode == "nested":
        yield dict(delta("tool output"), parent_tool_use_id="tid")
    if mode == "assistant_error":
        yield dict(type="assistant", session_id=session, error="server_error", message=dict(content=[]))
    if mode != "empty":
        yield delta("plan", "thinking")
        yield delta("猫")
        yield delta(" " + mode)
        yield dict(type="assistant", session_id=session, message=dict(content=[
            dict(type="text", text="猫 " + mode)]))
    if mode in ("failed", "error"):
        yield dict(done, subtype="error_during_execution" if mode == "failed" else "success",
                   is_error=True, errors=["synthetic failure"])
    elif mode not in ("cancel", "stubborn", "exit", "eof", "invalid"):
        if mode == "usage":
            done["usage"] = dict(input_tokens=4, cache_read_input_tokens=5,
                                 cache_creation_input_tokens=1, output_tokens=2)
        yield done


if len(sys.argv) == 3 and sys.argv[1] == "--frames":
    print(json.dumps(list(frames(sys.argv[2]))))
    sys.exit()

mode = Path("mode").read_text()
Path("pid").write_text(str(os.getpid()))
assert not any(key in os.environ for key in ("LD_PRELOAD", "NODE_OPTIONS", "DYLD_INSERT_LIBRARIES"))
wire = open("wire", "w", buffering=1)


def read():
    v = json.loads(input())
    print(json.dumps(v), file=wire)
    return v


def send(v):
    print(json.dumps(v), flush=True)


print(json.dumps(sys.argv[1:]), file=wire)
v = read()
if mode in ("second", "mismatch", "rejected", "requests"):
    for _ in range(2):
        send(dict(type="system", subtype="ui_invalidate", event="ui.render", session_id="startup"))
if mode == "initializing":
    Path("ready").touch()
else:
    ack = dict(subtype="success", request_id=v["request_id"], response={})
    if mode == "mismatch":
        ack["request_id"] = "wrong"
    if mode == "rejected":
        ack = dict(subtype="error", request_id=v["request_id"], error="synthetic rejection")
    send(dict(type="control_response", response=ack))
    if mode not in ("rejected", "mismatch"):
        read()
        for frame in frames(mode):
            send(frame)
            if frame["type"] == "control_request":
                read()
        if mode == "invalid":
            print("{", flush=True)
        if mode in ("exit", "eof", "invalid"):
            sys.exit(17 if mode == "exit" else 0)
        if mode == "stubborn":
            signal.signal(signal.SIGTERM, signal.SIG_IGN)
        Path("ready").touch()
for line in sys.stdin:
    print(line.strip(), file=wire)
print('"EOF"', file=wire)
if mode == "stubborn":
    time.sleep(20)
