"use strict";

const assert = require("node:assert/strict");
const { EventEmitter } = require("node:events");
const { Duplex } = require("node:stream");
const test = require("node:test");
const { setRendererFlowPaused, clearSessionFlowState } = require("../bridges/terminalFlowAck.cjs");

const {
  collapseCarriageReturns,
  createWorkerAiJobPollHandler,
  createWorkerAiJobStartHandler,
  registerWorkerAiExecHandlers,
} = require("./aiExec.cjs");
const { PROBE_OUTPUT_MARKER } = require("../bridges/ai/sessionShellKind.cjs");
const {
  trackSessionIdlePrompt,
  getSessionReadinessGeneration,
  bumpSessionReadinessGeneration,
} = require("../bridges/ai/shellUtils.cjs");

test("worker SSH exec waits for a slow interactive shell prompt before any PTY write", async () => {
  const pty = new FakePty();
  const session = { protocol: 'ssh', stream: pty, shellKind: 'posix', _promptTrackTail: '', lastIdlePrompt: '' };
  const ipcMain = createFakeIpcMain();
  registerWorkerAiExecHandlers(ipcMain, { sessions: new Map([['slow-ssh', session]]) });
  const pending = ipcMain.handlers.get('netcatty:ai:exec')(createFakeEvent(), {
    sessionId: 'slow-ssh', chatSessionId: 'slow-ssh-chat', command: 'echo ready', commandTimeoutMs: 2000,
  });
  await new Promise(resolve => setTimeout(resolve, 25));
  assert.deepEqual(pty.writes, []);
  trackSessionIdlePrompt(session, 'user@host:~$ ');
  const marker = await extractMarker(pty.writes);
  pty.emit('data', `${marker}_S\nready\n${marker}_E:0\n`);
  assert.equal((await pending).stdout, 'ready');
});

test("worker shell readiness route reports prompt state read-only", () => {
  const session = { protocol: 'ssh', stream: new FakePty(), shellKind: 'posix', _promptTrackTail: '', lastIdlePrompt: '' };
  trackSessionIdlePrompt(session, 'root@host:~# ');
  const ipcMain = createFakeIpcMain();
  registerWorkerAiExecHandlers(ipcMain, { sessions: new Map([['ssh-1', session]]) });
  const handler = ipcMain.handlers.get('netcatty:ai:shellReadiness');
  const ready = handler(createFakeEvent(), { sessionId: 'ssh-1' });
  assert.deepEqual(ready, {
    ok: true,
    found: true,
    trackedShell: true,
    freshIdlePrompt: 'root@host:~# ',
    visibleIdlePrompt: 'root@host:~# ',
    readiness: 'unknown',
    generation: getSessionReadinessGeneration(session),
    bufferedBytes: 0,
    unackedBytes: 0,
    outputPaused: false,
    transferActive: false,
  });
  assert.deepEqual(session.stream.writes, [], "readiness probe must never write to the PTY");
  assert.deepEqual(handler(createFakeEvent(), { sessionId: 'gone' }), { ok: true, found: false });
});

test("worker shell readiness route reports an active ZMODEM transfer", () => {
  const session = {
    protocol: 'ssh', stream: new FakePty(), shellKind: 'posix', _promptTrackTail: '', lastIdlePrompt: '',
    zmodemSentry: { isActive: () => true },
  };
  const ipcMain = createFakeIpcMain();
  registerWorkerAiExecHandlers(ipcMain, { sessions: new Map([['ssh-1', session]]) });
  const ready = ipcMain.handlers.get('netcatty:ai:shellReadiness')(createFakeEvent(), { sessionId: 'ssh-1' });
  assert.equal(ready.transferActive, true);
  assert.deepEqual(session.stream.writes, []);
});

test("worker can rehydrate idle readiness from the visible terminal context", () => {
  const session = { protocol: 'ssh', stream: new FakePty(), shellKind: 'posix', _promptTrackTail: '', lastIdlePrompt: '' };
  const ipcMain = createFakeIpcMain();
  registerWorkerAiExecHandlers(ipcMain, { sessions: new Map([['ssh-1', session]]) });
  const probe = ipcMain.handlers.get('netcatty:ai:shellReadiness')(createFakeEvent(), { sessionId: 'ssh-1' });
  const result = ipcMain.handlers.get('netcatty:ai:seedIdlePrompt')(createFakeEvent(), {
    sessionId: 'ssh-1',
    context: "Last login\r\n[root@k8s-10-1-64-1 ~] br0 = 10.1.64.1\n#",
    expectedGeneration: probe.generation,
  });
  assert.deepEqual(result, {
    ok: true,
    found: true,
    ready: true,
    prompt: '[root@k8s-10-1-64-1 ~] br0 = 10.1.64.1\n#',
    readiness: 'unknown',
    generation: getSessionReadinessGeneration(session),
  });
  assert.ok(result.generation > probe.generation);
  assert.deepEqual(session.stream.writes, [], "seeding readiness must never write to the PTY");
});

test("worker can seed an A-only prompt after its boundary has been evicted", () => {
  const session = { protocol: 'ssh', stream: new FakePty(), shellKind: 'posix' };
  trackSessionIdlePrompt(session, '\x1b]133;A\x07' + 'x'.repeat(4200));
  const ipcMain = createFakeIpcMain();
  registerWorkerAiExecHandlers(ipcMain, { sessions: new Map([['a-only', session]]) });
  const probe = ipcMain.handlers.get('netcatty:ai:shellReadiness')(createFakeEvent(), { sessionId: 'a-only' });
  assert.equal(probe.freshIdlePrompt, '');
  assert.equal(probe.readiness, 'unknown');
  const result = ipcMain.handlers.get('netcatty:ai:seedIdlePrompt')(createFakeEvent(), {
    sessionId: 'a-only', context: 'root@pve:~# ', expectedGeneration: probe.generation,
  });
  assert.equal(result.ready, true);
  assert.equal(result.prompt, 'root@pve:~# ');
  assert.equal(session.osc133Ready, true);
  assert.deepEqual(session.stream.writes, []);
});

test("worker seed reconciles local OSC epochs and invalidates snapshots taken before the shell change", () => {
  let foreground = { tpgid: 100, comm: 'bash', isInteractiveShell: true };
  const session = {
    protocol: 'local', pty: new FakePty(), shellKind: 'posix',
    _inspectForegroundShell: () => foreground,
  };
  trackSessionIdlePrompt(session, '\x1b]133;A\x07root@pve:~# \x1b]133;B\x07\x1b]133;C\x07\r\n');
  const ipcMain = createFakeIpcMain();
  registerWorkerAiExecHandlers(ipcMain, { sessions: new Map([['local', session]]) });
  const probe = () => ipcMain.handlers.get('netcatty:ai:shellReadiness')(createFakeEvent(), { sessionId: 'local' });
  const seed = generation => ipcMain.handlers.get('netcatty:ai:seedIdlePrompt')(createFakeEvent(), {
    sessionId: 'local', context: '# root @ pve in ~ [16:51:18]\n$ ', expectedGeneration: generation,
  });
  const busy = probe();
  assert.equal(busy.readiness, 'busy');
  foreground = { tpgid: 200, comm: 'zsh', isInteractiveShell: false }; // zsh -c 'sleep 10'
  assert.equal(seed(busy.generation).ready, false);
  assert.equal(session.osc133Ready, false);
  foreground = { tpgid: 200, comm: 'zsh', isInteractiveShell: true };
  const stale = seed(busy.generation);
  assert.equal(stale.stale, true);
  assert.equal(stale.ready, false);
  assert.equal(session.osc133Ready, null);
  const result = seed(probe().generation);
  assert.equal(result.ready, true);
  assert.equal(result.prompt, '# root @ pve in ~ [16:51:18]\n$ ');
  assert.deepEqual(session.pty.writes, []);
});

test("cancelling during live-shell probe after seeding multiline JumpServer prompt finishes on CR+EL redraw", async () => {
  const pty = new FakePty();
  const session = { protocol: 'ssh', stream: pty, shellKind: 'posix', _promptTrackTail: '', lastIdlePrompt: '' };
  const ipcMain = createFakeIpcMain();
  registerWorkerAiExecHandlers(ipcMain, { sessions: new Map([['jump-ssh', session]]) });

  const probe = ipcMain.handlers.get('netcatty:ai:shellReadiness')(createFakeEvent(), { sessionId: 'jump-ssh' });
  const seeded = ipcMain.handlers.get('netcatty:ai:seedIdlePrompt')(createFakeEvent(), {
    sessionId: 'jump-ssh',
    context: "Last login\n[root@k8s-10-1-64-1 ~] br0 = 10.1.64.1\n# ",
    expectedGeneration: probe.generation,
  });
  assert.equal(seeded.ready, true);
  assert.equal(seeded.prompt, "[root@k8s-10-1-64-1 ~] br0 = 10.1.64.1\n# ");

  const startedAt = Date.now();
  const execPromise = ipcMain.handlers.get('netcatty:ai:exec')(createFakeEvent(), {
    sessionId: 'jump-ssh',
    chatSessionId: 'chat-jump-cancel',
    command: 'pwd',
    commandTimeoutMs: 5000,
  });

  // Wait until the live-shell probe write hits the PTY.
  await extractMarker(pty.writes);

  // Cancel while the live-shell probe is still awaiting a reply.
  ipcMain.listeners.get('netcatty:ai:exec:cancel')(createFakeEvent(), { chatSessionId: 'chat-jump-cancel' });
  // Simulate the remote JumpServer target redrawing its multiline prompt with CR+EL after Ctrl+C.
  pty.emit('data', "^C\r\n[root@k8s-10-1-64-1 ~] br0 = 10.1.64.1\r\r\n# \r\x1b[K# ");

  const result = await execPromise;
  assert.equal(result.ok, false);
  assert.equal(result.error, "Cancelled");
  assert.ok(Date.now() - startedAt < 2000, "cancel should finish immediately on redrawn prompt, not wait for forced cancel");
});

test("worker rejects stale readiness snapshots after PTY output or user input", () => {
  const outputSession = { protocol: 'ssh', stream: new FakePty(), shellKind: 'posix', _promptTrackTail: '', lastIdlePrompt: '' };
  const inputSession = { protocol: 'ssh', stream: new FakePty(), shellKind: 'posix', _promptTrackTail: '', lastIdlePrompt: '' };
  const ipcMain = createFakeIpcMain();
  registerWorkerAiExecHandlers(ipcMain, {
    sessions: new Map([['ssh-output', outputSession], ['ssh-input', inputSession]]),
  });
  const probeHandler = ipcMain.handlers.get('netcatty:ai:shellReadiness');
  const seedHandler = ipcMain.handlers.get('netcatty:ai:seedIdlePrompt');

  // PTY output arrives after probe (e.g., silent command started) -> seed must be rejected.
  const probe1 = probeHandler(createFakeEvent(), { sessionId: 'ssh-output' });
  trackSessionIdlePrompt(outputSession, 'sleep 60\r\n');
  const tailAfterOutput = outputSession._promptTrackTail;
  const staleOutput = seedHandler(createFakeEvent(), {
    sessionId: 'ssh-output',
    context: '[root@target ~]# ',
    expectedGeneration: probe1.generation,
  });
  assert.equal(staleOutput.stale, true);
  assert.equal(staleOutput.ready, false);
  assert.equal(outputSession._promptTrackTail, tailAfterOutput);

  // User input arrives after probe (even before echo) -> seed must be rejected.
  const probe2 = probeHandler(createFakeEvent(), { sessionId: 'ssh-input' });
  bumpSessionReadinessGeneration(inputSession);
  const staleInput = seedHandler(createFakeEvent(), {
    sessionId: 'ssh-input',
    context: '[root@target ~]# ',
    expectedGeneration: probe2.generation,
  });
  assert.equal(staleInput.stale, true);
  assert.equal(staleInput.ready, false);
  assert.equal(inputSession._promptTrackTail, '');

  // Missing expectedGeneration is rejected fail-closed.
  const missingGen = seedHandler(createFakeEvent(), {
    sessionId: 'ssh-input',
    context: '[root@target ~]# ',
  });
  assert.equal(missingGen.stale, true);
  assert.equal(missingGen.ready, false);
});

test("worker rejects seeding while tracked output is buffered, paused, or unacked without drain", () => {
  const session = {
    protocol: 'ssh',
    stream: new FakePty(),
    shellKind: 'posix',
    _promptTrackTail: 'cat\r\n',
    lastIdlePrompt: '',
    flowState: { bufferedBytes: 5, unackedBytes: 0, outputPaused: false, rendererPaused: false },
  };
  const ipcMain = createFakeIpcMain();
  registerWorkerAiExecHandlers(ipcMain, { sessions: new Map([['ssh-flow', session]]) });
  const probeHandler = ipcMain.handlers.get('netcatty:ai:shellReadiness');
  const seedHandler = ipcMain.handlers.get('netcatty:ai:seedIdlePrompt');

  // Buffered output not yet emitted to renderer -> rejected even with matching generation.
  const probe1 = probeHandler(createFakeEvent(), { sessionId: 'ssh-flow' });
  assert.equal(probe1.bufferedBytes, 5);
  const bufferedReject = seedHandler(createFakeEvent(), {
    sessionId: 'ssh-flow',
    context: '[root@target ~]# ',
    expectedGeneration: probe1.generation,
    outputDrained: true,
  });
  assert.equal(bufferedReject.stale, true);
  assert.equal(bufferedReject.ready, false);
  assert.equal(session._promptTrackTail, 'cat\r\n');

  // Emitted but unacked without an ordered drain barrier -> rejected.
  session.flowState.bufferedBytes = 0;
  session.flowState.unackedBytes = 5;
  const unackedReject = seedHandler(createFakeEvent(), {
    sessionId: 'ssh-flow',
    context: '[root@target ~]# ',
    expectedGeneration: probe1.generation,
    outputDrained: false,
  });
  assert.equal(unackedReject.stale, true);
  assert.equal(unackedReject.ready, false);

  // Renderer paused -> rejected even with outputDrained:true.
  session.flowState.rendererPaused = true;
  const pausedReject = seedHandler(createFakeEvent(), {
    sessionId: 'ssh-flow',
    context: '[root@target ~]# ',
    expectedGeneration: probe1.generation,
    outputDrained: true,
  });
  assert.equal(pausedReject.stale, true);
  assert.equal(pausedReject.ready, false);

  // Once unpaused, bufferedBytes===0, and ordered drain completed -> accepted.
  session.flowState.rendererPaused = false;
  const drainedAccept = seedHandler(createFakeEvent(), {
    sessionId: 'ssh-flow',
    context: '[root@target ~]# ',
    expectedGeneration: probe1.generation,
    outputDrained: true,
  });
  assert.equal(drainedAccept.ready, true);
  assert.equal(drainedAccept.prompt, '[root@target ~]# ');
});

test("worker seedIdlePrompt ignores busy sessions, untracked shells, non-prompts, and spoofed OSC 133", () => {
  const busySession = { protocol: 'ssh', stream: new FakePty(), shellKind: 'posix', _promptTrackTail: '', lastIdlePrompt: '', osc133Ready: false };
  const untrackedSession = { protocol: 'ssh', stream: new FakePty(), shellKind: 'posix' };
  const cleanSession = { protocol: 'ssh', stream: new FakePty(), shellKind: 'posix', _promptTrackTail: 'banner\r\n', lastIdlePrompt: '' };
  const ipcMain = createFakeIpcMain();
  registerWorkerAiExecHandlers(ipcMain, {
    sessions: new Map([['busy', busySession], ['untracked', untrackedSession], ['clean', cleanSession]]),
  });
  const probeHandler = ipcMain.handlers.get('netcatty:ai:shellReadiness');
  const seedHandler = ipcMain.handlers.get('netcatty:ai:seedIdlePrompt');

  const busyProbe = probeHandler(createFakeEvent(), { sessionId: 'busy' });
  assert.equal(busyProbe.readiness, 'busy');
  const busySeed = seedHandler(createFakeEvent(), {
    sessionId: 'busy',
    context: '[root@target ~]# ',
    expectedGeneration: busyProbe.generation,
  });
  assert.equal(busySeed.ready, false);
  assert.equal(busySession._promptTrackTail, '');

  const untrackedProbe = probeHandler(createFakeEvent(), { sessionId: 'untracked' });
  assert.equal(untrackedProbe.trackedShell, false);
  const untrackedSeed = seedHandler(createFakeEvent(), {
    sessionId: 'untracked',
    context: '[root@target ~]# ',
    expectedGeneration: untrackedProbe.generation,
  });
  assert.equal(untrackedSeed.ready, false);
  assert.equal(untrackedSession._promptTrackTail, undefined);

  // Password prompt, JumpServer menu, plain output, and spoofed OSC 133 must not mutate _promptTrackTail.
  for (const badContext of [
    'Password:',
    'Welcome\r\nOpt> ',
    'listening on :3000',
    '\x1b]133;A\x07custom λ \x1b]133;B\x07',
  ]) {
    const cleanProbe = probeHandler(createFakeEvent(), { sessionId: 'clean' });
    const seedResult = seedHandler(createFakeEvent(), {
      sessionId: 'clean',
      context: badContext,
      expectedGeneration: cleanProbe.generation,
    });
    assert.equal(seedResult.ready, false, JSON.stringify(badContext));
    assert.equal(cleanSession._promptTrackTail, 'banner\r\n', JSON.stringify(badContext));
    assert.equal(cleanSession.osc133Ready, undefined);
  }
});

class FakePty extends EventEmitter {
  constructor() {
    super();
    this.writes = [];
  }

  write(data) {
    this.writes.push(String(data));
    const input = this.writes.join("");
    if (!this.probeReplied && input.includes("command sh -c") && input.endsWith("_Q'\n")) {
      this.probeReplied = true;
      const marker = input.match(/(__NCMCP_[A-Za-z0-9_]+__)/)[1];
      queueMicrotask(() => this.emit("data", `${marker}_P:\n${marker}_Q`));
    }
  }
}

function createFakeIpcMain() {
  const handlers = new Map();
  const listeners = new Map();
  return {
    handlers,
    listeners,
    handle(channel, handler) {
      handlers.set(channel, handler);
    },
    on(channel, listener) {
      listeners.set(channel, listener);
    },
  };
}

function createFakeEvent() {
  const rendererMessages = [];
  return {
    rendererMessages,
    sender: {
      send(channel, payload) {
        rendererMessages.push({ channel, payload });
      },
    },
  };
}

async function waitForWrapper(writes) {
  const deadline = Date.now() + 5000;
  while (Date.now() < deadline) {
    const input = writes.join("");
    const wrapper = input.slice(input.lastIndexOf("\x0b\x15"));
    if (wrapper.includes("_cmd") && wrapper.includes("_E:") && wrapper.endsWith("\n") && !wrapper.endsWith("\\\n")) return wrapper;
    await new Promise(resolve => setTimeout(resolve, 10));
  }
  assert.fail("expected complete wrapped command to be written to the PTY");
}

async function extractMarker(writes) {
  const wrapper = await waitForWrapper(writes);
  const match = wrapper.match(/(__NCMCP_[A-Za-z0-9_]+__)/);
  assert.ok(match, "expected command wrapper to contain an MCP marker");
  return match[1];
}

function nextTick() {
  return new Promise((resolve) => setImmediate(resolve));
}

for (const channel of ["netcatty:ai:exec", "netcatty:ai:jobStart"]) {
  test(`${channel} stays cancellable while main validates execution`, async () => {
    const pty = new FakePty();
    const ipcMain = createFakeIpcMain();
    registerWorkerAiExecHandlers(ipcMain, {
      sessions: new Map([["session", { protocol: "ssh", stream: pty, shellKind: "posix" }]]),
    });
    let validationEntered;
    let allowExecution;
    const entered = new Promise(resolve => { validationEntered = resolve; });
    const validation = new Promise(resolve => { allowExecution = resolve; });
    const event = {
      ...createFakeEvent(),
      beforeExecute: async () => {
        validationEntered();
        await validation;
      },
    };
    const pending = ipcMain.handlers.get(channel)(event, {
      sessionId: "session", command: "echo synthetic", chatSessionId: "chat-validation",
    });
    await entered;
    ipcMain.listeners.get("netcatty:ai:catty:cancel")(event, { chatSessionId: "chat-validation" });
    allowExecution();
    const result = await pending;
    assert.equal(result.ok, false);
    assert.equal(result.error, "Cancelled");
    assert.deepEqual(pty.writes, []);
  });
}

test("worker job stop receives cancellation output while renderer flow is paused", async () => {
  class PausablePty extends Duplex {
    constructor() { super(); this.writes = []; }
    _read() {}
    _write(chunk, _encoding, done) {
      const text = chunk.toString();
      this.writes.push(text);
      if (text === "\x03") {
        this.push(`${this.marker}_E:130\r\nroot@test:~# `);
      } else {
        const input = this.writes.join("");
        if (!this.probeReplied && input.includes("command sh -c") && input.endsWith("_Q'\n")) {
          this.probeReplied = true;
          this.marker = input.match(/(__NCMCP_[A-Za-z0-9_]+__)/)[1];
          this.push(`${this.marker}_P:\n${this.marker}_Q`);
        }
      }
      done();
    }
  }
  const pty = new PausablePty();
  const session = { protocol: "ssh", stream: pty, shellKind: "posix" };
  const ipcMain = createFakeIpcMain();
  registerWorkerAiExecHandlers(ipcMain, { sessions: new Map([["ssh-paused", session]]) });
  const event = createFakeEvent();
  const started = await ipcMain.handlers.get("netcatty:ai:jobStart")(event, {
    sessionId: "ssh-paused", command: "sleep 60", chatSessionId: "chat-paused",
  });
  const marker = await extractMarker(pty.writes);
  pty.push(`${marker}_S\r\nstarted\r\n`);
  await nextTick();
  setRendererFlowPaused(session, true);
  assert.equal(pty.isPaused(), true);
  try {
    await ipcMain.handlers.get("netcatty:ai:jobStop")(event, {
      jobId: started.jobId, chatSessionId: "chat-paused",
    });
    await nextTick();
    const polled = await ipcMain.handlers.get("netcatty:ai:jobPoll")(event, {
      jobId: started.jobId, chatSessionId: "chat-paused",
    });
    assert.equal(polled.status, "cancelled");
    assert.equal(polled.completed, true);
    assert.equal(polled.error, "Cancelled");
    assert.equal(pty.writes.filter(data => data === "\x03").length, 1);
  } finally {
    clearSessionFlowState(session);
    await nextTick();
    pty.destroy();
  }
});

function createShellProbeConn(stdout = `${PROBE_OUTPUT_MARKER}/usr/bin/fish\n`) {
  const conn = {
    exec(_command, callback) {
      const stream = new EventEmitter();
      stream.stderr = new EventEmitter();
      stream.close = () => stream.emit("close");
      queueMicrotask(() => {
        callback(null, stream);
        queueMicrotask(() => {
          stream.emit("data", Buffer.from(stdout));
          stream.emit("close");
        });
      });
    },
  };
  return conn;
}

function createDeferredShellProbeConn(stdout = `${PROBE_OUTPUT_MARKER}/usr/bin/fish\n`) {
  let execCallback;
  const conn = {
    exec(_command, callback) {
      execCallback = callback;
    },
  };
  return {
    conn,
    release() {
      const stream = new EventEmitter();
      stream.stderr = new EventEmitter();
      stream.close = () => stream.emit("close");
      execCallback(null, stream);
      queueMicrotask(() => {
        stream.emit("data", Buffer.from(stdout));
        stream.emit("close");
      });
    },
  };
}

test("worker AI background jobs start, poll, stop, and block overlapping exec", async () => {
  const pty = new FakePty();
  const sessions = new Map([
    ["ssh-1", {
      protocol: "ssh",
      stream: pty,
      shellKind: "posix",
    }],
  ]);
  const ipcMain = createFakeIpcMain();
  registerWorkerAiExecHandlers(ipcMain, { sessions });

  assert.equal(typeof ipcMain.handlers.get("netcatty:ai:jobStart"), "function");
  assert.equal(typeof ipcMain.handlers.get("netcatty:ai:jobPoll"), "function");
  assert.equal(typeof ipcMain.handlers.get("netcatty:ai:jobStop"), "function");

  const event = createFakeEvent();
  const started = await ipcMain.handlers.get("netcatty:ai:jobStart")(event, {
    sessionId: "ssh-1",
    command: "npm test",
    chatSessionId: "chat-1",
    commandTimeoutMs: 5000,
  });

  assert.equal(started.ok, true);
  assert.equal(started.sessionId, "ssh-1");
  assert.equal(started.command, "npm test");
  assert.equal(started.status, "running");
  assert.equal(started.outputMode, "foreground-mirrored");
  const marker = await extractMarker(pty.writes);
  assert.deepEqual(event.rendererMessages, [
    {
      channel: "netcatty:data",
      payload: {
        sessionId: "ssh-1",
        data: "npm test\r\n",
        syntheticEcho: true,
      },
    },
    {
      channel: "netcatty:data",
      payload: {
        sessionId: "ssh-1",
        data: `${marker}_I\n`,
      },
    },
  ]);
  pty.emit("data", `${marker}_S\r\nready\r\n`);
  await nextTick();

  const polled = await ipcMain.handlers.get("netcatty:ai:jobPoll")(event, {
    jobId: started.jobId,
    offset: 0,
    chatSessionId: "chat-1",
  });

  assert.equal(polled.ok, true);
  assert.equal(polled.completed, false);
  assert.equal(polled.output, "ready\n");
  assert.equal(polled.nextOffset, "ready\n".length);

  const busy = await ipcMain.handlers.get("netcatty:ai:exec")(event, {
    sessionId: "ssh-1",
    command: "pwd",
    chatSessionId: "chat-1",
  });
  assert.equal(busy.ok, false);
  assert.match(busy.error, /already has a long-running command in progress/);

  const stopped = await ipcMain.handlers.get("netcatty:ai:jobStop")(event, {
    jobId: started.jobId,
    chatSessionId: "chat-1",
  });
  assert.equal(stopped.ok, true);
  assert.equal(stopped.status, "stopping");
  assert.ok(pty.writes.includes("\x03"), "expected stop to send Ctrl+C to the PTY");

  pty.emit("data", `${marker}_E:130\r\n`);
  await nextTick();

  const cancelled = await ipcMain.handlers.get("netcatty:ai:jobPoll")(event, {
    jobId: started.jobId,
    offset: 0,
    chatSessionId: "chat-1",
  });
  assert.equal(cancelled.status, "cancelled");
  assert.equal(cancelled.completed, true);
  assert.equal(cancelled.error, "Cancelled");
});

test("worker chat cancellation stops matching background jobs", async () => {
  const pty = new FakePty();
  const sessions = new Map([
    ["ssh-1", {
      protocol: "ssh",
      stream: pty,
      shellKind: "posix",
    }],
  ]);
  const ipcMain = createFakeIpcMain();
  registerWorkerAiExecHandlers(ipcMain, { sessions });

  const event = createFakeEvent();
  const started = await ipcMain.handlers.get("netcatty:ai:jobStart")(event, {
    sessionId: "ssh-1",
    command: "sleep 30",
    chatSessionId: "chat-1",
    commandTimeoutMs: 5000,
  });
  const marker = await extractMarker(pty.writes);
  pty.emit("data", `${marker}_S\r\nrunning\r\n`);
  await nextTick();

  ipcMain.listeners.get("netcatty:ai:catty:cancel")(event, {
    chatSessionId: "chat-1",
  });

  assert.ok(pty.writes.includes("\x03"), "expected chat cancellation to send Ctrl+C to the background job");

  const stopping = await ipcMain.handlers.get("netcatty:ai:jobPoll")(event, {
    jobId: started.jobId,
    offset: 0,
    chatSessionId: "chat-1",
  });
  assert.equal(stopping.status, "stopping");
  assert.equal(stopping.error, "Cancellation requested");

  pty.emit("data", `${marker}_E:130\r\n`);
  await nextTick();

  const cancelled = await ipcMain.handlers.get("netcatty:ai:jobPoll")(event, {
    jobId: started.jobId,
    offset: 0,
    chatSessionId: "chat-1",
  });
  assert.equal(cancelled.status, "cancelled");
  assert.equal(cancelled.completed, true);
});

test("worker background job probes unset remote shellKind before wrapping", async () => {
  const pty = new FakePty();
  const sessions = new Map([
    ["ssh-fish", {
      protocol: "ssh",
      stream: pty,
      conn: createShellProbeConn(),
    }],
  ]);
  const ipcMain = createFakeIpcMain();
  registerWorkerAiExecHandlers(ipcMain, { sessions });

  const event = createFakeEvent();
  const started = await ipcMain.handlers.get("netcatty:ai:jobStart")(event, {
    sessionId: "ssh-fish",
    command: "echo fish",
    chatSessionId: "chat-1",
    commandTimeoutMs: 5000,
  });

  assert.equal(started.ok, true);
  // Login fish is a soft hint (not pinned); wrapper should be fish-native.
  assert.equal(sessions.get("ssh-fish").shellKind, undefined);
  assert.equal(sessions.get("ssh-fish")._loginShellKind, "fish");
  const wrapper = await waitForWrapper(pty.writes);
  assert.match(wrapper, /set -l __NCMCP_.*_cmd/);
  assert.doesNotMatch(wrapper, / sh -c '/);

  const marker = await extractMarker(pty.writes);
  pty.emit("data", `${marker}_S\r\n${marker}_E:0\r\n`);
  await nextTick();
});

test("worker background job reserves the session while shellKind probe is pending", async () => {
  const pty = new FakePty();
  const deferred = createDeferredShellProbeConn();
  const sessions = new Map([
    ["ssh-fish", {
      protocol: "ssh",
      stream: pty,
      conn: deferred.conn,
    }],
  ]);
  const ipcMain = createFakeIpcMain();
  registerWorkerAiExecHandlers(ipcMain, { sessions });

  const event = createFakeEvent();
  const firstStart = ipcMain.handlers.get("netcatty:ai:jobStart")(event, {
    sessionId: "ssh-fish",
    command: "sleep 1",
    chatSessionId: "chat-1",
    commandTimeoutMs: 5000,
  });
  await nextTick();

  const second = await ipcMain.handlers.get("netcatty:ai:jobStart")(event, {
    sessionId: "ssh-fish",
    command: "pwd",
    chatSessionId: "chat-1",
    commandTimeoutMs: 5000,
  });
  assert.equal(second.ok, false);
  assert.match(second.error, /already has a long-running command in progress/);

  deferred.release();
  const first = await firstStart;
  assert.equal(first.ok, true);

  const marker = await extractMarker(pty.writes);
  pty.emit("data", `${marker}_S\r\n${marker}_E:0\r\n`);
  await nextTick();
});

test("worker chat cancel during shellKind probe aborts job start before PTY write", async () => {
  // Codex P2 on #2061: first jobStart on an unprobed remote session awaits
  // ensureSessionShellKind with no backgroundJobs entry historically, so
  // catty:cancel missed it and the command was still typed after the probe.
  const pty = new FakePty();
  const deferred = createDeferredShellProbeConn();
  const sessions = new Map([
    ["ssh-fish", {
      protocol: "ssh",
      stream: pty,
      conn: deferred.conn,
    }],
  ]);
  const ipcMain = createFakeIpcMain();
  registerWorkerAiExecHandlers(ipcMain, { sessions });

  const event = createFakeEvent();
  const pendingStart = ipcMain.handlers.get("netcatty:ai:jobStart")(event, {
    sessionId: "ssh-fish",
    command: "sleep 999",
    chatSessionId: "chat-cancel-probe",
    commandTimeoutMs: 5000,
  });
  await nextTick();

  // Cancel while the shell probe is still in-flight.
  ipcMain.listeners.get("netcatty:ai:catty:cancel")(event, {
    chatSessionId: "chat-cancel-probe",
  });

  deferred.release();
  const started = await pendingStart;

  assert.equal(started.ok, false);
  assert.equal(started.error, "Cancelled");
  assert.equal(
    pty.writes.filter((entry) => entry.includes("__NCMCP_") && !entry.includes("command sh -c")).length,
    0,
    "cancelled pending start must not type a wrapper into the PTY",
  );
});

test("worker exec keeps shell-selected defaults: powershell frees $(), dangerous PS commands blocked", async () => {
  const pty = new FakePty();
  const sessions = new Map([
    ["ps-1", {
      protocol: "ssh",
      stream: pty,
      shellKind: "",
      remoteSshVersion: "OpenSSH_for_Windows_9.5",
      lastIdlePrompt: "custom% ",
      _promptTrackTail: "custom prompt\r\ncustom% ",
      _shellKindExecProbe: async () => (
        "DefaultShell    REG_SZ    C:\\Program Files\\PowerShell\\7\\pwsh.exe\r\n"
      ),
    }],
  ]);
  const ipcMain = createFakeIpcMain();
  registerWorkerAiExecHandlers(ipcMain, { sessions });
  const event = createFakeEvent();
  const exec = ipcMain.handlers.get("netcatty:ai:exec");

  // PowerShell subexpression syntax on a PowerShell session is legal: the
  // command must pass the worker blocklist and reach the PTY wrapper.
  const allowedPromise = exec(event, {
    sessionId: "ps-1",
    command: 'Write-Host "now: $(Get-Date)"',
    chatSessionId: "chat-ps",
    commandTimeoutMs: 300,
  });
  await nextTick();
  assert.ok(
    pty.writes.some((entry) => entry.includes("__NCMCP_") && !entry.includes("command sh -c")),
    "expected the unblocked command to reach the PTY",
  );
  await allowedPromise.catch(() => {});

  // PowerShell-native destructive commands are blocked by the new group.
  const blocked = await exec(event, {
    sessionId: "ps-1",
    command: "Remove-Item -Recurse -Force C:\\important",
    chatSessionId: "chat-ps",
    commandTimeoutMs: 5000,
  });
  assert.equal(blocked.ok, false);
  assert.match(blocked.error, /Command blocked by safety policy/);
  assert.equal(blocked.error.includes("Remove-Item"), true);
});

test("worker exec honors an explicitly empty configured blocklist", async () => {
  const pty = new FakePty();
  const sessions = new Map([
    ["posix-no-blocklist", {
      protocol: "ssh",
      stream: pty,
      shellKind: "posix",
    }],
  ]);
  const ipcMain = createFakeIpcMain();
  registerWorkerAiExecHandlers(ipcMain, { sessions });

  const execution = ipcMain.handlers.get("netcatty:ai:exec")(createFakeEvent(), {
    sessionId: "posix-no-blocklist",
    command: "rm -rf /tmp/test-only",
    chatSessionId: "chat-no-blocklist",
    commandTimeoutMs: 300,
    commandBlocklist: [],
  });
  await nextTick();

  assert.ok(
    pty.writes.some((entry) => entry.includes("__NCMCP_") && !entry.includes("command sh -c")),
    "disabled defaults must allow the command to reach the PTY wrapper",
  );
  await execution.catch(() => {});
});

test("worker background job probes before blocking a first PowerShell command", async () => {
  const pty = new FakePty();
  const sessions = new Map([
    ["ps-danger-first", {
      protocol: "ssh",
      stream: pty,
      shellKind: "",
      remoteSshVersion: "OpenSSH_for_Windows_9.5",
      lastIdlePrompt: "custom% ",
      _promptTrackTail: "custom prompt\r\ncustom% ",
      _shellKindExecProbe: async () => (
        "DefaultShell    REG_SZ    C:\\Program Files\\PowerShell\\7\\pwsh.exe\r\n"
      ),
    }],
  ]);
  const backgroundJobs = new Map();
  const activeSessionJobs = new Map();
  const start = createWorkerAiJobStartHandler({
    sessions,
    backgroundJobs,
    activeSessionJobs,
  });

  const result = await start(createFakeEvent(), {
    sessionId: "ps-danger-first",
    command: "Remove-Item -Recurse -Force C:\\important",
    chatSessionId: "chat-ps-danger",
  });

  assert.equal(result.ok, false);
  assert.match(result.error, /Command blocked by safety policy/);
  assert.equal(pty.writes.length, 0);
  assert.equal(backgroundJobs.size, 0);
  assert.equal(activeSessionJobs.size, 0);
});

test("worker exec on an unclassified posix session still blocks command substitution", async () => {
  const pty = new FakePty();
  const sessions = new Map([
    ["ssh-posix", {
      protocol: "ssh",
      stream: pty,
      shellKind: "posix",
    }],
  ]);
  const ipcMain = createFakeIpcMain();
  registerWorkerAiExecHandlers(ipcMain, { sessions });
  const event = createFakeEvent();

  const blocked = await ipcMain.handlers.get("netcatty:ai:exec")(event, {
    sessionId: "ssh-posix",
    command: "echo $(whoami)",
    chatSessionId: "chat-posix",
    commandTimeoutMs: 5000,
  });

  assert.equal(blocked.ok, false);
  assert.match(blocked.error, /Command blocked by safety policy/);
  assert.equal(
    pty.writes.filter((entry) => entry.includes("__NCMCP_") && !entry.includes("command sh -c")).length,
    0,
    "blocked commands must not reach the PTY",
  );
});

test("single-channel worker exec does not open an exec channel or send line-kill keys", async () => {
  let execCalls = 0;
  const pty = new FakePty();
  const sessions = new Map([["ssh-single", {
    protocol: "ssh",
    singleChannelSsh: true,
    remoteSshVersion: "CLOUDBILITY-4.14",
    stream: pty,
    shellKind: "",
    conn: { exec() { execCalls += 1; throw new Error("exec channel"); } },
  }]]);
  const ipcMain = createFakeIpcMain();
  registerWorkerAiExecHandlers(ipcMain, { sessions });
  const execution = ipcMain.handlers.get("netcatty:ai:exec")(createFakeEvent(), {
    sessionId: "ssh-single",
    command: "uname -a",
    chatSessionId: "chat-single",
    commandTimeoutMs: 300,
  });
  await new Promise((resolve) => setTimeout(resolve, 80));
  assert.equal(execCalls, 0);
  const input = pty.writes.join("");
  assert.equal(input.includes("\u0015"), false);
  assert.equal(input.includes("\u000b"), false);
  assert.ok(input.length > 0);
  await execution.catch(() => {});
});



test("worker background readiness timeout survives job polling without PTY writes", async (t) => {
  t.mock.timers.enable({ apis: ["Date", "setTimeout"] });
  const pty = new FakePty();
  const session = { protocol: "local", pty, shellKind: "posix", _promptTrackTail: "", lastIdlePrompt: "" };
  const ipcMain = createFakeIpcMain();
  registerWorkerAiExecHandlers(ipcMain, { sessions: new Map([["not-ready", session]]) });
  const event = createFakeEvent();
  const started = await ipcMain.handlers.get("netcatty:ai:jobStart")(event, {
    sessionId: "not-ready", chatSessionId: "readiness-chat", command: "echo must-not-run",
  });
  assert.equal(started.ok, true);
  t.mock.timers.tick(30001);
  await nextTick();
  const polled = ipcMain.handlers.get("netcatty:ai:jobPoll")(event, {
    jobId: started.jobId, chatSessionId: "readiness-chat",
  });
  assert.equal(polled.status, "failed");
  assert.equal(polled.completed, true);
  // #4195: a live shell whose prompt was never recognized is an actionable
  // unknown, not a terminal SHELL_NOT_READY. The command is still never sent.
  assert.equal(polled.code, "SHELL_READINESS_UNKNOWN");
  assert.deepEqual(pty.writes, []);
  trackSessionIdlePrompt(session, "user@host:~$ ");
  t.mock.timers.tick(1000);
  assert.deepEqual(pty.writes, [], "late readiness must not deliver the failed job");
});

for (const channel of ['netcatty:ai:exec', 'netcatty:ai:jobStart']) {
  test(`${channel} revalidates privacy after prompt readiness`, async (t) => {
    t.mock.timers.enable({ apis: ['Date', 'setTimeout'] });
    const privacy = require('../shared/aiPrivacyService.cjs').createAiPrivacyService();
    privacy.checkSession('readiness-chat');
    const pty = new FakePty();
    const session = { protocol: 'local', pty, shellKind: 'posix', _promptTrackTail: '', lastIdlePrompt: '' };
    const ipcMain = createFakeIpcMain();
    registerWorkerAiExecHandlers(ipcMain, { sessions: new Map([['waiting', session]]) });
    const event = { ...createFakeEvent(), beforeExecute: async () => privacy.restore('readiness-chat', []) };
    const pending = ipcMain.handlers.get(channel)(event, {
      sessionId: 'waiting', chatSessionId: 'readiness-chat', command: 'echo forbidden',
    });
    await nextTick();
    assert.deepEqual(pty.writes, []);
    privacy.configure({ enabled: true });
    trackSessionIdlePrompt(session, 'user@host:~$ ');
    t.mock.timers.tick(50);
    await nextTick();
    pty.emit('close');
    const startedOrFinished = await pending;
    const result = channel.endsWith('jobStart')
      ? ipcMain.handlers.get('netcatty:ai:jobPoll')(event, { jobId: startedOrFinished.jobId, chatSessionId: 'readiness-chat' })
      : startedOrFinished;
    assert.deepEqual(pty.writes, []);
    assert.equal(result.code, 'EXECUTION_NOT_AUTHORIZED');
    assert.match(result.error, /start a new chat/);
  });
}

test("worker exec precheck runs the deterministic checks and never touches the terminal", async () => {
  const pty = new FakePty();
  const sessions = new Map([
    ["ssh", { protocol: "ssh", stream: pty, shellKind: "posix", _promptTrackTail: "", lastIdlePrompt: "" }],
    ["local-unknown", { protocol: "local", type: "local", stream: new FakePty(), shellKind: "unknown" }],
    ["no-channel", { protocol: "ssh", shellKind: "posix" }],
  ]);
  const ipcMain = createFakeIpcMain();
  registerWorkerAiExecHandlers(ipcMain, { sessions });
  const exec = ipcMain.handlers.get("netcatty:ai:exec");
  const precheck = (sessionId, command, extra = {}) => exec(createFakeEvent(), {
    sessionId, command, chatSessionId: "chat", commandTimeoutMs: 2000, precheck: true, ...extra,
  });

  // Passes even though the shell prompt is not ready: readiness is a send-time state.
  assert.deepEqual(await precheck("ssh", "uptime"), { ok: true });
  assert.match(
    (await precheck("ssh", "echo forbidden-word", { commandBlocklist: ["forbidden-word"] })).error,
    /^Command blocked by safety policy\. Pattern: /,
  );
  assert.match((await precheck("local-unknown", "uptime")).error, /AI execution is not supported/);
  assert.match((await precheck("no-channel", "uptime")).error, /No terminal stream or SSH client available/);
  assert.deepEqual(await precheck("ghost", "uptime"), { ok: false, error: "Session not found" });
  assert.deepEqual(pty.writes, [], "a precheck never types into the terminal");
});

test("worker exec:cancel stops only the chat's foreground execs", async () => {
  const pty = new FakePty();
  const session = { protocol: "ssh", stream: pty, shellKind: "posix", _promptTrackTail: "", lastIdlePrompt: "" };
  const ipcMain = createFakeIpcMain();
  registerWorkerAiExecHandlers(ipcMain, { sessions: new Map([["ssh", session]]) });
  const pending = ipcMain.handlers.get("netcatty:ai:exec")(createFakeEvent(), {
    sessionId: "ssh", chatSessionId: "chat-a", command: "echo hi", commandTimeoutMs: 5000,
  });
  await new Promise((resolve) => setTimeout(resolve, 25));
  const cancel = ipcMain.listeners?.get?.("netcatty:ai:exec:cancel") || ipcMain.handlers.get("netcatty:ai:exec:cancel");
  assert.equal(typeof cancel, "function", "exec:cancel is registered");
  cancel(createFakeEvent(), { chatSessionId: "other-chat" });
  let settled = false;
  pending.then(() => { settled = true; });
  await new Promise((resolve) => setTimeout(resolve, 25));
  assert.equal(settled, false, "another chat's cancel is ignored");
  cancel(createFakeEvent(), { chatSessionId: "chat-a" });
  const result = await pending;
  assert.equal(result.ok, false);
  assert.match(result.error, /cancel/i);
  assert.deepEqual(pty.writes, []);
});

test("worker precheck with probe:false opens no channel to the host; the full precheck still probes", async () => {
  const make = () => {
    const calls = { probe: 0 };
    const session = {
      protocol: "ssh", shellKind: "", stream: new FakePty(), _promptTrackTail: "", lastIdlePrompt: "",
      _shellKindExecProbe: async () => { calls.probe += 1; return "/bin/bash\n"; },
    };
    const ipcMain = createFakeIpcMain();
    registerWorkerAiExecHandlers(ipcMain, { sessions: new Map([["ssh", session]]) });
    return { calls, session, exec: (extra) => ipcMain.handlers.get("netcatty:ai:exec")(createFakeEvent(), {
      sessionId: "ssh", command: "uptime", chatSessionId: "chat", commandTimeoutMs: 2000, precheck: true, ...extra,
    }) };
  };

  const light = make();
  assert.deepEqual(await light.exec({ probe: false }), { ok: true });
  assert.equal(light.calls.probe, 0, "no remote command before approval");
  assert.match(
    (await light.exec({ probe: false, command: "echo forbidden-word", commandBlocklist: ["forbidden-word"] })).error,
    /^Command blocked by safety policy\. Pattern: /,
    "user patterns still apply without probing",
  );
  assert.equal(light.calls.probe, 0);
  assert.deepEqual(light.session.stream.writes, []);

  const full = make();
  assert.deepEqual(await full.exec({}), { ok: true });
  const probesAfterFirst = full.calls.probe;
  assert.ok(probesAfterFirst >= 1, "after approval the shell kind is probed as for any exec");
  assert.deepEqual(await full.exec({}), { ok: true });
  assert.equal(full.calls.probe, probesAfterFirst, "the result is cached for the real exec");
});

test("worker collapseCarriageReturns preserves CR/CRLF/trailing-CR semantics and scales linearly on 256KB output", () => {
  const cases = [
    ["", ""],
    ["plain\nline", "plain\nline"],
    ["\r", ""],
    ["\r\n", "\n"],
    ["hello\r\nworld\r", "hello\nworld"],
    ["10%\r50%\r100%\r\nnext\r", "100%\nnext"],
    ["a\r\r\r\nb\rc\r", "a\nc"],
    ["\r\ra\n\rb", "a\nb"],
  ];
  for (const [input, expected] of cases) {
    assert.equal(collapseCarriageReturns(input), expected, `mismatch for ${JSON.stringify(input)}`);
  }

  const frameCount = 5000;
  const frames = [];
  for (let i = 0; i < frameCount; i += 1) {
    frames.push(`Transfer [${"=".repeat(32)}] ${String(i).padStart(4, "0")}/${frameCount}`);
  }
  const stdout = `start\r\n${frames.join("\r")}\r`;
  assert.ok(stdout.length > 256 * 1024);

  const backgroundJobs = new Map([
    ["job-cr", {
      id: "job-cr",
      sessionId: "ssh-1",
      chatSessionId: "chat-cr",
      command: "rsync -P src dst",
      status: "completed",
      startedAt: 1,
      updatedAt: 2,
      exitCode: 0,
      error: null,
      stdout,
      outputBaseOffset: 0,
      totalOutputChars: stdout.length,
      outputTruncated: false,
    }],
  ]);
  const poll = createWorkerAiJobPollHandler({ backgroundJobs });
  const startedAt = Date.now();
  const polled = poll(createFakeEvent(), { jobId: "job-cr", chatSessionId: "chat-cr", offset: 0 });
  const elapsedMs = Date.now() - startedAt;

  assert.equal(polled.ok, true);
  assert.equal(polled.output, `start\n${frames[frameCount - 1]}`);
  assert.ok(elapsedMs < 500, `expected linear worker jobPoll CR collapse on 256KB+ output, took ${elapsedMs}ms`);
});

test("worker job-start precheck runs the job refusals and never creates a job or touches the terminal", async () => {
  const pty = new FakePty();
  const sessions = new Map([
    ["ssh", { protocol: "ssh", stream: pty, shellKind: "posix", _promptTrackTail: "", lastIdlePrompt: "" }],
    ["local-unknown", { protocol: "local", type: "local", stream: new FakePty(), shellKind: "unknown" }],
    ["no-pty", { protocol: "ssh", shellKind: "posix" }],
    ["serial", { protocol: "serial", stream: new FakePty(), shellKind: "posix" }],
    ["busy", { protocol: "ssh", stream: new FakePty(), shellKind: "posix", _promptTrackTail: "", lastIdlePrompt: "" }],
  ]);
  const backgroundJobs = new Map();
  const activeSessionJobs = new Map([["busy", "job-existing"]]);
  const start = createWorkerAiJobStartHandler({ sessions, backgroundJobs, activeSessionJobs });
  const precheck = (sessionId, command, extra = {}) => start(createFakeEvent(), {
    sessionId, command, chatSessionId: "chat", commandTimeoutMs: 2000, precheck: true, ...extra,
  });

  assert.deepEqual(await precheck("ssh", "apt-get -y upgrade"), { ok: true });
  assert.match(
    (await precheck("ssh", "echo forbidden-word", { commandBlocklist: ["forbidden-word"] })).error,
    /^Command blocked by safety policy\. Pattern: /,
  );
  assert.match((await precheck("local-unknown", "uptime")).error, /AI execution is not supported/);
  assert.match((await precheck("no-pty", "uptime")).error, /requires a writable PTY-backed terminal session/);
  assert.match((await precheck("serial", "uptime")).error, /supports shell-backed PTY sessions only/);
  assert.equal((await precheck("busy", "uptime")).ok, false);
  assert.deepEqual(await precheck("ghost", "uptime"), { ok: false, error: "Session not found" });
  assert.deepEqual(pty.writes, [], "a precheck never types into the terminal");
  assert.equal(backgroundJobs.size, 0, "a precheck never creates a job");
  assert.deepEqual([...activeSessionJobs.keys()], ["busy"], "a precheck never reserves a session");
});

test("worker job-start precheck with probe:false opens no channel to the host; the full precheck still probes", async () => {
  const make = () => {
    const calls = { probe: 0 };
    const session = {
      protocol: "ssh", shellKind: "", stream: new FakePty(), _promptTrackTail: "", lastIdlePrompt: "",
      _shellKindExecProbe: async () => { calls.probe += 1; return "/bin/bash\n"; },
    };
    const start = createWorkerAiJobStartHandler({ sessions: new Map([["ssh", session]]) });
    return { calls, session, precheck: (extra) => start(createFakeEvent(), {
      sessionId: "ssh", command: "uptime", chatSessionId: "chat", commandTimeoutMs: 2000, precheck: true, ...extra,
    }) };
  };

  const light = make();
  assert.deepEqual(await light.precheck({ probe: false }), { ok: true });
  assert.equal(light.calls.probe, 0, "no remote command before approval");
  assert.match(
    (await light.precheck({ probe: false, command: "echo forbidden-word", commandBlocklist: ["forbidden-word"] })).error,
    /^Command blocked by safety policy\. Pattern: /,
    "user patterns still apply without probing",
  );
  assert.equal(light.calls.probe, 0);
  assert.deepEqual(light.session.stream.writes, []);

  const full = make();
  assert.deepEqual(await full.precheck({}), { ok: true });
  assert.ok(full.calls.probe >= 1, "after approval the shell kind is probed as for a real start");
});
