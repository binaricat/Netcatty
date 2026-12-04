const test = require("node:test");
const assert = require("node:assert/strict");
const { createAgentFormBroker } = require("./agentFormBroker.cjs");
const { replyToGrokQuestion } = require("./grokQuestion.cjs");
const { buildCodebuddyCanUseTool, buildCodebuddyQueryOptions } = require("./codebuddyDriver.cjs");

test("CodeBuddy opt-in offers a native question without auto-approval or tool grants", async () => {
  const input = { questions: [{ question: "Which color?", options: [{ label: "Blue" }, { label: "Green" }] }] };
  const auto = buildCodebuddyCanUseTool({ permissionMode: "auto" });
  assert.equal((await auto("AskUserQuestion", input)).behavior, "deny");
  const observer = buildCodebuddyCanUseTool({
    permissionMode: "observer",
    requestUserForm: async (form, _signal, validate) => {
      assert.equal(form.source, "codebuddy-native");
      assert.equal(validate({ q0: "1" }), true);
      return { q0: "1" };
    },
  });
  assert.deepEqual(await observer("AskUserQuestion", input), {
    behavior: "allow", updatedInput: { ...input, answers: { "Which color?": "Green" } },
  });
  assert.equal((await observer("Write", {})).behavior, "deny");
  const optIn = buildCodebuddyQueryOptions({ toolIntegrationMode: "mcp", allowNativeUserQuestions: true });
  assert.deepEqual(optIn.tools, ["AskUserQuestion"]);
  assert.equal(optIn.strictMcpConfig, true);
  assert.ok(!optIn.disallowedTools.includes("AskUserQuestion"));
});

test("Grok questions display single and multiple choices and return native labels", async () => {
  let form;
  const result = await replyToGrokQuestion({
    questions: [
      { question: "Environment?", options: [{ label: "Staging" }, { label: "Sandbox" }] },
      { question: "Checks?", multiSelect: true, options: [{ label: "Unit" }, { label: "Build" }] },
      { question: "Note?" },
    ],
  }, async request => {
    form = request;
    return { q0: "1", q1: ["0", "1"], q2: "Nothing to deploy" };
  });
  assert.equal(form.requestedSchema.properties.q1.type, "array");
  assert.deepEqual(result, {
    outcome: "accepted",
    answers: { "Environment?": ["Sandbox"], "Checks?": ["Unit", "Build"], "Note?": ["Other"] },
    annotations: { "Note?": { notes: "Nothing to deploy" } },
  });
});

test("malformed, missing or unrecognized answers never become approvals", async () => {
  const request = { questions: [{ question: "__proto__", options: [{ label: "Safe" }] }] };
  assert.deepEqual(await replyToGrokQuestion(request, async () => ({ q0: "1" })), { outcome: "cancelled" });
  assert.deepEqual(await replyToGrokQuestion(request, async () => undefined), { outcome: "cancelled" });
  assert.equal(Object.hasOwn((await replyToGrokQuestion(request, async () => ({ q0: "0" }))).answers, "__proto__"), true);
});

test("Grok validates raw text before masking can expand a valid response", async () => {
  const result = await replyToGrokQuestion({ questions: [{ question: "Note?" }] },
    async (_form, validateContent) => {
      assert.equal(validateContent({ q0: " \t " }), false);
      assert.equal(validateContent({ q0: "x".repeat(2001) }), false);
      assert.equal(validateContent({ q0: "x".repeat(1991) + " 10.0.0.1" }), true);
      return { q0: "x".repeat(1991) + " [NC_IP_token]" };
    });
  assert.equal(result.outcome, "accepted");
  assert.match(result.annotations["Note?"].notes, /\[NC_IP_token\]$/);
});

test("form replies belong to the originating renderer, and an aborted form settles once", async () => {
  const broker = createAgentFormBroker();
  const events = [];
  const sender = { id: 1 };
  const controller = new AbortController();
  const req = { sender, chatSessionId: "chat", signal: controller.signal,
    emitter: { emitEvent: event => events.push(event) } };
  const answer = broker.request({ source: "grok" }, req);
  const id = events[0].elicitationId;
  assert.equal(broker.respond(id, { id: 2 }, "accept", { q0: "0" }), false);
  controller.abort();
  assert.equal(await answer, undefined);
  assert.equal(broker.respond(id, sender, "accept", {}), false);
  assert.equal(events[1].notification.elicitationId, id);
  assert.equal(events.length, 2);
});
