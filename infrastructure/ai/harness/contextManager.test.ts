import test from 'node:test';
import assert from 'node:assert/strict';
import type { ModelMessage } from 'ai';
import { extractLatestUserGoal, prepareTurnContext, prepareStepContext } from './contextManager.ts';
import { computeCompactionThreshold, computeTotalInputTokens } from './contextBudget.ts';
import { TraceStore } from './traceStore.ts';
import { ToolOutputStore } from './toolOutputStore.ts';
import { createInitialCattyRuntimeContext } from './cattyRuntimeContext.ts';

test('normal turn and step preparation preserve exact user literals alongside noisy tool output', async () => {
  const literal = "printf '%s\\n' 'CANONICAL_GUI_" + 'x'.repeat(1200) + "_END'";
  const content = `Execute exactly: ${literal}\n\n\n\n${'keep this line\n'.repeat(5)}`;
  for (const userContent of [content, [{ type: 'text' as const, text: content }]]) {
    const messages: ModelMessage[] = [
      { role: 'user', content: userContent },
      { role: 'assistant', content: [{ type: 'tool-call', toolCallId: 'noise', toolName: 'terminal_execute', input: {} }] },
      { role: 'tool', content: [{ type: 'tool-result', toolCallId: 'noise', toolName: 'terminal_execute', output: { type: 'text', value: 'log '.repeat(10000) } }] },
    ];
    const turn = await prepareTurnContext({ messages, backend: 'catty', contextWindow: 1_300_000, trigger: 'pre-turn' });
    const step = await prepareStepContext({ messages: turn.messages, contextWindow: 1_300_000, stepNumber: 0 });
    for (const prepared of [turn, step]) {
      assert.deepEqual(prepared.messages.find(message => message.role === 'user')?.content, userContent);
      assert.ok(JSON.stringify(prepared.messages).length < JSON.stringify(messages).length);
    }
  }
});

test('prepareTurnContext applies typed compression before LLM summarize threshold', async () => {
  const longOutput = 'line\n'.repeat(20_000);
  const messages: ModelMessage[] = [
    {
      role: 'user',
      content: 'Check nginx error logs on prod-web-01 and summarize failures.',
    },
    {
      role: 'assistant',
      content: [{
        type: 'tool-call',
        toolCallId: 'call-1',
        toolName: 'terminal_execute',
        input: { sessionId: 'sess-1', command: 'tail -n 500 /var/log/nginx/error.log' },
      }],
    },
    {
      role: 'tool',
      content: [{
        type: 'tool-result',
        toolCallId: 'call-1',
        toolName: 'terminal_execute',
        output: { type: 'text', value: longOutput },
      }],
    },
    {
      role: 'assistant',
      content: 'Found repeated upstream timeout errors.',
    },
    {
      role: 'user',
      content: 'Fix only the upstream timeout issue, do not restart nginx yet.',
    },
  ];

  const traces: string[] = [];
  const prepared = await prepareTurnContext({
    messages,
    backend: 'catty',
    contextWindow: 128_000,
    trigger: 'pre-turn',
    sessionId: 'chat-1',
    onEvent: (event) => {
      if (event.type === 'compaction') traces.push(event.trace.trigger);
    },
    reinjection: {
      permissionMode: 'confirm',
      userGoal: 'Fix upstream timeout without restarting nginx.',
    },
  });

  assert.ok(prepared.messages.length >= messages.length);
  const serialized = JSON.stringify(prepared.messages);
  assert.match(serialized, /Fix only the upstream timeout issue/);
  assert.doesNotMatch(serialized, /Netcatty session context/);
  assert.ok(serialized.length < JSON.stringify(messages).length);
});

test('prepareTurnContext skips reinjection when no compaction occurred', async () => {
  const messages: ModelMessage[] = [
    { role: 'user', content: 'List running containers on prod-web-01.' },
    { role: 'assistant', content: 'I will check docker ps.' },
  ];

  const events: string[] = [];
  const prepared = await prepareTurnContext({
    messages,
    backend: 'catty',
    contextWindow: 128_000,
    trigger: 'pre-turn',
    sessionId: 'chat-no-compact',
    onEvent: (event) => {
      if (event.type === 'compaction') events.push(event.trace.trigger);
    },
    reinjection: {
      permissionMode: 'confirm',
      userGoal: 'List running containers on prod-web-01.',
    },
  });

  assert.equal(prepared.didAdjust, false);
  assert.equal(events.length, 0);
  const serialized = JSON.stringify(prepared.messages);
  assert.doesNotMatch(serialized, /Netcatty session context/);
  assert.doesNotMatch(serialized, /Permission mode: confirm/);
});

test('prepareTurnContext force trigger retains recent user goal in replay', async () => {
  const messages: ModelMessage[] = Array.from({ length: 40 }, (_, index) => ({
    role: index % 2 === 0 ? 'user' : 'assistant',
    content: index === 38
      ? 'SSH into db-01 and inspect /var/log/postgresql/postgresql.log for crash signatures.'
      : `filler message ${index}`,
  })) as ModelMessage[];

  const prepared = await prepareTurnContext({
    messages,
    backend: 'catty',
    contextWindow: 128_000,
    trigger: 'force',
    force: true,
    sessionId: 'chat-2',
  });

  const serialized = JSON.stringify(prepared.messages);
  assert.match(serialized, /SSH into db-01/);
  assert.match(serialized, /postgresql\.log/);
});

test('TraceStore records compaction events for export', async () => {
  const store = new TraceStore();
  await prepareTurnContext({
    messages: [{ role: 'user', content: 'x'.repeat(500_000) }],
    backend: 'catty',
    contextWindow: 1000,
    trigger: 'force',
    force: true,
    sessionId: 'chat-3',
    onEvent: (event) => store.append(event),
  });

  const exported = store.exportTrace('chat-3');
  assert.ok(exported.compactions.length >= 1);
  assert.equal(exported.compactions[0]?.trigger, 'force');
});

test('TraceStore bounds compaction history independently from events', () => {
  const store = new TraceStore(20, 3);
  for (let index = 0; index < 10; index += 1) {
    store.append({
      id: `compaction-${index}`,
      type: 'compaction',
      sessionId: 'chat-bounded-compactions',
      trace: { trigger: 'force' },
    } as import('./types').AgentEvent);
  }
  assert.equal(store.getCompactions('chat-bounded-compactions').length, 3);
});

test('prepareStepContext preserves prior notices and appends only newly available handles', async () => {
  const store = new ToolOutputStore();
  store.store({
    chatSessionId: 'chat-4',
    capabilityId: 'sftp.read',
    content: 'large payload',
  });
  const runtimeContext = createInitialCattyRuntimeContext({
    chatSessionId: 'chat-4',
    turnId: 'turn-1',
    permissionMode: 'confirm',
    scopeType: 'terminal',
  });
  const priorNotice: ModelMessage = {
    role: 'user',
    content: '[step 1] Tool output handles available: tool-output-old',
  };
  const prepared = await prepareStepContext({
    messages: [priorNotice, { role: 'user', content: 'continue' }],
    stepNumber: 2,
    sessionId: 'chat-4',
    chatSessionId: 'chat-4',
    toolOutputStore: store,
    runtimeContext,
  });

  const notices = prepared.messages.filter(
    (message) => message.role === 'user'
      && typeof message.content === 'string'
      && message.content.includes('Tool output handles available'),
  );
  assert.equal(notices.length, 2);
  assert.deepEqual(prepared.messages.slice(0, 2), [priorNotice, { role: 'user', content: 'continue' }]);
  assert.equal(notices[0], priorNotice);
  assert.match(String(notices[1]?.content), /^\[Tool output handles available:/);
  assert.doesNotMatch(String(notices[1]?.content), /tool-output-old|\[step/);
  assert.equal(prepared.messages.at(-1), notices[1]);

  const next = await prepareStepContext({
    messages: prepared.messages,
    stepNumber: 3,
    sessionId: 'chat-4',
    chatSessionId: 'chat-4',
    toolOutputStore: store,
    runtimeContext,
  });
  assert.deepEqual(next.messages, prepared.messages, 'unchanged handles need no per-step rewrite');
});

test('prepareStepContext emits step compaction trace when over budget', async () => {
  const messages: ModelMessage[] = Array.from({ length: 30 }, (_, index) => ({
    role: index % 2 === 0 ? 'user' : 'assistant',
    content: 'payload '.repeat(2_000),
  })) as ModelMessage[];

  const events: string[] = [];
  const prepared = await prepareStepContext({
    messages,
    stepNumber: 3,
    sessionId: 'chat-5',
    chatSessionId: 'chat-5',
    contextWindow: 4_000,
    reservedTokens: 500,
    maxOutputTokens: 512,
    providerId: 'anthropic',
    runtimeContext: createInitialCattyRuntimeContext({
      chatSessionId: 'chat-5',
      turnId: 'turn-2',
      permissionMode: 'confirm',
      scopeType: 'terminal',
    }),
    onEvent: (event) => {
      if (event.type === 'compaction') events.push(event.trace.trigger);
    },
  });

  assert.equal(prepared.didAdjust, true);
  assert.equal(prepared.trace?.trigger, 'step');
  assert.ok(events.includes('step'));
});

test('prepareStepContext retains handle notice after step budget guard', async () => {
  const store = new ToolOutputStore();
  store.store({
    chatSessionId: 'chat-handle',
    capabilityId: 'sftp.read',
    content: 'large payload',
  });
  const messages: ModelMessage[] = Array.from({ length: 30 }, (_, index) => ({
    role: index % 2 === 0 ? 'user' : 'assistant',
    content: 'payload '.repeat(2_000),
  })) as ModelMessage[];

  const prepared = await prepareStepContext({
    messages,
    stepNumber: 2,
    sessionId: 'chat-handle',
    chatSessionId: 'chat-handle',
    contextWindow: 4_000,
    reservedTokens: 500,
    maxOutputTokens: 512,
    toolOutputStore: store,
    runtimeContext: createInitialCattyRuntimeContext({
      chatSessionId: 'chat-handle',
      turnId: 'turn-handle',
      permissionMode: 'confirm',
      scopeType: 'terminal',
    }),
  });

  const notices = prepared.messages.filter(
    (message) => message.role === 'user'
      && typeof message.content === 'string'
      && message.content.includes('Tool output handles available'),
  );
  assert.equal(notices.length, 1);
  assert.match(String(notices[0]?.content), /^\[Tool output handles available:/);
  assert.equal(prepared.messages.at(-1), notices[0]);
});

test('prepareStepContext never leaves orphan results from a parallel tool batch', async () => {
  const toolCallIds = ['a', 'b', 'c', 'd', 'e', 'f'];
  const messages: ModelMessage[] = [
    {
      role: 'assistant',
      content: toolCallIds.map((toolCallId) => ({
        type: 'tool-call' as const,
        toolCallId,
        toolName: 'terminal_poll',
        input: { jobId: toolCallId },
      })),
    },
    ...toolCallIds.map((toolCallId) => ({
      role: 'tool' as const,
      content: [{
        type: 'tool-result' as const,
        toolCallId,
        toolName: 'terminal_poll',
        output: { type: 'text' as const, value: `${toolCallId}:${'output '.repeat(4_000)}` },
      }],
    })),
    { role: 'user', content: 'summarize the completed jobs' },
  ];

  const prepared = await prepareStepContext({
    messages,
    stepNumber: 4,
    sessionId: 'chat-parallel',
    chatSessionId: 'chat-parallel',
    contextWindow: 8_000,
    reservedTokens: 500,
    maxOutputTokens: 512,
    runtimeContext: createInitialCattyRuntimeContext({
      chatSessionId: 'chat-parallel',
      turnId: 'turn-parallel',
      permissionMode: 'confirm',
      scopeType: 'terminal',
    }),
  });

  const knownCalls = new Set<string>();
  for (const message of prepared.messages) {
    if (message.role === 'assistant' && Array.isArray(message.content)) {
      for (const part of message.content as Array<{ type?: string; toolCallId?: string }>) {
        if (part.type === 'tool-call' && part.toolCallId) knownCalls.add(part.toolCallId);
      }
    }
    if (message.role === 'tool' && Array.isArray(message.content)) {
      for (const part of message.content as Array<{ type?: string; toolCallId?: string }>) {
        if (part.type === 'tool-result') assert.equal(knownCalls.has(part.toolCallId ?? ''), true);
      }
    }
  }
});

test('prepareTurnContext calls summarize when over dynamic threshold', async () => {
  let summarizeCalls = 0;
  const messages: ModelMessage[] = Array.from({ length: 24 }, (_, index) => ({
    role: index % 2 === 0 ? 'user' : 'assistant',
    content: 'history '.repeat(3_000),
  })) as ModelMessage[];

  const prepared = await prepareTurnContext({
    messages,
    backend: 'catty',
    contextWindow: 8_000,
    maxOutputTokens: 512,
    trigger: 'pre-turn',
    sessionId: 'chat-6',
    providerId: 'openai',
    summarize: async () => {
      summarizeCalls += 1;
      return 'summary of earlier work';
    },
  });

  assert.equal(summarizeCalls, 1);
  assert.equal(prepared.trace?.didLlmSummarize, true);
  assert.match(JSON.stringify(prepared.messages), /summary of earlier work/);
});

test('a fresh summary survives reinjection and step zero when long replies fill the recent tail', async () => {
  const goal = 'Write a chaptered guide to tides.';
  const messages: ModelMessage[] = [{ role: 'user', content: goal }];
  for (let i = 0; i < 5; i++) {
    messages.push({ role: 'assistant', content: 'a long paragraph about waves. '.repeat(50) });
    messages.push({ role: 'user', content: 'continue' });
  }
  const budget = { contextWindow: 10_000, reservedTokens: 3_400, providerId: 'openai' };
  const turn = await prepareTurnContext({
    ...budget, messages, backend: 'catty', trigger: 'pre-turn',
    reinjection: { userGoal: 'continue' },
    summarize: async (head) => {
      // 其余九条历史消息也超出了保留预算，必须一并交给摘要模型。
      assert.deepEqual(head, messages.slice(0, -1));
      return goal;
    },
  });
  const step = await prepareStepContext({
    ...budget, messages: turn.messages, stepNumber: 0, sessionId: 'chat-tides',
    runtimeContext: createInitialCattyRuntimeContext({
      chatSessionId: 'chat-tides', turnId: 'turn-6', permissionMode: 'confirm', scopeType: 'global',
    }),
  });

  assert.equal(turn.trace?.didLlmSummarize, true);
  assert.ok(step.messages.some(message => String(message.content).includes(goal)));
  assert.deepEqual(step.messages.at(-1), messages.at(-1));
  assert.ok(computeTotalInputTokens({ ...budget, messages: step.messages }) < computeCompactionThreshold(budget));
});

function noteComparisonExchange(): ModelMessage[] {
  const exchange: ModelMessage[] = [{ role: 'user', content: 'Compare these notes. '.repeat(60) }];
  for (const toolCallId of ['a', 'b']) {
    const call = { toolCallId, toolName: 'vault_notes_get' };
    exchange.push(
      { role: 'assistant', content: [{ type: 'tool-call', ...call, input: {} }] },
      { role: 'tool', content: [{ type: 'tool-result', ...call, output: { type: 'text', value: 'note' } }] },
    );
  }
  return exchange;
}

test('trimming an earlier request does not leave its later tool calls or reply after the summary', async () => {
  const recent: ModelMessage[] = [
    ...noteComparisonExchange(),
    { role: 'assistant', content: 'The notes match.' },
    { role: 'user', content: 'Continue writing.' },
  ];
  const turn = await prepareTurnContext({
    messages: [{ role: 'user', content: 'earlier '.repeat(1_000) }, ...recent],
    backend: 'catty', trigger: 'pre-turn', protectRecentMessages: recent.length,
    contextWindow: 10_000, reservedTokens: 3_400,
    reinjection: { permissionMode: 'confirm' },
    summarize: async () => 'details '.repeat(600),
  });

  assert.match(JSON.stringify(turn.messages), /Previous conversation summary/);
  assert.doesNotMatch(JSON.stringify(turn.messages), /vault_notes_get|The notes match/);
  assert.deepEqual(turn.messages.at(-1), recent.at(-1));
});

test('a summary that cannot fit alongside the current tool exchange must not displace the request', async () => {
  const budget = { contextWindow: 10_000, reservedTokens: 3_400 };
  const exchange = noteComparisonExchange();
  const turn = await prepareTurnContext({
    ...budget,
    messages: [{ role: 'user', content: 'earlier '.repeat(1_000) }, ...exchange],
    backend: 'catty', trigger: 'pre-turn', protectRecentMessages: exchange.length,
    reinjection: { permissionMode: 'confirm' },
    summarize: async () => 'details '.repeat(600),
  });

  assert.equal(turn.trace?.didLlmSummarize, true);
  assert.deepEqual(turn.messages.slice(-exchange.length), exchange);
  assert.ok(computeTotalInputTokens({ ...budget, messages: turn.messages }) < computeCompactionThreshold(budget));
});

test('normal turn and step preparation keep user attachment parts', async () => {
  const messages: ModelMessage[] = [
    {
      role: 'user',
      content: [
        { type: 'text', text: 'what does this image say?' },
        { type: 'file', data: 'QUJD'.repeat(750), mediaType: 'image/png' },
      ],
    },
  ];

  const turn = await prepareTurnContext({
    messages,
    backend: 'catty',
    contextWindow: 1_300_000,
    trigger: 'pre-turn',
  });
  const step = await prepareStepContext({
    messages: turn.messages,
    contextWindow: 1_300_000,
    stepNumber: 0,
  });

  for (const prepared of [turn, step]) {
    const content = prepared.messages.find(message => message.role === 'user')?.content;
    assert.ok(Array.isArray(content));
    assert.equal(content.some(part => (part as { type?: string }).type === 'file'), true);
    assert.doesNotMatch(JSON.stringify(prepared.messages), /attachment omitted to keep the AI request small/);
  }
});

test('the step guard preserves current images when the only other messages are a tool exchange', async () => {
  const messages = noteComparisonExchange().slice(0, 3);
  messages[0] = {
    role: 'user',
    content: [
      { type: 'text', text: 'Compare these images.' },
      ...Array.from({ length: 3 }, () => ({ type: 'image' as const, image: 'QUJD'.repeat(750) })),
    ],
  };
  const step = await prepareStepContext({
    messages, contextWindow: 10_000, reservedTokens: 2_350, stepNumber: 1,
    sessionId: 'chat-images',
    runtimeContext: createInitialCattyRuntimeContext({
      chatSessionId: 'chat-images', turnId: 'turn-1', permissionMode: 'confirm', scopeType: 'global',
    }),
  });
  assert.deepEqual(step.messages, messages);
});

test('413 retry still trades attachments for a text placeholder', async () => {
  const messages: ModelMessage[] = [
    {
      role: 'user',
      content: [
        { type: 'text', text: 'what does this image say?' },
        { type: 'file', data: 'QUJD'.repeat(750), mediaType: 'image/png' },
      ],
    },
  ];

  const prepared = await prepareTurnContext({
    messages,
    backend: 'catty',
    contextWindow: 1_300_000,
    trigger: '413-retry',
    compressForRequestTooLargeRetry: true,
  });

  assert.match(JSON.stringify(prepared.messages), /attachment omitted to keep the AI request small/);
});

test('prepareStepContext and prepareTurnContext preserve live tool results up to configured toolOutputMaxChars', async () => {
  const payload = Array.from({ length: 1_000 }, (_, i) => `item_${i}=${'k'.repeat(30)}`).join('\n');
  assert.ok(payload.length > 35_000 && payload.length < 60_000);
  const messages: ModelMessage[] = [
    { role: 'user', content: 'read /etc/app.conf' },
    {
      role: 'assistant',
      content: [{ type: 'tool-call', toolCallId: 'call-1', toolName: 'sftp_read_file', input: { sessionId: 's1', path: '/etc/app.conf' } }],
    },
    {
      role: 'tool',
      content: [{
        type: 'tool-result',
        toolCallId: 'call-1',
        toolName: 'sftp_read_file',
        output: { type: 'json', value: { ok: true, path: '/etc/app.conf', content: payload } },
      }],
    },
  ];
  const runtimeContext = createInitialCattyRuntimeContext({
    chatSessionId: 'chat-limit',
    turnId: 'turn-1',
    permissionMode: 'auto',
    scopeType: 'terminal',
    toolOutputMaxChars: 60_000,
  });

  const step = await prepareStepContext({
    messages,
    stepNumber: 1,
    sessionId: 'chat-limit',
    chatSessionId: 'chat-limit',
    contextWindow: 1_000_000,
    toolOutputMaxChars: 60_000,
    runtimeContext,
  });
  assert.deepEqual(step.messages, messages);

  const turn = await prepareTurnContext({
    messages,
    backend: 'catty',
    contextWindow: 1_000_000,
    trigger: 'pre-turn',
    maxToolResultChars: 60_000,
  });
  assert.deepEqual(turn.messages, messages);

  const retry = await prepareTurnContext({
    messages,
    backend: 'catty',
    contextWindow: 1_000_000,
    trigger: '413-retry',
    compressForRequestTooLargeRetry: true,
  });
  assert.ok(JSON.stringify(retry.messages).length < 6_000);
});

test('extractLatestUserGoal skips short continuation prompts and synthetic summary messages (#4832)', () => {
  const originalTask = '帮我编写完整的生产环境数据库备份与恢复方案';
  const messages: ModelMessage[] = [
    { role: 'user', content: originalTask },
    { role: 'assistant', content: '第1章：备份策略...' },
    { role: 'user', content: '继续' },
    { role: 'assistant', content: '第2章：恢复演练...' },
    { role: 'user', content: 'continue!' },
  ];
  assert.equal(extractLatestUserGoal(messages), originalTask);

  const afterCompactionOnlyContinuations: ModelMessage[] = [
    { role: 'user', content: '[Previous conversation summary]\n\nSummary of earlier turns' },
    { role: 'assistant', content: 'I understand the previous conversation summary and will continue from the recent messages.' },
    { role: 'user', content: '[Tool output handles available: tool-output-1]' },
    { role: 'user', content: '继续' },
  ];
  assert.equal(extractLatestUserGoal(afterCompactionOnlyContinuations), undefined);
});

test('small 10K window with <= 10 messages summarizes and preserves original task instead of silently dropping message 0 (#4832)', async () => {
  const originalTask = '帮我写一篇详细的《边缘网关架构白皮书》，共5章。';
  const longReply = '边缘网关负责协议转换、限流熔断、零信任鉴权与边缘缓存同步。'.repeat(110);
  const messages: ModelMessage[] = [
    { role: 'user', content: originalTask },
    { role: 'assistant', content: longReply },
    { role: 'user', content: '继续' },
    { role: 'assistant', content: longReply },
    { role: 'user', content: '继续' },
  ];

  const budget = { contextWindow: 10_000, reservedTokens: 2_350, providerId: 'openai' };
  const turn = await prepareTurnContext({
    ...budget,
    messages,
    backend: 'catty',
    trigger: 'pre-turn',
    sessionId: 'chat-4832',
    reinjection: {
      permissionMode: 'confirm',
      userGoal: extractLatestUserGoal(messages),
    },
    summarize: async (head) => {
      assert.equal(head[0]?.content, originalTask);
      assert.equal(head.length, 4);
      return `Original task: ${originalTask}\nCompleted chapters 1-2.`;
    },
  });

  assert.equal(turn.trace?.didLlmSummarize, true);
  assert.equal(turn.compactedCount, 4);
  const step = await prepareStepContext({
    ...budget,
    messages: turn.messages,
    stepNumber: 0,
    sessionId: 'chat-4832',
    chatSessionId: 'chat-4832',
    runtimeContext: createInitialCattyRuntimeContext({
      chatSessionId: 'chat-4832',
      turnId: 'turn-4832',
      permissionMode: 'confirm',
      scopeType: 'global',
    }),
  });

  const serialized = JSON.stringify(step.messages);
  assert.match(serialized, /边缘网关架构白皮书/);
  assert.doesNotMatch(serialized, /Current user goal: 继续/);
  assert.deepEqual(step.messages.at(-1), { role: 'user', content: '继续' });
  assert.ok(computeTotalInputTokens({ ...budget, messages: step.messages }) < computeCompactionThreshold(budget));
});
