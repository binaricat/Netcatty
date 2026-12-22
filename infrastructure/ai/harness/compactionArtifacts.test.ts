import assert from 'node:assert/strict';
import test from 'node:test';
import type { ModelMessage } from 'ai';
import { MockLanguageModelV4 } from 'ai/test';
import { ToolOutputStore } from './toolOutputStore';
import { storeCompactionArchive, storeCompactionArtifact } from './compactionArtifacts';
import { buildCompactionFailureArchiveNotice, compactCattyMessages } from './cattyRuntime';
import { prepareStepContext } from './contextManager';
import { createInitialCattyRuntimeContext } from './cattyRuntimeContext';
import { computeCompactionThreshold, computeTotalInputTokens } from './contextBudget';

function summaryModel(text: string) {
  return new MockLanguageModelV4({
    doGenerate: async () => ({
      content: [{ type: 'text', text }],
      finishReason: { unified: 'stop', raw: undefined },
      usage: {
        inputTokens: { total: 10, noCache: 10, cacheRead: undefined, cacheWrite: undefined },
        outputTokens: { total: 2, text: 2, reasoning: undefined },
      },
      warnings: [],
    }),
  });
}

test('compaction artifacts retain exact searchable history and summary output', () => {
  const store = new ToolOutputStore();
  const archive = storeCompactionArchive(store, 'chat-1', 'exact E_CONN_RESET_7319 evidence');
  const artifact = storeCompactionArtifact(store, 'chat-1', {
    trigger: '413-retry',
    modelId: 'model-1',
    archiveHandleId: archive.id,
    formattedHistory: 'exact E_CONN_RESET_7319 evidence',
    summary: 'network failure found',
  });

  assert.match(store.read({ handleId: archive.id, mode: 'search', query: 'E_CONN_RESET_7319' }, 'chat-1') ?? '', /E_CONN_RESET_7319/);
  assert.match(store.read({ handleId: artifact.id, mode: 'full' }, 'chat-1') ?? '', /network failure found/);
});

test('compaction failure notice keeps the newly created archive discoverable', () => {
  assert.match(
    buildCompactionFailureArchiveNotice('tool-output-archive', false) ?? '',
    /tool-output-archive/,
  );
  assert.equal(buildCompactionFailureArchiveNotice(undefined, false), undefined);
});

test('compaction records are not advertised as pending tool output on later turns or steps', async () => {
  const store = new ToolOutputStore();
  const chatSessionId = 'chat-continued';
  const archive = storeCompactionArchive(store, chatSessionId, 'earlier conversation');
  storeCompactionArtifact(store, chatSessionId, {
    trigger: 'pre-turn', archiveHandleId: archive.id, formattedHistory: 'earlier conversation', summary: 'goal',
  });
  const messages: ModelMessage[] = [{ role: 'user', content: 'continue' }];
  const step = await prepareStepContext({
    messages, stepNumber: 1, sessionId: chatSessionId, chatSessionId, toolOutputStore: store,
    runtimeContext: createInitialCattyRuntimeContext({
      chatSessionId, turnId: 'turn-2', permissionMode: 'confirm', scopeType: 'global',
    }),
  });
  assert.deepEqual(step.messages, messages);

  const output = store.store({ chatSessionId, capabilityId: 'vault.notes.get', content: 'note body' });
  assert.deepEqual(store.listPendingHandles(chatSessionId), [output]);
});

test('compaction archive preserves tool evidence from before stale-result pruning', async () => {
  const evidence = 'UNIQUE_OLD_TOOL_EVIDENCE_7319';
  const messages: ModelMessage[] = [
    { role: 'user', content: 'inspect the old failure' },
    {
      role: 'assistant',
      content: [{
        type: 'tool-call',
        toolCallId: 'old-call',
        toolName: 'terminal_execute',
        input: { sessionId: 'session-1', command: 'inspect failure' },
      }],
    },
    {
      role: 'tool',
      content: [{
        type: 'tool-result',
        toolCallId: 'old-call',
        toolName: 'terminal_execute',
        output: { type: 'text', value: evidence },
      }],
    },
    ...Array.from({ length: 24 }, (_, index) => ({
      role: index % 2 === 0 ? 'user' : 'assistant',
      content: `later message ${index}`,
    } as ModelMessage)),
  ];
  const store = new ToolOutputStore();
  const result = await compactCattyMessages({
    messages,
    sessionId: 'chat-archive',
    chatSessionId: 'chat-archive',
    model: summaryModel('summary'),
    abortSignal: new AbortController().signal,
    force: true,
    trigger: 'force',
    toolOutputStore: store,
  });
  const handleId = result.trace?.archiveHandleId;
  assert.ok(handleId);
  assert.equal(JSON.stringify(result.messages).split(handleId).length, 2, 'the summary already contains the reference');
  assert.match(
    store.read({ handleId, mode: 'search', query: evidence }, 'chat-archive') ?? '',
    new RegExp(evidence),
  );
});

const budget = { contextWindow: 10_000, reservedTokens: 3_400 };
const chatSessionId = 'chat-budget';

async function compactAtBudget(store: ToolOutputStore, latest: ModelMessage[], text = 'summary '.repeat(750)) {
  const messages: ModelMessage[] = [{ role: 'user', content: 'Write about the tides at Cove 7319.' }];
  for (let i = 0; i < 5; i++) {
    messages.push({ role: 'assistant', content: 'a long paragraph about waves. '.repeat(50) });
    if (i < 4) messages.push({ role: 'user', content: 'continue' });
  }
  return compactCattyMessages({
    messages: [...messages, ...latest],
    sessionId: chatSessionId, chatSessionId, toolOutputStore: store,
    provider: { contextWindow: budget.contextWindow, providerId: 'custom' },
    reservedTokens: () => budget.reservedTokens,
    model: summaryModel(text),
    abortSignal: new AbortController().signal,
  });
}

test('空白摘要不能用归档提示替换会话历史', async () => {
  const result = await compactAtBudget(
    new ToolOutputStore(),
    [{ role: 'user', content: 'continue' }],
    '  ',
  );
  assert.equal(result.summary, undefined);
  assert.equal(result.compactedCount, undefined);
  assert.notEqual(result.trace?.didLlmSummarize, true);
  assert.equal(result.messages.at(-1)?.content, 'continue');
});

test('when the summary is too large, the session context points only to the current archive', async () => {
  const store = new ToolOutputStore();
  const old = storeCompactionArchive(store, chatSessionId, 'earlier turn');
  const call = { toolCallId: 'a', toolName: 'workspace_get_info' };
  const latest: ModelMessage[] = [
    { role: 'user', content: 'compare notes'.repeat(34) },
    { role: 'assistant', content: [{ type: 'tool-call', ...call, input: {} }] },
    { role: 'tool', content: [{ type: 'tool-result', ...call, output: { type: 'text', value: 'empty' } }] },
  ];
  const result = await compactAtBudget(store, latest);
  const id = result.trace?.archiveHandleId;
  assert.ok(id && result.trace?.artifactHandleId && result.summary?.includes(id));
  assert.match(store.read({ handleId: id, mode: 'search', query: 'Cove 7319' }, chatSessionId) ?? '', /Cove 7319/);
  const step = await prepareStepContext({
    ...budget, messages: result.messages, stepNumber: 1, sessionId: chatSessionId, chatSessionId,
    toolOutputStore: store,
    runtimeContext: createInitialCattyRuntimeContext({
      chatSessionId, turnId: 'turn-2', permissionMode: 'confirm', scopeType: 'global',
    }),
  });

  for (const messages of [result.messages, step.messages]) {
    const body = JSON.stringify(messages);
    assert.doesNotMatch(body, /Previous conversation summary|Tool output handles available|Compaction summary failed/);
    assert.ok(!body.includes(old.id) && !body.includes(result.trace.artifactHandleId));
    assert.match(String(messages[0].content), /^\[Netcatty session context[\s\S]*tool_output_read/);
    assert.equal(body.split(id).length, 2);
    assert.deepEqual(messages.slice(-latest.length), latest);
    assert.ok(computeTotalInputTokens({ ...budget, messages }) < computeCompactionThreshold(budget));
  }
});

test('an archive reference must not displace the latest request when there is no room', async () => {
  const latest: ModelMessage = { role: 'user', content: 'R'.repeat(5_190) };
  const result = await compactAtBudget(new ToolOutputStore(), [latest]);
  const id = result.trace?.archiveHandleId;
  assert.ok(id && result.summary?.includes(id));
  assert.equal(JSON.stringify(result.messages).includes(id), false);
  assert.deepEqual(result.messages.at(-1), latest);
  assert.ok(computeTotalInputTokens({ ...budget, messages: result.messages }) < computeCompactionThreshold(budget));
});

for (const size of ['short', 'oversized']) {
  test(`archive eviction suppresses the reference for ${size} summaries`, async () => {
    const store = new ToolOutputStore({ maxHandlesPerSession: 1 });
    const text = size === 'short' ? 'summary' : 'summary '.repeat(750);
    const result = await compactAtBudget(store, [{ role: 'user', content: 'continue' }], text);
    const id = result.trace?.archiveHandleId;
    assert.ok(id && result.trace?.artifactHandleId);
    assert.equal(store.get(id, chatSessionId), undefined);
    assert.ok(store.get(result.trace.artifactHandleId, chatSessionId));
    assert.equal(JSON.stringify(result.messages).includes(id), false);
    assert.equal(result.summary?.trim(), text.trim());
  });
}
