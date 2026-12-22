const test = require("node:test");
const assert = require("node:assert/strict");
const { runGrokAcpTurn, handleGrokAcpMessage } = require("./grokAcpDriver.cjs");

const advertised = {
  currentModeId: "plan",
  availableModes: [{ id: "plan", name: "Planning" }, { id: "default", name: "Agent" }],
};

async function exercise({ modes, answer, permissionMode = "confirm", chooseGrokMode = true, rejectSet = false, abortOnAnswer = false }) {
  const calls = [];
  const errors = [];
  const controller = new AbortController();
  let form;
  await runGrokAcpTurn({
    binPath: "grok", resumeSessionId: "chat", permissionMode, chooseGrokMode,
    prompt: "Continue", signal: controller.signal,
    emitter: { sessionId() {}, emitDone() {}, emitError: error => errors.push(error) },
    requestUserForm: async request => {
      form = request;
      if (abortOnAnswer) controller.abort();
      return answer;
    },
    rpcClientFactory: ({ state, emitter }) => ({
      async request(method, params) {
        calls.push([method, params]);
        if (method === "session/resume") {
          for (const [sessionId, currentModeId] of [["chat", "plan"], ["different", "ask"]]) {
            handleGrokAcpMessage({ method: "session/update", params: { sessionId, update: {
              sessionUpdate: "current_mode_update", currentModeId,
            } } }, { state, emitter, pending: new Map() });
          }
          return { modes };
        }
        if (method === "session/set_mode" && rejectSet) throw new Error("Mode rejected");
        return {};
      },
    }),
  });
  return { form, calls, methods: calls.map(call => call[0]), errors };
}

test("resumed Grok plan switches using an offered mode before the prompt", async () => {
  const { calls, methods, form, errors } = await exercise({ modes: advertised, answer: { mode: "default" } });
  assert.deepEqual(errors, []);
  assert.match(form.message, /Planning/);
  assert.equal(form.requestedSchema.properties.mode.default, "plan");
  assert.deepEqual(form.requestedSchema.properties.mode.oneOf.map(option => option.const), ["plan", "default"]);
  assert.deepEqual(methods.slice(-2), ["session/set_mode", "session/prompt"]);
  assert.deepEqual(calls.at(-2)[1], { sessionId: "chat", modeId: "default" });
});

test("Grok without a mode catalog uses canonical IDs and only its own current-mode update", async () => {
  const { form, methods } = await exercise({ answer: { mode: "ask" } });
  assert.deepEqual(form.requestedSchema.properties.mode.oneOf.map(option => option.const), ["default", "plan", "ask"]);
  assert.equal(form.requestedSchema.properties.mode.default, "plan");
  assert.ok(methods.includes("session/prompt"));
});

test("normal sends leave the Grok mode alone", async () => {
  const { form, methods } = await exercise({ chooseGrokMode: false });
  assert.equal(form, undefined);
  assert.equal(methods.includes("session/set_mode"), false);
  assert.ok(methods.includes("session/prompt"));
});

test("cancellation, unoffered choices and Observer escalation cannot submit a prompt", async () => {
  for (const [permissionMode, answer] of [["auto", undefined], ["confirm", { mode: "ask" }], ["Observer", { mode: "default" }]]) {
    const { methods, form, errors } = await exercise({ modes: advertised, permissionMode, answer });
    assert.equal(methods.includes("session/set_mode"), false);
    assert.equal(methods.includes("session/prompt"), false);
    assert.equal(errors.length, 1);
    if (permissionMode === "Observer") assert.deepEqual(form.requestedSchema.properties.mode.oneOf.map(option => option.const), ["plan"]);
  }
});

test("Grok failure to switch and Stop after choosing cannot silently send in the old mode", async () => {
  const rejected = await exercise({ modes: advertised, answer: { mode: "default" }, rejectSet: true });
  assert.equal(rejected.methods.includes("session/prompt"), false);
  assert.match(rejected.errors[0], /Mode rejected/);
  const stopped = await exercise({ modes: advertised, answer: { mode: "default" }, abortOnAnswer: true });
  assert.equal(stopped.methods.includes("session/set_mode"), false);
  assert.equal(stopped.methods.includes("session/prompt"), false);
});
