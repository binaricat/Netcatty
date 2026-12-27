import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import test from 'node:test';
import { setImmediate as nextTick } from 'node:timers/promises';
import { createCattyToolsFromCatalog, withCattyToolContext } from './capabilityTools';
import { buildCattyToolApproval } from './cattyToolApproval';
import { isFreshApprovalOnlyCapability, listGrantableCapabilityIds, resolveCapabilityId } from './permissionGrants';
import { buildTerminalWriteFingerprint, ToolResultDedup } from './toolResultDedup';
import { ToolOutputStore } from './toolOutputStore';
import { collectPreservedTerminalWrites } from './turnDrivers/cattyMessageBuilder';

const bridge = createRequire(import.meta.url)('../../../electron/bridges/mcpServerBridge.cjs');
const sessions = ['a', 'b', 'c'].map(sessionId => ({
  sessionId, hostId: sessionId, hostname: sessionId, label: 'host-' + sessionId, connected: true, protocol: 'ssh',
}));
const chat = 'test-bulk';
const args = { command: 'uptime', sessionIds: '["a","b"]' };
const writes = ['terminal_execute_bulk', 'terminal_start_bulk'];
const tools = [...writes, 'terminal_poll_bulk', 'terminal_stop_bulk'];
const aiExec = async () => assert.fail('Unexpected single-session execution');

test('observer rejects both bulk writes, confirm prompts only at the bridge, plugins have no bulk tools', async () => {
  const delegated = createCattyToolsFromCatalog({ aiExec }, { sessions }, [], 'auto', undefined, chat,
    undefined, undefined, { agentKind: 'global', delegated: true });
  for (const name of tools) {
    assert.equal(delegated.tools[name], undefined);
    for (const permissionMode of ['observer', 'confirm', 'auto'] as const) {
      const approval = buildCattyToolApproval({
        permissionMode, chatSessionId: chat,
        requestApproval: async () => assert.fail('Unexpected SDK approval'),
      });
      const decision = await approval({
        toolCall: { toolCallId: 'call', toolName: name, input: args },
      } as Parameters<typeof approval>[0]);
      if (permissionMode === 'observer' && writes.includes(name)) {
        assert.ok(decision && typeof decision === 'object' && decision.type === 'denied');
      } else {
        assert.equal(decision, undefined);
      }
    }
    if (writes.includes(name)) {
      const id = resolveCapabilityId(name);
      assert.ok(isFreshApprovalOnlyCapability(id));
      assert.ok(!listGrantableCapabilityIds().includes(id));
    }
  }
});

test('catalog to main bridge: one approval, parallel worker requests, no partial sends on preflight failure', async t => {
  const approvals: Array<{ args: { command: string; sessions: string[] }; allowSession: boolean }> = [];
  let approve = true;
  let running = 0;
  let peak = 0;
  const sent: string[] = [];
  bridge.init({
    sessions: new Map(),
    terminalWorkerManager: {
      async request(channel: string, input: { precheck?: boolean; sessionId: string; jobId?: string }) {
        if (input.precheck) return { ok: true };
        if (channel.endsWith('jobPoll')) return { ok: true, status: 'running', nextOffset: 2, output: 'ok' };
        if (channel.endsWith('jobStop')) return { ok: true, status: 'stopping' };
        sent.push(input.sessionId);
        peak = Math.max(peak, ++running);
        await nextTick();
        running--;
        if (channel.endsWith('jobStart')) return { ok: true, jobId: 'job-' + input.sessionId };
        return { ok: true, stdout: 'same', exitCode: 0 };
      },
    },
  });
  bridge.updateSessionMetadata(sessions, chat);
  bridge.setPermissionMode('confirm');
  bridge.setMainWindowGetter(() => ({
    webContents: {
      id: 1,
      send(channel: string, payload: typeof approvals[number] & { approvalId: string }) {
        if (!channel.endsWith('approval-request')) return;
        approvals.push(payload);
        queueMicrotask(() => bridge.resolveApprovalFromRenderer(payload.approvalId, approve));
      },
    },
  }));
  t.after(() => {
    bridge.setMainWindowGetter(() => null);
    bridge.setPermissionMode('confirm');
    bridge.updateSessionMetadata([], chat);
  });
  const dedup = new ToolResultDedup();
  let inScope = sessions;
  const bundle = createCattyToolsFromCatalog({
    aiExec,
    aiCapability: (method, params, chatSessionId) => bridge.dispatchBuiltinRpc(method, { ...params, chatSessionId }),
  }, () => ({ sessions: inScope }), [], 'confirm', undefined, chat, undefined, dedup);
  const call = (name: string, input: Record<string, unknown>) =>
    withCattyToolContext(bundle.tools[name], bundle.toolsContext[name]).execute(input) as Promise<{
      error?: string; hostCount: number; groups: unknown[]; bulkId: string; counts: Record<string, number>;
    }>;
  const result = await call('terminal_execute_bulk', args);
  assert.equal(result.error, undefined);
  assert.equal(peak, 2);
  assert.equal(result.groups.length, 1);
  assert.deepEqual(sent, ['a', 'b']);
  assert.equal(approvals.length, 1);
  assert.equal(approvals[0].allowSession, false);
  assert.deepEqual(approvals[0].args, { command: 'uptime', sessions: ['a (host-a)', 'b (host-b)'] });
  inScope = [sessions[0]];
  dedup.enableWriteReplay();
  assert.match((await call('terminal_execute_bulk', args)).error ?? '', /scope/i);
  assert.equal(approvals.length, 1, 'a narrower renderer scope also applies to replays');
  dedup.beginTurn();
  inScope = sessions;
  bridge.updateSessionMetadata([sessions[0]], chat);
  assert.match((await call('terminal_execute_bulk', args)).error ?? '', /scope/i);
  assert.equal(approvals.length, 1);
  bridge.updateSessionMetadata(sessions, chat);
  bridge.setPermissionMode('auto');
  approve = false;
  assert.ok((await call('terminal_start_bulk', args)).error);
  assert.equal(approvals.length, 2, 'a confirm turn stays confirm if the live mode changes to auto');
  assert.equal(sent.length, 2);
  approve = true;
  peak = 0;
  const start = await call('terminal_start_bulk', args);
  assert.ok(start.bulkId);
  assert.equal(peak, 2);
  assert.equal(dedup.terminalSessionForJob('job-a'), 'a');
  bridge.setPermissionMode('observer');
  assert.ok((await call('terminal_execute_bulk', args)).error);
  inScope = [sessions[0]];
  assert.equal((await call('terminal_poll_bulk', { bulkId: start.bulkId })).counts.unavailable, 1);
  inScope = sessions;
  assert.equal((await call('terminal_poll_bulk', { bulkId: start.bulkId })).counts.running, 2);
  inScope = [sessions[0]];
  bridge.updateSessionMetadata(inScope, chat);
  assert.equal((await call('terminal_stop_bulk', { bulkId: start.bulkId })).counts.stopping, 2);
  assert.equal(approvals.length, 3);
  assert.equal(sent.length, 4);
});

for (const name of writes) {
  test(name + ' replays completed batches across retries without confusing other targets', async () => {
    let calls = 0;
    const dedup = new ToolResultDedup();
    const bundle = createCattyToolsFromCatalog({
      aiExec,
      aiCapability: async () => ({ ok: true, counts: { completed: 1, timeout: 1 }, batch: ++calls }),
    }, { sessions }, [], 'auto', undefined, chat, undefined, dedup, { agentKind: 'global' });
    const tool = withCattyToolContext(bundle.tools[name], bundle.toolsContext[name], 'c');
    await tool.execute(args);
    dedup.enableWriteReplay();
    await tool.execute({ ...args, sessionIds: '["a","c"]' });
    const replay = await tool.execute({ ...args, sessionIds: '[ "b", "a" ]' }) as { batch: number };
    assert.equal(replay.batch, 1);
    assert.equal(calls, 2);
    const history = [
      { id: 'a', timestamp: 1, role: 'assistant' as const, content: '', toolCalls: [{ id: 'c', name, arguments: args }] },
      { id: 't', timestamp: 2, role: 'tool' as const, content: '', toolResults: [{ toolCallId: 'c', content: 'result' }] },
    ];
    assert.deepEqual(collectPreservedTerminalWrites(history, 'a', chat, []), []);
    dedup.enableWriteReplay(collectPreservedTerminalWrites(history, 'a', chat, [
      { role: 'tool', content: [{ type: 'tool-result', toolName: name, toolCallId: 'c', output: { type: 'text', value: 'result' } }] },
    ]));
    await tool.execute(args);
    assert.equal(calls, 3, 'a result still visible in the retry history is not replayed');
  });
}

test('compaction retains only the last batch when a provider reuses a call ID', () => {
  const name = 'terminal_execute_bulk';
  const last = { ...args, sessionIds: '["b","c"]' };
  const messages = [args, last].flatMap((input, i) => [
    { id: 'a' + i, timestamp: 2 * i, role: 'assistant' as const, content: '',
      toolCalls: [{ id: 'same-id', name, arguments: input }] },
    { id: 't' + i, timestamp: 2 * i + 1, role: 'tool' as const, content: '',
      toolResults: [{ toolCallId: 'same-id', content: 'result' }] },
  ]);
  assert.deepEqual(collectPreservedTerminalWrites(messages, 'a0', chat, [
    { role: 'tool', content: [{ type: 'tool-result', toolName: name, toolCallId: 'same-id',
      output: { type: 'text', value: 'result' } }] },
  ]), [{ fingerprint: buildTerminalWriteFingerprint(name, chat, last), toolCallId: 'same-id' }]);
});

test('only the retained attempt is excluded when an identical batch is repeated', async () => {
  const name = 'terminal_start_bulk';
  const dedup = new ToolResultDedup();
  let starts = 0;
  const bundle = createCattyToolsFromCatalog({
    aiExec,
    aiCapability: async () => ({ ok: true, bulkId: 'batch-' + ++starts }),
  }, { sessions }, [], 'auto', undefined, chat, undefined, dedup);
  const start = (id: string) => withCattyToolContext(bundle.tools[name], bundle.toolsContext[name], id)
    .execute(args) as Promise<{ bulkId: string }>;
  await start('first');
  await start('second');
  const fingerprint = buildTerminalWriteFingerprint(name, chat, args)!;
  dedup.enableWriteReplay([{ fingerprint, toolCallId: 'second' }]);
  assert.equal((await start('retry')).bulkId, 'batch-1');
  const failed = collectPreservedTerminalWrites([
    { id: 'a', timestamp: 1, role: 'assistant', content: '', toolCalls: [{ id: 'first', name, arguments: args }] },
    { id: 't', timestamp: 2, role: 'tool', content: '',
      toolResults: [{ toolCallId: 'first', content: 'preflight failed', isError: true }] },
  ], 'a', chat);
  dedup.enableWriteReplay(failed);
  assert.equal((await start('retry1')).bulkId, 'batch-1');
  assert.equal((await start('retry2')).bulkId, 'batch-2');
  assert.equal(starts, 2);
});

test('disjoint background batches can start together while overlapping batches wait', async () => {
  const starts: string[] = [];
  let finish!: () => void;
  const pending = new Promise<void>(resolve => { finish = resolve; });
  const bundle = createCattyToolsFromCatalog({
    aiExec,
    aiCapability: async (_method, params) => {
      starts.push(String(params.sessionIds));
      if (params.sessionIds === args.sessionIds) await pending;
      return { ok: true };
    },
  }, { sessions: [...sessions, { ...sessions[0], sessionId: 'd' }] }, [], 'auto', undefined, chat);
  const tool = withCattyToolContext(bundle.tools.terminal_start_bulk, bundle.toolsContext.terminal_start_bulk);
  const calls = [args.sessionIds, '["c","d"]', '["a","c"]'].map(sessionIds => tool.execute({ ...args, sessionIds }));
  await nextTick();
  try {
    assert.deepEqual(starts, [args.sessionIds, '["c","d"]']);
  } finally {
    finish();
    await Promise.all(calls);
  }
  assert.equal(starts[2], '["a","c"]');
});

test('a pending batch queues overlapping calls, lets unrelated sessions run and skips a cancelled waiter', async () => {
  const calls: string[] = [];
  let finish!: () => void;
  const blocked = new Promise<void>(resolve => { finish = resolve; });
  const bundle = createCattyToolsFromCatalog({
    aiExec: async id => { calls.push(id); return { ok: true, stdout: 'ok' }; },
    aiCapability: async () => { calls.push('batch'); await blocked; return { ok: true }; },
  }, { sessions }, [], 'auto', undefined, chat);
  const tool = (name: string) => withCattyToolContext(bundle.tools[name], bundle.toolsContext[name]);
  const controller = new AbortController();
  const batch = tool('terminal_execute_bulk').execute(args);
  const waiter = tool('terminal_execute').execute({ sessionId: 'a', command: 'pwd' }, { abortSignal: controller.signal });
  const other = tool('terminal_execute').execute({ sessionId: 'b', command: 'pwd' });
  await nextTick();
  await tool('terminal_execute').execute({ sessionId: 'c', command: 'pwd' });
  assert.deepEqual(calls, ['batch', 'c']);
  controller.abort();
  finish();
  await Promise.all([batch, waiter, other]);
  assert.deepEqual(calls, ['batch', 'c', 'b']);
});

test('a large result stays masked and its saved output expires with the source session', async () => {
  const store = new ToolOutputStore();
  const bundle = createCattyToolsFromCatalog({
    aiExec,
    aiCapability: async () => ({
      ok: true, groups: [{ hosts: [{ sessionId: 'a' }], stdout: 'token=fake_credential ' + 'x'.repeat(30_000) }],
    }),
  }, { sessions }, [], 'auto', undefined, chat, store);
  const result = await withCattyToolContext(bundle.tools.terminal_execute_bulk,
    bundle.toolsContext.terminal_execute_bulk).execute(args);
  assert.doesNotMatch(JSON.stringify(result), /fake_credential/);
  const id = JSON.stringify(result).match(/handleId=([\w-]+)/)?.[1];
  assert.ok(id);
  assert.equal(store.get(id, chat)?.sessionId, 'a');
  store.pruneTerminalSession(chat, 'a');
  assert.equal(store.get(id, chat), undefined);
});
