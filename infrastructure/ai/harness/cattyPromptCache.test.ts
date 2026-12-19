import assert from 'node:assert/strict';
import test from 'node:test';
import { CattyTurnDriver } from './turnDrivers/cattyTurnDriver';
import { computeCompactionThreshold } from './contextBudget';
import { ToolOutputStore } from './toolOutputStore';
import { ToolResultDedup } from './toolResultDedup';
import { SessionStateStore } from './sessionState';
import type { CattyTurnInput, TurnDriverContext } from './turnDrivers/types';
import type { AgentEvent } from './types';
import type { AISession, ChatMessage, ProviderConfig } from '../types';

interface WireMessage {
  role: string;
  content: unknown;
}

interface WireRequest {
  model: string;
  messages: WireMessage[];
  tools?: unknown[];
  system?: Array<{ type: string; text: string; cache_control?: unknown }>;
}

type Reply = ({ tool: 'terminal_execute' | 'sftp_read_file' } | { text: string }) & {
  reasoningContent?: string;
  openAIUsage?: 'missing' | 'zero';
  openAIInputTokens?: number;
  openAICachedInputTokens?: number;
};

function fixture(
  t: test.TestContext,
  replies: Reply[],
  style: 'openai' | 'anthropic' = 'openai',
  terminalOutput = 'small output',
  toolOutputMaxChars?: number,
) {
  const originalWindow = globalThis.window;
  const originalRaf = globalThis.requestAnimationFrame;
  const originalCancelRaf = globalThis.cancelAnimationFrame;
  t.after(() => {
    globalThis.window = originalWindow;
    globalThis.requestAnimationFrame = originalRaf;
    globalThis.cancelAnimationFrame = originalCancelRaf;
  });
  globalThis.requestAnimationFrame = callback => setTimeout(() => callback(0), 0) as unknown as number;
  globalThis.cancelAnimationFrame = id => clearTimeout(id);

  const requests: WireRequest[] = [];
  const urls: string[] = [];
  const events: AgentEvent[] = [];
  const latestSnapshot = () => events.filter(event => event.type === 'context_snapshot').at(-1)?.snapshot;
  const snapshotsAtSend: Array<ReturnType<typeof latestSnapshot>> = [];
  const messages: ChatMessage[] = [];
  const data = new Map<string, (value: string) => void>();
  const end = new Map<string, () => void>();
  const bridge = {
    aiSetChatSessionCancelled: async () => ({ ok: true }),
    aiMcpUpdateSessions: async () => undefined,
    aiExec: async () => ({ ok: true, stdout: terminalOutput, stderr: '', exitCode: 0 }),
    aiCapability: async (_method: string, params: Record<string, unknown>) => ({
      ok: true,
      path: params.path,
      content: Array.from({ length: 2000 }, (_, i) => `log ${i}: synthetic ${String(params.path)}`).join('\n'),
    }),
    onAiStreamData: (id: string, callback: (value: string) => void) => {
      data.set(id, callback);
      return () => { data.delete(id); };
    },
    onAiStreamEnd: (id: string, callback: () => void) => {
      end.set(id, callback);
      return () => { end.delete(id); };
    },
    onAiStreamError: () => () => undefined,
    aiChatCancel: async () => true,
    aiChatStream: async (id: string, url: string, _headers: Record<string, string>, body: string) => {
      urls.push(url);
      const request = JSON.parse(body) as WireRequest;
      requests.push(request);
      snapshotsAtSend.push(structuredClone(latestSnapshot()));
      const reply = replies[requests.length - 1];
      assert.ok(reply, 'unexpected model request');
      const send = (chunk: unknown) => data.get(id)?.(JSON.stringify(chunk));
      if (style === 'anthropic') {
        send({ type: 'message_start', message: {
          id: `response-${requests.length}`, type: 'message', role: 'assistant', model: 'claude-sonnet-4-5',
          content: [], stop_reason: null, stop_sequence: null,
          usage: { input_tokens: 100, output_tokens: 0, cache_read_input_tokens: 900, cache_creation_input_tokens: 0 },
        } });
        send({ type: 'content_block_start', index: 0, content_block: { type: 'text', text: '' } });
        send({ type: 'content_block_delta', index: 0, delta: { type: 'text_delta', text: 'OK' } });
        send({ type: 'content_block_stop', index: 0 });
        send({ type: 'message_delta', delta: { stop_reason: 'end_turn', stop_sequence: null }, usage: { output_tokens: 1 } });
        send({ type: 'message_stop' });
      } else {
        const toolReply = 'tool' in reply;
        const delta = toolReply ? {
          role: 'assistant',
          ...(reply.reasoningContent ? { reasoning_content: reply.reasoningContent } : {}),
          tool_calls: [{ index: 0, id: `call-${requests.length}`, type: 'function', function: {
            name: reply.tool,
            arguments: JSON.stringify(reply.tool === 'terminal_execute'
              ? { sessionId: 'terminal-1', command: `printf audit-${requests.length}` }
              : { sessionId: 'terminal-1', path: `/fixture/log-${requests.length}` }),
          } }],
        } : { role: 'assistant', content: reply.text };
        const chunk = { id: 'response', object: 'chat.completion.chunk', created: 0, model: request.model };
        send({ ...chunk, choices: [{ index: 0, delta, finish_reason: null }] });
        send({ ...chunk,
          choices: [{ index: 0, delta: {}, finish_reason: toolReply ? 'tool_calls' : 'stop' }] });
        if (reply.openAIUsage !== 'missing') {
          const usage = reply.openAIUsage === 'zero'
            ? { prompt_tokens: 0, completion_tokens: 1, total_tokens: 1 }
            : {
              prompt_tokens: reply.openAIInputTokens ?? 1000,
              completion_tokens: 1,
              total_tokens: (reply.openAIInputTokens ?? 1000) + 1,
              prompt_cache_hit_tokens: reply.openAICachedInputTokens ?? 900,
              prompt_cache_miss_tokens: (reply.openAIInputTokens ?? 1000)
                - (reply.openAICachedInputTokens ?? 900),
            };
          send({ ...chunk, choices: [], usage });
        }
        data.get(id)?.('[DONE]');
      }
      end.get(id)?.();
      return { ok: true, statusCode: 200 };
    },
  };
  globalThis.window = { netcatty: bridge } as unknown as Window & typeof globalThis;
  const store = new ToolOutputStore();
  const dedup = new ToolResultDedup();
  const state = new SessionStateStore();
  const provider: ProviderConfig = {
    id: 'fixture', providerId: 'custom', name: 'Fixture', enabled: true, style,
    defaultModel: style === 'anthropic' ? 'claude-sonnet-4-5' : 'test-model',
    baseURL: style === 'anthropic' ? 'https://api.anthropic.com' : 'https://provider.example.test/v1', apiKey: 'not-a-real-key',
  };
  let turnNumber = 0;
  return {
    requests, urls, events, messages, provider, snapshotsAtSend, latestSnapshot,
    async turn(maxIterations = 1, pluginContext?: CattyTurnInput['context']['pluginContext']) {
      turnNumber += 1;
      const history = structuredClone(messages);
      const userText = `Audit round ${turnNumber}`;
      const assistantId = `assistant-${turnNumber}`;
      messages.push({ id: `user-${turnNumber}`, role: 'user', content: userText, timestamp: turnNumber },
        { id: assistantId, role: 'assistant', content: '', timestamp: turnNumber });
      const currentSession: AISession = {
        id: 'chat-1', title: 'Fixture', agentId: 'catty', scope: { type: 'terminal', targetId: 'terminal-1' },
        createdAt: 0, updatedAt: turnNumber, messages: history,
      };
      const signal = new AbortController().signal;
      const input: CattyTurnInput = {
        backend: 'catty', chatSessionId: 'chat-1', sendScopeKey: 'chat-1', userText, signal,
        currentSession, assistantMsgId: assistantId, maxIterations, bridge,
        context: {
          activeProvider: provider, activeModelId: provider.defaultModel!, scopeType: 'terminal', scopeLabel: 'Fixture',
          globalPermissionMode: 'auto', commandBlocklist: [], autoTitleSession: () => undefined,
          toolOutputMaxChars,
          pluginContext,
          terminalSessions: [{ sessionId: 'terminal-1', hostname: 'fixture.example.test', label: 'Fixture', connected: true }],
        },
        ui: {
          addMessageToSession: (_session, message) => { messages.push(message); },
          updateMessageById: (_session, id, update) => {
            const index = messages.findIndex(message => message.id === id);
            if (index >= 0) messages[index] = update(messages[index]);
          },
          updateLastMessage: () => undefined,
          reportStreamError: (_session, _signal, error) => { throw error; },
          setStreamingForScope: () => undefined,
        },
      };
      const context: TurnDriverContext = {
        turnId: `turn-${turnNumber}`, chatSessionId: 'chat-1', sessionId: 'chat-1', backend: 'catty', signal,
        emit: event => { events.push({
          ...event, sessionId: 'chat-1', chatSessionId: 'chat-1', backend: 'catty', timestamp: Date.now(),
        } as AgentEvent); }, toolOutputStore: store, toolResultDedup: dedup, sessionStateStore: state,
      };
      dedup.beginTurn();
      await new CattyTurnDriver().run(input, context);
    },
  };
}

function assertRequestPrefix(previous: WireRequest, next: WireRequest) {
  assert.deepEqual(next.messages.slice(0, previous.messages.length), previous.messages,
    'already-sent conversation must remain an exact prefix');
  assert.deepEqual(next.tools, previous.tools);
}

test('Catty preserves the request prefix across six ordinary turns', async t => {
  const f = fixture(t, Array.from({ length: 6 }, () => ({ text: 'OK' })));
  for (let i = 0; i < 6; i += 1) await f.turn();
  assert.equal(f.requests.length, 6);
  for (let i = 1; i < f.requests.length; i += 1) assertRequestPrefix(f.requests[i - 1], f.requests[i]);
});

test('Catty retains short turns when fixed request overhead exceeds the 10k window compaction threshold', async t => {
  const f = fixture(t, [{ text: 'OK' }, { text: 'OK' }, { text: 'OK' }]);
  f.provider.contextWindow = 10_000;
  for (let i = 0; i < 3; i += 1) await f.turn();

  const first = f.snapshotsAtSend[0];
  const threshold = computeCompactionThreshold({ contextWindow: f.provider.contextWindow });
  assert.equal(first?.contextWindow, f.provider.contextWindow);
  assert.ok(first?.estimatedInputTokens && first.estimatedInputTokens > threshold);
  assert.equal(f.requests.length, 3);
  assert.deepEqual(f.requests[2].messages.filter(m => m.role !== 'system').map(m => m.content),
    ['Audit round 1', 'OK', 'Audit round 2', 'OK', 'Audit round 3']);
});

test('Catty retains a short exchange when the next turn just crosses the compaction threshold', async t => {
  const f = fixture(t, [{ text: 'OK' }, { text: 'OK' }]);
  await f.turn();
  const estimate = f.snapshotsAtSend[0]?.estimatedInputTokens;
  assert.ok(estimate);
  // Position the threshold at the first request even as the tool catalog changes.
  let contextWindow = estimate;
  while (computeCompactionThreshold({ contextWindow }) < estimate) contextWindow += 1;
  f.provider.contextWindow = contextWindow;
  await f.turn();

  assert.deepEqual(f.requests[1].messages.filter(m => m.role !== 'system').map(m => m.content),
    ['Audit round 1', 'OK', 'Audit round 2']);
});

test('Catty keeps the task through two short tool calls above the 10k window soft threshold', async t => {
  const f = fixture(t, [
    { tool: 'terminal_execute', openAIInputTokens: 5_000 },
    { tool: 'terminal_execute', openAIInputTokens: 5_100 },
    { text: 'OK' },
  ]);
  f.provider.contextWindow = 10_000;
  await f.turn(3);

  assert.equal(f.requests.length, 3);
  assert.deepEqual(f.requests[2].messages.filter(m => m.role === 'user').map(m => m.content), ['Audit round 1']);
  assert.equal(f.requests[2].messages.filter(m => m.role === 'tool').length, 2);
  const [, second, third] = f.snapshotsAtSend;
  assert.ok(second?.estimatedInputTokens && second.estimatedInputTokens > 5_000);
  assert.equal(third?.estimatedInputTokens, second.estimatedInputTokens + 100);
});

test('Catty replays completed small commands without rewriting their results', async t => {
  const f = fixture(t, Array.from({ length: 6 }, () => [
    { tool: 'terminal_execute' as const }, { text: 'OK' },
  ]).flat());
  for (let i = 0; i < 6; i += 1) await f.turn(2);
  assert.equal(f.requests.length, 12);
  for (let i = 1; i < f.requests.length; i += 1) assertRequestPrefix(f.requests[i - 1], f.requests[i]);
  assert.equal(f.messages.at(-1)?.usage?.cachedInputTokens, 1800, 'usage includes both model steps');
  assert.doesNotMatch(JSON.stringify(f.requests), /cache_control/, 'OpenAI-compatible requests use implicit caching');
});

test('Catty estimates the next tool step from the last reported input and keeps turn usage separate', async t => {
  const f = fixture(t, [{ tool: 'terminal_execute' }, { text: 'OK' }]);
  await f.turn(2);

  const [first, second] = f.snapshotsAtSend;
  assert.ok(first?.estimatedInputTokens && second?.estimatedInputTokens);
  assert.equal(first?.contextWindow, 1_000_000);
  assert.equal(first.contextWindowSource, 'default');
  assert.equal(first.providerConfigId, f.provider.id);
  assert.equal(first.reportedInputTokens, undefined);
  assert.match(JSON.stringify(f.requests[1].messages), /small output/);
  const steps = f.events.filter(event => event.type === 'step_end');
  assert.equal(steps.length, 2);
  for (const [index, step] of steps.entries()) {
    const before = f.snapshotsAtSend[index];
    assert.equal(before?.stepNumber, step.stepNumber);
    assert.equal(step.cachedPromptTokens, 900);
    const after = f.events.slice(f.events.indexOf(step) + 1).find(event => event.type === 'context_snapshot');
    assert.equal(after?.snapshot.callId, step.callId);
    assert.equal(after?.snapshot.stepNumber, step.stepNumber);
    assert.equal(after?.snapshot.estimatedInputTokens, before?.estimatedInputTokens);
    assert.equal(after?.snapshot.reportedInputTokens, 1000);
  }
  const firstMeasured = f.events.slice(f.events.indexOf(steps[0]) + 1)
    .find(event => event.type === 'context_snapshot')?.snapshot;
  assert.equal(firstMeasured?.reportedInputTokens, 1000);
  assert.ok(second.estimatedInputTokens > firstMeasured.reportedInputTokens,
    'estimate the new tool call and result on top of the prior input receipt');
  assert.equal(f.latestSnapshot()?.reportedInputTokens, 1000);
  assert.equal(f.events.find(event => event.type === 'usage')?.promptTokens, 2000);
  assert.equal(f.messages.at(-1)?.usage?.inputTokens, 2000);
  assert.equal(f.messages.at(-1)?.usage?.cachedInputTokens, 1800);
});

test('Catty shifts the next estimate by the exact change in reported input for equal-sized tool steps', async t => {
  const f = fixture(t, [
    { tool: 'terminal_execute', openAIInputTokens: 1_000 }, { text: 'OK' },
    { tool: 'terminal_execute', openAIInputTokens: 5_000 }, { text: 'OK' },
  ]);
  await f.turn(2);
  await f.turn(2);

  const first = f.snapshotsAtSend[1]?.estimatedInputTokens;
  const second = f.snapshotsAtSend[3]?.estimatedInputTokens;
  assert.ok(first && second && first > 1_000 && first < 2_000, 'only the small tool exchange should be added');
  assert.equal(second - first, 4_000, 'each estimate should include the latest receipt plus the same tool delta');
});

test('Catty includes OpenAI Chat continuation fields captured outside request messages', async t => {
  const f = fixture(t, [
    { tool: 'terminal_execute' }, { text: 'OK' },
    { tool: 'terminal_execute', reasoningContent: 'private reasoning '.repeat(500) },
    { text: 'OK' },
  ]);
  await f.turn(2);
  await f.turn(2);

  const shortEstimate = f.snapshotsAtSend[1]?.estimatedInputTokens;
  const longEstimate = f.snapshotsAtSend[3]?.estimatedInputTokens;
  assert.match(JSON.stringify(f.requests[3]), /reasoning_content/);
  assert.ok(shortEstimate && longEstimate && longEstimate > shortEstimate + 1_000,
    'provider-specific continuation content should be added to the next request estimate');
});

for (const openAIUsage of ['missing', 'zero'] as const) {
  test(`Catty keeps the latest estimate when the provider returns ${openAIUsage} input usage`, async t => {
    const f = fixture(t, [{ tool: 'terminal_execute' }, { text: 'OK', openAIUsage }]);
    await f.turn(2);
    const estimate = f.snapshotsAtSend[1]?.estimatedInputTokens;
    assert.ok(estimate && estimate > 1000);
    assert.equal(f.latestSnapshot()?.estimatedInputTokens, estimate);
    assert.equal(f.latestSnapshot()?.reportedInputTokens, undefined);
  });
}

test('Catty refreshes context estimates when the model, window or provider configuration changes', async t => {
  const f = fixture(t, Array.from({ length: 4 }, () => ({ text: 'OK' })));
  f.provider.modelContextWindows = { 'test-model': 96_000, 'other-model': 96_000 };
  await f.turn();
  f.provider.defaultModel = 'other-model';
  await f.turn();
  f.provider.contextWindow = 64_000;
  await f.turn();
  f.provider.id = 'other-config';
  await f.turn();

  const [original, model, manual, config] = f.snapshotsAtSend;
  assert.ok(original?.estimatedInputTokens);
  assert.equal(original?.providerConfigId, 'fixture');
  assert.equal(original.contextWindowSource, 'discovered');
  assert.equal(original.contextWindow, 96_000);
  assert.equal(model?.modelId, 'other-model');
  assert.equal(model?.contextWindowSource, 'discovered');
  assert.equal(model?.contextWindow, 96_000);
  assert.equal(model?.reportedInputTokens, undefined, 'a model switch must not carry the prior model receipt');
  assert.equal(manual?.providerConfigId, 'fixture');
  assert.equal(manual?.contextWindowSource, 'manual');
  assert.equal(manual?.contextWindow, 64_000);
  assert.equal(config?.providerConfigId, 'other-config');
  assert.equal(config?.reportedInputTokens, undefined, 'a provider configuration switch must start with a fresh estimate');
  for (const snapshot of [model, manual, config]) {
    assert.equal(snapshot?.reportedInputTokens, undefined);
    assert.ok(snapshot?.estimatedInputTokens, 'each updated configuration needs a request estimate');
  }
});

test('Catty recalculates the estimate when a plugin schema changes but tool names and system prompt stay the same', async t => {
  const f = fixture(t, [
    { text: 'OK', openAIInputTokens: 10_000 },
    { text: 'OK', openAIInputTokens: 8_000 },
  ]);
  const plugin = { pluginId: 'audit', pluginName: 'Audit', viewId: 'items' };
  const context = (description: string) => ({
    ...plugin,
    tools: [{
      ...plugin,
      name: 'find', qualifiedName: 'audit_find', risk: 'read' as const, description: 'Find items',
      inputSchema: { type: 'object', properties: { query: { type: 'string', description } } },
    }],
  });
  await f.turn(1, context('Search terms. '.repeat(500)));
  await f.turn(1, context('Search terms.'));

  const [large, small] = f.snapshotsAtSend;
  assert.ok(large?.estimatedInputTokens && small?.estimatedInputTokens);
  assert.ok(large.toolNames.includes('audit_find'));
  assert.deepEqual(large.toolNames, small.toolNames);
  assert.equal(large.systemPromptHash, small.systemPromptHash);
  assert.notDeepEqual(f.requests[0].tools, f.requests[1].tools);
  assert.ok(large.estimatedInputTokens > small.estimatedInputTokens + 1_000,
    'the smaller schema should reduce the estimate even with more history');
  assert.equal(f.latestSnapshot()?.reportedInputTokens, 8_000);
  assert.equal(small.reportedInputTokens, undefined,
    'a measured input from the previous turn must not be carried into the new estimate');
});

test('Catty keeps large-output handles without replacing the conversation prefix', async t => {
  const f = fixture(t, [{ tool: 'sftp_read_file' }, { tool: 'sftp_read_file' }, { text: 'OK' }]);
  await f.turn(3);
  assert.equal(f.requests.length, 3);
  for (let i = 1; i < f.requests.length; i += 1) assertRequestPrefix(f.requests[i - 1], f.requests[i]);
  assert.match(JSON.stringify(f.requests.at(-1)), /tool output handle:/);
  assert.doesNotMatch(JSON.stringify(f.requests.at(-1)), /Tool output handles available/);
});

test('Catty preserves large-output history across consecutive user turns', async t => {
  const f = fixture(t, Array.from({ length: 6 }, () => [
    { tool: 'sftp_read_file' as const }, { text: 'OK' },
  ]).flat());
  for (let i = 0; i < 6; i += 1) await f.turn(2);
  assert.equal(f.requests.length, 12);
  for (let i = 1; i < f.requests.length; i += 1) assertRequestPrefix(f.requests[i - 1], f.requests[i]);
});

test('Catty preserves large terminal results across consecutive user turns', async t => {
  const f = fixture(t, Array.from({ length: 6 }, () => [
    { tool: 'terminal_execute' as const }, { text: 'OK' },
  ]).flat(), 'openai', Array.from({ length: 14000 }, (_, i) => `synthetic log record ${i}`).join('\n'));
  for (let i = 0; i < 6; i += 1) await f.turn(2);
  assert.equal(f.requests.length, 12);
  for (let i = 1; i < f.requests.length; i += 1) assertRequestPrefix(f.requests[i - 1], f.requests[i]);
});

test('Catty keeps DeepSeek cache reads in trace and persisted assistant usage', async t => {
  const f = fixture(t, [{ text: 'OK' }]);
  await f.turn();
  const event = f.events.find(event => event.type === 'usage');
  assert.ok(event?.type === 'usage');
  assert.equal(event.cachedPromptTokens, 900);
  assert.equal(f.messages.at(-1)?.usage?.cachedInputTokens, 900);
});

test('Catty marks a stable Claude system block and the conversation tail for caching', async t => {
  const f = fixture(t, [{ text: 'OK' }], 'anthropic');
  await f.turn();
  const system = f.requests[0].system!;
  assert.ok(system.length >= 2, 'static and dynamic system context need separate boundaries');
  assert.deepEqual(system[0].cache_control, { type: 'ephemeral' });
  assert.doesNotMatch(system[0].text, /## Current Scope/);
  assert.match(system[1].text, /## Current Scope/);
  assert.match(JSON.stringify(f.requests[0].messages.at(-1)), /cache_control/);
  const event = f.events.find(event => event.type === 'usage');
  assert.ok(event?.type === 'usage');
  assert.equal(event.cachedPromptTokens, 900);
  const step = f.events.find(event => event.type === 'step_end');
  assert.ok(step?.type === 'step_end');
  assert.equal(step.promptTokens, 1_000, 'cached input is already included in the SDK total');
  assert.equal(f.latestSnapshot()?.reportedInputTokens, step.promptTokens, 'the per-call snapshot matches the SDK usage');
  assert.equal(f.messages.at(-1)?.usage?.cachedInputTokens, 900);
});

test('Catty does not send vendor cache extensions to an Anthropic-compatible gateway', async t => {
  const f = fixture(t, [{ text: 'OK' }], 'anthropic');
  f.provider.baseURL = 'https://gateway.example.test/anthropic';
  await f.turn();
  assert.equal(f.requests.length, 1);
  assert.doesNotMatch(JSON.stringify(f.requests), /cache_control/);
  assert.equal(f.messages.at(-1)?.content, 'OK');
});

for (const providerId of ['openrouter', 'ollama'] as const) {
  test(`Catty respects the ${providerId} endpoint fallback with Anthropic format`, async t => {
    const f = fixture(t, [{ text: 'OK' }], 'anthropic');
    f.provider.providerId = providerId;
    f.provider.baseURL = '';
    await f.turn();
    assert.match(f.urls[0], providerId === 'openrouter' ? /^https:\/\/openrouter\.ai\// : /^http:\/\/localhost:11434\//);
    assert.doesNotMatch(JSON.stringify(f.requests), /cache_control/);
    assert.equal(f.messages.at(-1)?.content, 'OK');
  });
}

test('Catty delivers larger terminal output inline end-to-end when toolOutputMaxChars is raised', async t => {
  const mediumOutput = `${Array.from({ length: 1_200 }, (_, i) => `record-${String(i).padStart(4, '0')}-${'z'.repeat(24)}`).join('\n')}\nEND_MARKER_4147`;
  assert.ok(mediumOutput.length > 40_000 && mediumOutput.length < 60_000);
  const f = fixture(
    t,
    [{ tool: 'terminal_execute' }, { text: 'OK' }, { text: 'Follow-up OK' }],
    'openai',
    mediumOutput,
    80_000,
  );
  await f.turn(2);
  await f.turn(1);
  assert.equal(f.requests.length, 3);
  const wireAfterTool = JSON.stringify(f.requests[1]);
  assert.match(wireAfterTool, /END_MARKER_4147/);
  assert.doesNotMatch(wireAfterTool, /output handle:/);
  assert.doesNotMatch(wireAfterTool, /output truncated for request size/);
  assertRequestPrefix(f.requests[1], f.requests[2]);
});
