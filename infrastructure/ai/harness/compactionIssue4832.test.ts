import assert from 'node:assert/strict';
import test from 'node:test';
import { AgentRuntime } from './agentRuntime';
import { CattyTurnDriver } from './turnDrivers/cattyTurnDriver';
import { SessionStateStore } from './sessionState';
import type { CattyTurnInput } from './turnDrivers/types';
import type { AgentEvent } from './types';
import type { AISession, AISessionContextCompaction, ChatMessage, ProviderConfig } from '../types';

interface WireMessage {
  role: string;
  content: unknown;
  tool_calls?: unknown[];
}

interface WireRequest {
  model: string;
  messages: WireMessage[];
  tools?: unknown[];
}

type StreamAction =
  | { kind: 'text'; text: string }
  | { kind: 'tool_call'; id: string; name: string; args: Record<string, unknown> };

test('issue #4832 end-to-end: 10K window preserves user task across auto-compaction, persistence, continuations, restart, and tool_output_read', async (t) => {
  const originalWindow = globalThis.window;
  const originalRaf = globalThis.requestAnimationFrame;
  const originalCancelRaf = globalThis.cancelAnimationFrame;
  t.after(() => {
    globalThis.window = originalWindow;
    globalThis.requestAnimationFrame = originalRaf;
    globalThis.cancelAnimationFrame = originalCancelRaf;
  });
  globalThis.requestAnimationFrame = (cb) => setTimeout(() => cb(0), 0) as unknown as number;
  globalThis.cancelAnimationFrame = (id) => clearTimeout(id);

  const originalTask = '帮我编写一份详细的《Kubernetes 生产集群故障排查手册》，包含网络、存储、调度和节点故障共4个章节。';
  const chapter1 = [
    '第1章：网络故障排查。',
    ...Array.from(
      { length: 120 },
      (_, i) => `1.${i + 1} 排查生产集群命名空间 pod-${i} 的域名解析延迟、路由表异常与转发规则配置。`,
    ),
  ].join('\n');
  const chapter2 = [
    '第2章：存储故障排查。',
    ...Array.from(
      { length: 120 },
      (_, i) => `2.${i + 1} 检查持久化卷声明 pvc-${i} 的绑定状态、插件日志、挂载超时与节点磁盘空间配额。`,
    ),
  ].join('\n');
  const chapter3 = '第3章：调度故障排查。检查节点污点、资源配额与亲和性规则。';

  const streamRequests: WireRequest[] = [];
  const summarizeRequests: WireRequest[] = [];
  const events: AgentEvent[] = [];
  const persistedCompactions: AISessionContextCompaction[] = [];

  const dataHandlers = new Map<string, (chunk: string) => void>();
  const endHandlers = new Map<string, () => void>();

  let nextStreamActions: StreamAction[] = [];

  const bridge = {
    aiSetChatSessionCancelled: async () => ({ ok: true }),
    aiMcpUpdateSessions: async () => undefined,
    onAiStreamData: (id: string, cb: (chunk: string) => void) => {
      dataHandlers.set(id, cb);
      return () => { dataHandlers.delete(id); };
    },
    onAiStreamEnd: (id: string, cb: () => void) => {
      endHandlers.set(id, cb);
      return () => { endHandlers.delete(id); };
    },
    onAiStreamError: () => () => undefined,
    aiChatCancel: async () => true,
    aiFetch: async (_url: string, _method: string, _headers: Record<string, string>, body: string) => {
      const parsed = JSON.parse(body) as WireRequest;
      summarizeRequests.push(parsed);
      const promptText = JSON.stringify(parsed.messages);
      const summary = promptText.includes('第2章')
        ? `Summary #2: User task is "${originalTask}". Completed Chapter 1 (network) and Chapter 2 (storage). Next: Chapter 3.`
        : `Summary #1: User task is "${originalTask}". Completed Chapter 1 (network). Next: Chapter 2.`;
      return {
        ok: true,
        status: 200,
        data: JSON.stringify({
          id: `sum-${summarizeRequests.length}`,
          object: 'chat.completion',
          created: 0,
          model: parsed.model,
          choices: [{
            index: 0,
            message: { role: 'assistant', content: summary },
            finish_reason: 'stop',
          }],
          usage: { prompt_tokens: 500, completion_tokens: 80, total_tokens: 580 },
        }),
      };
    },
    aiChatStream: async (id: string, _url: string, _headers: Record<string, string>, body: string) => {
      const request = JSON.parse(body) as WireRequest;
      streamRequests.push(request);
      const action = nextStreamActions.shift();
      assert.ok(action, `unexpected stream request #${streamRequests.length}`);
      const send = (chunk: unknown) => dataHandlers.get(id)?.(JSON.stringify(chunk));
      const base = { id: `resp-${streamRequests.length}`, object: 'chat.completion.chunk', created: 0, model: request.model };

      if (action.kind === 'tool_call') {
        send({
          ...base,
          choices: [{
            index: 0,
            delta: {
              role: 'assistant',
              tool_calls: [{
                index: 0,
                id: action.id,
                type: 'function',
                function: {
                  name: action.name,
                  arguments: JSON.stringify(action.args),
                },
              }],
            },
            finish_reason: null,
          }],
        });
        send({ ...base, choices: [{ index: 0, delta: {}, finish_reason: 'tool_calls' }] });
      } else {
        send({ ...base, choices: [{ index: 0, delta: { role: 'assistant', content: action.text }, finish_reason: null }] });
        send({ ...base, choices: [{ index: 0, delta: {}, finish_reason: 'stop' }] });
      }
      send({ ...base, choices: [], usage: { prompt_tokens: 1800, completion_tokens: 50, total_tokens: 1850 } });
      dataHandlers.get(id)?.('[DONE]');
      endHandlers.get(id)?.();
      return { ok: true, statusCode: 200 };
    },
  };

  globalThis.window = { netcatty: bridge } as unknown as Window & typeof globalThis;

  const provider: ProviderConfig = {
    id: 'prov-10k',
    providerId: 'custom',
    name: 'SmallWindow',
    enabled: true,
    style: 'openai',
    defaultModel: 'small-10k-model',
    baseURL: 'https://provider.example.test/v1',
    apiKey: 'test-key',
    contextWindow: 10_000,
  };

  const session: AISession = {
    id: 'chat-4832',
    title: 'New Chat',
    agentId: 'catty',
    scope: { type: 'global' },
    messages: [],
    createdAt: 1,
    updatedAt: 1,
  };

  let sessionStateStore = new SessionStateStore();
  let runtime = new AgentRuntime({
    drivers: [new CattyTurnDriver()],
    sessionStateStore,
  });
  let unsubscribe = runtime.subscribe((event) => { events.push(event); });
  t.after(() => { unsubscribe(); });

  let turnCounter = 0;
  const runTurn = async (userText: string, actions: StreamAction[], maxIterations = 6) => {
    turnCounter += 1;
    // 与侧栏发送顺序一致，先快照会话，再追加用户消息和助手占位。
    const priorSessionSnapshot = structuredClone(session);
    const assistantId = `assistant-${turnCounter}`;
    session.messages.push(
      { id: `user-${turnCounter}`, role: 'user', content: userText, timestamp: turnCounter * 10 },
      { id: assistantId, role: 'assistant', content: '', timestamp: turnCounter * 10 + 1 },
    );
    nextStreamActions = [...actions];

    const input: CattyTurnInput = {
      backend: 'catty',
      chatSessionId: session.id,
      sendScopeKey: session.id,
      userText,
      signal: new AbortController().signal,
      currentSession: priorSessionSnapshot,
      assistantMsgId: assistantId,
      maxIterations,
      bridge,
      context: {
        activeProvider: provider,
        activeModelId: provider.defaultModel!,
        scopeType: 'global',
        globalPermissionMode: 'auto',
        commandBlocklist: [],
        terminalSessions: [],
        autoTitleSession: () => undefined,
      },
      ui: {
        addMessageToSession: (_sid, msg) => { session.messages.push(msg); },
        updateMessageById: (_sid, msgId, updater) => {
          const idx = session.messages.findIndex((m) => m.id === msgId);
          if (idx >= 0) session.messages[idx] = updater(session.messages[idx]);
        },
        updateLastMessage: (_sid, updater) => {
          if (session.messages.length > 0) {
            const last = session.messages.length - 1;
            session.messages[last] = updater(session.messages[last]);
          }
        },
        reportStreamError: (_sid, _sig, err) => { throw err; },
        setStreamingForScope: () => undefined,
        getLatestSession: () => session,
        persistContextCompaction: (_sid, compaction) => {
          session.contextCompaction = compaction;
          persistedCompactions.push(compaction);
        },
      },
    };

    await runtime.runTurn(input);
  };

  await runTurn(originalTask, [{ kind: 'text', text: chapter1 }]);
  assert.equal(summarizeRequests.length, 0);
  assert.equal(session.contextCompaction, undefined);
  assert.equal(sessionStateStore.get(session.id).userGoal, originalTask);

  // 10K 窗口即使消息很少，长回复也会触发压缩。
  await runTurn('继续', [{ kind: 'text', text: chapter2 }]);

  assert.equal(summarizeRequests.length, 1, 'auto-compaction should run even with <= 10 messages');
  assert.match(JSON.stringify(summarizeRequests[0].messages), /Kubernetes 生产集群故障排查手册/);
  assert.equal(sessionStateStore.get(session.id).userGoal, originalTask);
  assert.equal(persistedCompactions.length, 1, 'auto-compaction must be persisted across turns');
  assert.equal(session.contextCompaction?.compactedMessageCount, 2);
  assert.match(session.contextCompaction?.summary ?? '', /Kubernetes 生产集群故障排查手册/);
  assert.equal(session.messages.length, 4);
  assert.equal(session.messages[0].content, originalTask);

  const turn2RequestJson = JSON.stringify(streamRequests[1].messages);
  assert.match(turn2RequestJson, /Kubernetes 生产集群故障排查手册/);
  assert.doesNotMatch(turn2RequestJson, /Current user goal: 继续/);
  assert.ok(events.some((e) => e.type === 'compaction_start' && e.trigger === 'pre-turn'));
  assert.ok(events.some((e) => e.type === 'compaction' && e.trace.didLlmSummarize));

  const archiveHandleId = session.contextCompaction?.summary.match(/handleId=(tool-output-[A-Za-z0-9-]+)/)?.[1];
  assert.ok(archiveHandleId, 'expected archive handle in persisted compaction summary');

  // 重建运行时，模拟重启后从持久化历史和归档继续。
  const archiveContent = runtime.getToolOutputStore(session.id).read(
    { handleId: archiveHandleId, mode: 'full', maxChars: 12_000 },
    session.id,
  );
  assert.ok(archiveContent);

  unsubscribe();
  sessionStateStore = new SessionStateStore();
  runtime = new AgentRuntime({
    drivers: [new CattyTurnDriver()],
    sessionStateStore,
  });
  unsubscribe = runtime.subscribe((event) => { events.push(event); });
  const restoredHandle = runtime.getToolOutputStore(session.id).store({
    chatSessionId: session.id,
    capabilityId: 'conversation.archive',
    content: archiveContent.repeat(3),
  });

  await runTurn('继续', [
    { kind: 'tool_call', id: 'read-miss-1', name: 'tool_output_read', args: { handleId: restoredHandle.id, mode: 'search', query: 'DOES_NOT_EXIST_1' } },
    { kind: 'tool_call', id: 'read-miss-2', name: 'tool_output_read', args: { handleId: restoredHandle.id, mode: 'search', query: 'DOES_NOT_EXIST_2' } },
    { kind: 'tool_call', id: 'read-miss-3', name: 'tool_output_read', args: { handleId: restoredHandle.id, mode: 'search', query: 'DOES_NOT_EXIST_3' } },
    { kind: 'tool_call', id: 'read-chunk-1', name: 'tool_output_read', args: { handleId: restoredHandle.id, mode: 'range', offset: 0, maxChars: 12_000 } },
    { kind: 'tool_call', id: 'read-chunk-2', name: 'tool_output_read', args: { handleId: restoredHandle.id, mode: 'range', offset: 2_000, maxChars: 12_000 } },
    { kind: 'tool_call', id: 'read-exhausted', name: 'tool_output_read', args: { handleId: restoredHandle.id, mode: 'range', offset: 4_000, maxChars: 2_000 } },
    { kind: 'text', text: chapter3 },
  ], 10);

  assert.equal(summarizeRequests.length, 2, 'chained compaction should summarize summary #1 + chapter 2');
  assert.match(JSON.stringify(summarizeRequests[1].messages), /Summary #1/);
  assert.match(JSON.stringify(summarizeRequests[1].messages), /第2章/);
  assert.equal(sessionStateStore.get(session.id).userGoal, originalTask, 'original task recovered across restart');
  assert.equal(session.contextCompaction?.compactedMessageCount, 4);
  assert.match(session.contextCompaction?.summary ?? '', /Kubernetes 生产集群故障排查手册/);

  const toolResults = session.messages
    .filter((m): m is ChatMessage => m.role === 'tool')
    .flatMap((m) => m.toolResults ?? []);
  const byId = new Map(toolResults.map((tr) => [tr.toolCallId, tr.content]));

  for (const id of ['read-miss-1', 'read-miss-2', 'read-miss-3']) {
    assert.match(byId.get(id) ?? '', /No matches found/);
  }

  const chunk1 = JSON.parse(byId.get('read-chunk-1') ?? '{}') as { content?: string };
  assert.equal(chunk1.content?.length, 2_000);

  const chunk2 = JSON.parse(byId.get('read-chunk-2') ?? '{}') as { content?: string; error?: string };
  assert.equal(chunk2.error, undefined);
  assert.ok((chunk2.content?.length ?? 0) > 1_500 && (chunk2.content?.length ?? 0) <= 2_000);

  const exhausted = JSON.parse(byId.get('read-exhausted') ?? '{}') as { error?: string };
  assert.match(exhausted.error ?? '', /read budget/i);
  assert.match(exhausted.error ?? '', /Do not call tool_output_read again in this turn/);
  assert.doesNotMatch(exhausted.error ?? '', /narrow the search/i);

  assert.equal(session.messages.at(-1)?.content, chapter3);
});
