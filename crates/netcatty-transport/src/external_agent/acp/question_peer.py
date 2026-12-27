# Executed only by the local ACP test peer. No sockets or model calls.
def exercise(mode, sid, send, receive, text):
    native = dict(sessionId=sid, toolCallId="tool-1", inputType="question",
                  schema={"questions": [
                      {"id": "q_0", "question": "Target?", "options": [
                          {"label": "qa", "description": "sandbox"}, {"label": "prod"}]},
                      {"id": "q_1", "question": "Files?", "multiSelect": True,
                       "options": [{"label": "A"}, {"label": "B"}]},
                      {"id": "q_2", "question": "Reason?"}]})
    form = dict(sessionId=sid, mode="form", message="Choose",
                _meta={"codebuddy.ai": {"elicitationId": "row"}},
                requestedSchema={"type": "object", "required": ["count", "ok", "env"], "properties": {
                    "count": {"type": "integer", "minimum": 1, "maximum": 4},
                    "env": {"type": "array", "items": {"anyOf": [{"const": "dev", "title": "QA"}]}},
                    "ok": {"type": "boolean", "default": False}}})

    def request(key, payload, method="_codebuddy.ai/question"):
        send(id=key, method=method, params=payload)
        result = receive()
        assert result["id"] == key
        return result["result"]

    assert request("foreign", dict(native, sessionId="other")) == {"outcome": "cancelled"}
    assert request("bad", dict(native, schema={"questions": []})) == {"outcome": "cancelled"}
    assert request("link", dict(form, mode="url"), "elicitation/create") == {"action": "cancel"}
    if mode in ("qa-plan", "qa-grok"):
        method = "_x.ai/exit_plan_mode"
        plan = dict(sessionId=sid, toolCallId="review", planContent="inspect")
        assert request("other", dict(plan, sessionId="foreign"), method) == {"outcome": "cancelled"}
        assert request("review", plan, method)["outcome"] == ("approved" if mode == "qa-plan" else "cancelled")
        assert request("reject", dict(plan, toolCallId="second", planContent="change"), method)["outcome"] == "cancelled"
        if mode == "qa-plan":
            return
    if mode == "qa-grok":
        method = "_x.ai/ask_user_question"
        questions = [dict((k, v) for k, v in q.items() if k != "id")
                     for q in native["schema"]["questions"]]
        payload = dict(sessionId=sid, toolCallId="tool", questions=questions)
        assert request("wrong", dict(payload, sessionId="other"), method) == {"outcome": "cancelled"}
        assert request("dup", dict(payload, questions=questions*2), method) == {"outcome": "cancelled"}
        assert request("answer", payload, method) == {
            "outcome": "accepted", "answers": {"Target?": ["qa"], "Files?": ["B", "A"], "Reason?": ["Other"]},
            "annotations": {"Reason?": {"notes": "short explanation"}}}
        send(id="answer", method=method, params=payload)
        assert request("skip", payload, method) == {"outcome": "cancelled"}
        permission = dict(sessionId=sid, toolCall={"toolCallId": "tool"}, options=[
            {"optionId": "yes", "kind": "allow_once"}, {"optionId": "no", "kind": "reject_once"}])
        assert request("perm", permission, "session/request_permission")["outcome"]["optionId"] == "no"
        return
    if mode == "qa-native":
        reply = request("valid", native)
        assert reply == {"outcome": "submitted", "answers": {
            "q_0": "qa", "q_1": ["B", "A"], "q_2": "short explanation"}}
        assert request("skip", native) == {"outcome": "cancelled"}
    else:
        assert request("disabled", native) == {"outcome": "cancelled"}
    if mode in ("qa-off", "qa-generic"):
        assert request("off", form, "elicitation/create") == {"action": "cancel"}
        return
    if mode == "qa-invalid":
        assert request("invalid", form, "elicitation/create") == {"action": "cancel"}
        return
    assert request("form", form, "elicitation/create") == {
        "action": "accept", "content": {"count": 2, "env": ["dev"], "ok": False}}
    assert request("decline", form, "elicitation/create") == {"action": "decline"}
    send(id="withdraw", method="elicitation/create", params=form)
    text(sid, "live")
    for key, session in [("row", "other"), ("foreign", sid), ("row", sid)]:
        send(method="elicitation/complete", params={"elicitationId": key, "sessionId": session})
    assert receive() == {"jsonrpc": "2.0", "id": "withdraw", "result": {"action": "cancel"}}
